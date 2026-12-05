//! Encryption for private groups: the file format, key derivation and the in-memory keyring.
//!
//! Each private group has one random 256-bit key. It is never stored as is: `group_keys` holds it
//! wrapped (AES-256-GCM) once per way in, a member's password (Argon2id), browser session or paired
//! phone (their tokens, which the server keeps only as hashes), and the admin's recovery code. So the
//! server can open a group's files only after a member signed in or the recovery code was used, and
//! keeps the key in memory until it restarts (`private.rs` has those flows).
//!
//! A sealed file is a 42-byte header (magic, group, salt, chunk size, plaintext length) followed by
//! 64 KiB chunks, each AES-256-GCM with its own nonce (chunk index + last-chunk flag) and the header
//! as associated data, under a key derived from the group key and the file's salt. Any byte range
//! can be read without the rest, and reordered, cut or swapped chunks fail to open.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock, RwLock};

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

pub const MAGIC: &[u8; 6] = b"CFENC1";
pub const HEADER_LEN: usize = 42;
pub const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;

pub type Key = [u8; 32];

/// The group's key isn't in memory: none of its members has signed in since the server started.
#[derive(Debug)]
pub struct Locked;

impl fmt::Display for Locked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "These photos are locked until someone in their group signs in or opens the app.",
        )
    }
}

impl std::error::Error for Locked {}

pub fn locked() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, Locked)
}

/// A `Locked` error, as io::Error or anyhow::Error.
pub fn is_locked(e: &(dyn std::error::Error + 'static)) -> bool {
    if e.is::<Locked>() {
        return true;
    }
    e.downcast_ref::<io::Error>()
        .and_then(|io| io.get_ref())
        .is_some_and(|inner| inner.is::<Locked>())
}

pub fn is_locked_any(e: &anyhow::Error) -> bool {
    e.chain().any(is_locked)
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the encrypted file is damaged")
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).expect("system random");
    b
}

// ---------------------------------------------------------------------------
// File format
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub group: i64,
    salt: [u8; 16],
    chunk: u32,
    /// Plaintext length.
    pub len: u64,
}

impl Header {
    fn new(group: i64, len: u64) -> Self {
        Header {
            group,
            salt: random(),
            chunk: CHUNK as u32,
            len,
        }
    }

    fn bytes(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[..6].copy_from_slice(MAGIC);
        b[6..14].copy_from_slice(&self.group.to_le_bytes());
        b[14..30].copy_from_slice(&self.salt);
        b[30..34].copy_from_slice(&self.chunk.to_le_bytes());
        b[34..42].copy_from_slice(&self.len.to_le_bytes());
        b
    }

    fn parse(b: &[u8; HEADER_LEN]) -> Option<Self> {
        if &b[..6] != MAGIC {
            return None;
        }
        let chunk = u32::from_le_bytes(b[30..34].try_into().ok()?);
        if chunk == 0 || chunk > 16 << 20 {
            return None;
        }
        Some(Header {
            group: i64::from_le_bytes(b[6..14].try_into().ok()?),
            salt: b[14..30].try_into().ok()?,
            chunk,
            len: u64::from_le_bytes(b[34..42].try_into().ok()?),
        })
    }

    fn chunks(&self) -> u64 {
        self.len.div_ceil(self.chunk as u64).max(1)
    }

    fn chunk_len(&self, i: u64) -> usize {
        (self.len - i * self.chunk as u64).min(self.chunk as u64) as usize
    }

    /// Size of the sealed file.
    pub fn sealed_len(&self) -> u64 {
        HEADER_LEN as u64 + self.len + self.chunks() * TAG as u64
    }

    fn file_key(&self, gk: &Key) -> LessSafeKey {
        let mut m = [0u8; 48];
        m[..32].copy_from_slice(gk);
        m[32..].copy_from_slice(&self.salt);
        let k = blake3::derive_key("cloudform private file v1", &m);
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &k).expect("key length"))
    }
}

fn nonce(i: u64, last: bool) -> Nonce {
    let mut n = [0u8; 12];
    n[..8].copy_from_slice(&i.to_be_bytes());
    n[11] = last as u8;
    Nonce::assume_unique_for_key(n)
}

/// Reads as much as fits, stopping early only at the end of the input.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// The header, when `r` (at its start) is a sealed file.
pub fn header_of(r: &mut impl Read) -> io::Result<Option<Header>> {
    let mut b = [0u8; HEADER_LEN];
    if read_full(r, &mut b)? < HEADER_LEN {
        return Ok(None);
    }
    Ok(Header::parse(&b))
}

/// The header, when the file at `path` is sealed.
pub fn sealed(path: &Path) -> io::Result<Option<Header>> {
    header_of(&mut std::fs::File::open(path)?)
}

/// Encrypts exactly `len` bytes of `src` into `dst`; returns the BLAKE3 of the plaintext (what
/// phones compare). Fails if `src` isn't exactly `len` bytes long.
pub fn seal(
    gk: &Key,
    group: i64,
    len: u64,
    src: &mut impl Read,
    dst: &mut impl Write,
) -> io::Result<String> {
    let h = Header::new(group, len);
    let hb = h.bytes();
    dst.write_all(&hb)?;
    let key = h.file_key(gk);
    let mut hasher = blake3::Hasher::new();
    let n = h.chunks();
    let mut buf = Vec::with_capacity(CHUNK + TAG);
    for i in 0..n {
        buf.clear();
        buf.resize(h.chunk_len(i), 0);
        src.read_exact(&mut buf)?;
        hasher.update(&buf);
        key.seal_in_place_append_tag(nonce(i, i + 1 == n), Aad::from(&hb), &mut buf)
            .map_err(|_| io::Error::other("encryption failed"))?;
        dst.write_all(&buf)?;
    }
    if read_full(src, &mut [0u8; 1])? != 0 {
        return Err(io::Error::other(
            "the file changed while it was being encrypted",
        ));
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Reads chunks of one sealed file.
pub struct Opener {
    h: Header,
    hb: [u8; HEADER_LEN],
    key: LessSafeKey,
}

impl Opener {
    pub fn new(gk: &Key, h: Header) -> Self {
        Opener {
            hb: h.bytes(),
            key: h.file_key(gk),
            h,
        }
    }

    pub fn header(&self) -> &Header {
        &self.h
    }

    /// Plaintext of chunk `i`.
    pub fn chunk(&self, f: &mut (impl Read + Seek), i: u64) -> io::Result<Vec<u8>> {
        if i >= self.h.chunks() {
            return Err(damaged());
        }
        f.seek(SeekFrom::Start(
            HEADER_LEN as u64 + i * (self.h.chunk as u64 + TAG as u64),
        ))?;
        let mut buf = vec![0u8; self.h.chunk_len(i) + TAG];
        f.read_exact(&mut buf).map_err(|_| damaged())?;
        let n = self
            .key
            .open_in_place(
                nonce(i, i + 1 == self.h.chunks()),
                Aad::from(&self.hb),
                &mut buf,
            )
            .map_err(|_| damaged())?
            .len();
        buf.truncate(n);
        Ok(buf)
    }

    /// Plaintext bytes `start..=end`, chunk by chunk.
    pub fn range(
        &self,
        f: &mut (impl Read + Seek),
        start: u64,
        end: u64,
        mut out: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.h.len == 0 {
            return Ok(());
        }
        let cs = self.h.chunk as u64;
        for i in start / cs..=end / cs {
            let c = self.chunk(f, i)?;
            let from = start.saturating_sub(i * cs) as usize;
            let to = ((end + 1).min((i + 1) * cs) - i * cs) as usize;
            out(&c[from..to])?;
        }
        Ok(())
    }

    /// The whole plaintext into `dst`; `f` must be the sealed file.
    pub fn all(&self, f: &mut (impl Read + Seek), dst: &mut impl Write) -> io::Result<()> {
        if self.h.len == 0 {
            self.chunk(f, 0)?;
            return Ok(());
        }
        self.range(f, 0, self.h.len - 1, |b| dst.write_all(b))?;
        if f.seek(SeekFrom::End(0))? != self.h.sealed_len() {
            return Err(damaged());
        }
        Ok(())
    }
}

/// A sealed file's plaintext as an ordinary reader: seeks anywhere, decrypting one chunk at a time.
pub struct PlainReader {
    f: std::fs::File,
    o: Opener,
    pos: u64,
    cur: Option<(u64, Vec<u8>)>,
}

impl PlainReader {
    pub fn new(f: std::fs::File, o: Opener) -> Self {
        PlainReader {
            f,
            o,
            pos: 0,
            cur: None,
        }
    }
}

impl Read for PlainReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.o.h.len || buf.is_empty() {
            return Ok(0);
        }
        let cs = self.o.h.chunk as u64;
        let i = self.pos / cs;
        if self.cur.as_ref().map(|c| c.0) != Some(i) {
            self.cur = Some((i, self.o.chunk(&mut self.f, i)?));
        }
        let data = &self.cur.as_ref().expect("just set").1;
        let off = (self.pos - i * cs) as usize;
        let n = buf.len().min(data.len() - off);
        buf[..n].copy_from_slice(&data[off..off + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for PlainReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(d) => self.o.h.len as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

pub fn seal_bytes(gk: &Key, group: i64, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + HEADER_LEN + TAG);
    seal(gk, group, data.len() as u64, &mut &data[..], &mut out).expect("in memory");
    out
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// Key-encryption key from a password (Argon2id, the same cost as password checks).
pub fn kek_password(password: &str, salt: &[u8; 16]) -> Key {
    let mut out = [0u8; 32];
    argon2::Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .expect("argon2 parameters");
    out
}

/// Key-encryption key from a high-entropy secret (a session or device token, a recovery code).
pub fn kek_secret(context: &str, secret: &[u8], salt: &[u8; 16]) -> Key {
    let mut m = Vec::with_capacity(16 + secret.len());
    m.extend_from_slice(salt);
    m.extend_from_slice(secret);
    blake3::derive_key(context, &m)
}

pub const SESSION_KEK: &str = "cloudform session kek v1";
pub const DEVICE_KEK: &str = "cloudform device kek v1";
pub const RECOVERY_KEK: &str = "cloudform recovery kek v1";

/// The group key sealed under a key-encryption key (each KEK comes from its own random salt, so a
/// fixed nonce is never reused).
pub fn wrap(kek: &Key, gk: &Key) -> Vec<u8> {
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, kek).expect("key length"));
    let mut buf = gk.to_vec();
    k.seal_in_place_append_tag(
        Nonce::assume_unique_for_key([0; 12]),
        Aad::empty(),
        &mut buf,
    )
    .expect("wrap");
    buf
}

pub fn unwrap(kek: &Key, wrapped: &[u8]) -> Option<Key> {
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, kek).ok()?);
    let mut buf = wrapped.to_vec();
    let p = k
        .open_in_place(
            Nonce::assume_unique_for_key([0; 12]),
            Aad::empty(),
            &mut buf,
        )
        .ok()?;
    p.try_into().ok()
}

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";

/// A recovery code: 25 characters (about 122 bits) in groups of five, without look-alikes.
pub fn new_recovery_code() -> String {
    let bytes: [u8; 25] = random();
    let mut s = String::new();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % 5 == 0 {
            s.push('-');
        }
        // 256 = 8 * 30 + 16: a sliver of bias, irrelevant at 122 bits.
        s.push(CODE_ALPHABET[*b as usize % CODE_ALPHABET.len()] as char);
    }
    s
}

/// What a typed recovery code means: letters and digits only, upper case.
pub fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

// ---------------------------------------------------------------------------
// Keyring: which groups are unlocked, and where their files may be
// ---------------------------------------------------------------------------

/// A private group as the keyring sees it.
#[derive(Clone, Debug, Default)]
pub struct GroupInfo {
    pub members: HashSet<i64>,
    /// Its libraries: a sealed original opens only inside them, so a file dragged out of the
    /// group's folder in Explorer stays sealed to everyone.
    pub roots: Vec<PathBuf>,
}

static KEYS: LazyLock<Mutex<HashMap<i64, Key>>> = LazyLock::new(Default::default);
static GROUPS: LazyLock<RwLock<HashMap<i64, GroupInfo>>> = LazyLock::new(Default::default);
/// (group, credential) pairs known to hold a wrap, so most requests skip the database.
static WRAPPED: LazyLock<Mutex<HashSet<(i64, String)>>> = LazyLock::new(Default::default);
/// Files being encrypted or decrypted in place right now: not readable until done.
static BUSY: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);
/// Thumbnails and previews (sealed copies may open there too).
static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn init(cache_dir: &Path) {
    let _ = CACHE_DIR.set(cache_dir.to_path_buf());
}

pub fn set_groups(g: HashMap<i64, GroupInfo>) {
    *GROUPS.write().unwrap_or_else(|p| p.into_inner()) = g;
}

/// The private groups an account is in.
pub fn groups_of(user_id: i64) -> Vec<i64> {
    GROUPS
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .filter(|(_, g)| g.members.contains(&user_id))
        .map(|(id, _)| *id)
        .collect()
}

pub fn unlocked(group: i64) -> bool {
    lock(&KEYS).contains_key(&group)
}

pub fn key(group: i64) -> Option<Key> {
    lock(&KEYS).get(&group).copied()
}

/// Puts a group's key in memory. True when it wasn't there before.
pub fn insert(group: i64, gk: Key) -> bool {
    lock(&KEYS).insert(group, gk).is_none()
}

pub fn forget(group: i64) {
    lock(&KEYS).remove(&group);
    lock(&WRAPPED).retain(|(g, _)| *g != group);
}

pub fn is_wrapped(group: i64, cred: &str) -> bool {
    lock(&WRAPPED).contains(&(group, cred.to_string()))
}

pub fn mark_wrapped(group: i64, cred: &str) {
    lock(&WRAPPED).insert((group, cred.to_string()));
}

/// Forgets what's known about one account's wraps (it left a group).
pub fn unmark_user(prefix: &str) {
    lock(&WRAPPED).retain(|(_, c)| !c.starts_with(prefix));
}

/// Marks a file as being rewritten; reads of it wait (as if locked) until the guard drops.
pub struct Busy(PathBuf);

impl Busy {
    /// Marks it unless something else is rewriting it right now.
    pub fn try_new(p: &Path) -> Option<Self> {
        lock(&BUSY)
            .insert(p.to_path_buf())
            .then(|| Busy(p.to_path_buf()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        lock(&BUSY).remove(&self.0);
    }
}

/// The key that opens the sealed file at `path` (header `h`): the group must be unlocked and the
/// file must be in one of its folders (or the thumbnail cache).
pub fn key_for(path: &Path, h: &Header) -> io::Result<Key> {
    if lock(&BUSY).contains(path) {
        return Err(locked());
    }
    let inside = CACHE_DIR.get().is_some_and(|d| path.starts_with(d))
        || GROUPS
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(&h.group)
            .is_some_and(|g| g.roots.iter().any(|r| path.starts_with(r)));
    if !inside {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "this encrypted file isn't in its group's folder",
        ));
    }
    key(h.group).ok_or_else(locked)
}

/// Opens a sealed file for reading, or None when it isn't sealed.
pub fn opener(path: &Path) -> io::Result<Option<(std::fs::File, Opener)>> {
    let mut f = std::fs::File::open(path)?;
    let Some(h) = header_of(&mut f)? else {
        return Ok(None);
    };
    let gk = key_for(path, &h)?;
    Ok(Some((f, Opener::new(&gk, h))))
}

/// The plaintext of a sealed file into `dst`.
pub fn open_file(path: &Path, dst: &Path) -> io::Result<()> {
    let Some((mut f, o)) = opener(path)? else {
        std::fs::copy(path, dst)?;
        return Ok(());
    };
    let mut out = io::BufWriter::new(std::fs::File::create(dst)?);
    o.all(&mut f, &mut out)?;
    out.into_inner().map_err(|e| e.into_error())?.sync_all()
}

/// A whole file's bytes, opened if sealed (thumbnails, previews).
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let data = std::fs::read(path)?;
    let Some(h) = header_of(&mut &data[..])? else {
        return Ok(data);
    };
    let gk = key_for(path, &h)?;
    let mut out = Vec::with_capacity(h.len as usize);
    Opener::new(&gk, h).all(&mut io::Cursor::new(&data), &mut out)?;
    Ok(out)
}

/// BLAKE3 of a file's content: of the plaintext, when it's sealed.
pub fn hash_file(path: &Path) -> io::Result<String> {
    let mut h = blake3::Hasher::new();
    match opener(path)? {
        Some((mut f, o)) => o.all(&mut f, &mut h)?,
        None => {
            h.update_reader(std::fs::File::open(path)?)?;
        }
    }
    Ok(h.finalize().to_hex().to_string())
}

/// A file's length as phones know it: the plaintext's, when it's sealed.
pub fn plain_len(path: &Path) -> io::Result<u64> {
    let md = std::fs::metadata(path)?;
    if md.len() < HEADER_LEN as u64 {
        return Ok(md.len());
    }
    Ok(match sealed(path)? {
        Some(h) => h.len,
        None => md.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn seal_and_open_any_range() {
        let gk: Key = random();
        for n in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 17] {
            let data = sample(n);
            let sealed_bytes = seal_bytes(&gk, 7, &data);
            let h = header_of(&mut &sealed_bytes[..]).unwrap().unwrap();
            assert_eq!((h.group, h.len), (7, n as u64));
            assert_eq!(h.sealed_len(), sealed_bytes.len() as u64);
            let o = Opener::new(&gk, h);
            let mut all = vec![];
            o.all(&mut io::Cursor::new(&sealed_bytes), &mut all)
                .unwrap();
            assert_eq!(all, data, "n = {n}");
            for (s, e) in [
                (0, 0),
                (5, CHUNK + 3),
                (CHUNK - 1, CHUNK),
                (n / 2, n.saturating_sub(1)),
            ] {
                if n == 0 || e >= n || s > e {
                    continue;
                }
                let mut got = vec![];
                o.range(
                    &mut io::Cursor::new(&sealed_bytes),
                    s as u64,
                    e as u64,
                    |b| {
                        got.extend_from_slice(b);
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(got, data[s..=e], "n = {n}, {s}..={e}");
            }
        }
    }

    #[test]
    fn plain_reader_reads_and_seeks() {
        let gk: Key = random();
        let data = sample(3 * CHUNK + 100);
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.bin");
        std::fs::write(&p, seal_bytes(&gk, 9, &data)).unwrap();
        let mut f = std::fs::File::open(&p).unwrap();
        let h = header_of(&mut f).unwrap().unwrap();
        let mut r = PlainReader::new(f, Opener::new(&gk, h));
        let mut all = vec![];
        r.read_to_end(&mut all).unwrap();
        assert_eq!(all, data);
        for at in [0, 1, CHUNK - 3, CHUNK, 2 * CHUNK + 7, data.len() - 1] {
            r.seek(SeekFrom::Start(at as u64)).unwrap();
            let mut b = [0u8; 10];
            let n = r.read(&mut b).unwrap();
            assert_eq!(&b[..n], &data[at..(at + n).min(data.len())], "at {at}");
        }
        assert_eq!(r.seek(SeekFrom::End(0)).unwrap(), data.len() as u64);
    }

    #[test]
    fn tampering_and_wrong_keys_fail() {
        let gk: Key = random();
        let data = sample(2 * CHUNK + 5);
        let good = seal_bytes(&gk, 1, &data);
        let open = |b: &[u8], k: &Key| {
            let h = header_of(&mut &b[..]).unwrap().unwrap();
            Opener::new(k, h).all(&mut io::Cursor::new(b), &mut vec![])
        };
        assert!(open(&good, &gk).is_ok());
        assert!(open(&good, &random()).is_err(), "wrong key");
        let mut flipped = good.clone();
        flipped[HEADER_LEN + 10] ^= 1;
        assert!(open(&flipped, &gk).is_err(), "changed byte");
        let mut cut = good.clone();
        cut.truncate(HEADER_LEN + CHUNK + TAG);
        assert!(open(&cut, &gk).is_err(), "cut short");
        let mut regrouped = good.clone();
        regrouped[6] = 2;
        assert!(open(&regrouped, &gk).is_err(), "header changed");
        assert!(header_of(&mut &data[..]).unwrap().is_none(), "plain file");
    }

    #[test]
    fn wraps_open_only_with_their_key() {
        let gk: Key = random();
        let salt: [u8; 16] = random();
        let kek = kek_password("correct horse battery", &salt);
        let w = wrap(&kek, &gk);
        assert_eq!(unwrap(&kek, &w), Some(gk));
        assert_eq!(unwrap(&kek_password("wrong", &salt), &w), None);
        let code = new_recovery_code();
        assert_eq!(code.len(), 29);
        let n = normalize_code(&code.to_lowercase().replace('-', " "));
        let k1 = kek_secret(RECOVERY_KEK, n.as_bytes(), &salt);
        assert_eq!(unwrap(&k1, &wrap(&k1, &gk)), Some(gk));
    }
}
