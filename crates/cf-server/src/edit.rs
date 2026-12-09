//! Editing photos and videos: turning them the right way up. For admins, and for accounts given
//! "Can edit photos" (Settings → Users): any photo or video they can see, whoever's phone it came
//! from, in a library CloudForm may write to.
//!
//! Nothing is re-encoded (`cf_media::rotate` changes only how the file says it's turned), and the
//! file changes in place: the same file, name, id, albums, hearts and links, and the same dates.
//! Its modified time moves within its second (a millisecond, where the drive keeps those), so
//! nothing shown changes but backup programs see the file changed and thumbnails are made again.
//!
//! Every version's hash is remembered as the same photo, so phones' backups, Free up space and the
//! nightly self-check count the turned file as the one the phone sent.
//!
//! Crash-safe: what's about to be written is noted first (in the library's `.cloudform/edits`), and
//! an edit a crash interrupted is finished at the next start.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use cf_media::Patch;
use cf_media::rotate::{self, CantTurn, Edit};
use cf_proto::{ItemSummary, RotateRequest, codes};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::auth::Caller;
use crate::crypto;
use crate::error::{ApiResult, AppError};
use crate::library::{self, INTERNAL, Library};
use crate::{cache, fsutil, library_api, private, scanner};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/items/{uid}/rotate", post(rotate_item))
}

/// Admins may edit any photo they see; others when an admin lets them.
pub fn can_edit(c: &Connection, user_id: i64) -> anyhow::Result<bool> {
    Ok(c.query_row(
        "SELECT is_admin = 1 OR can_edit_photos = 1 FROM users WHERE id = ?1",
        [user_id],
        |r| r.get(0),
    )?)
}

async fn may_edit(app: &Arc<App>, caller: &Caller) -> ApiResult<()> {
    let id = caller.user.id;
    if app.state.read(move |c| can_edit(c, id)).await? {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "Your account can't change photos. An admin can allow it under Settings → Users.",
        ))
    }
}

async fn rotate_item(
    State(app): State<Arc<App>>,
    caller: Caller,
    UrlPath(uid): UrlPath<String>,
    Json(r): Json<RotateRequest>,
) -> ApiResult<Json<ItemSummary>> {
    let degrees = r.degrees.rem_euclid(360);
    let quarters = match degrees {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => return Err(AppError::bad("Turn it by 90, 180 or 270 degrees.")),
    };
    may_edit(&app, &caller).await?;
    let (f, lib) = library_api::visible_item(&app, &caller, &uid).await?;
    turn(&app, &f, &lib, quarters, r.op.as_deref()).await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "rotate",
        format!("{}: /{} by {degrees}°", lib.name, f.path),
    )
    .await;
    let (user, libs) = (caller.user.id, caller.lib_sql());
    let item = app
        .cache
        .read(move |c| cache::item(c, user, &libs, &uid))
        .await?
        .ok_or_else(|| AppError::not_found("That photo isn't there anymore."))?;
    Ok(Json(item))
}

/// Turns asked for lately, by their request's `op`: one sent again isn't done twice.
static DONE: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);

fn done_before(op: Option<&str>) -> bool {
    let mut m = DONE.lock().unwrap_or_else(|p| p.into_inner());
    m.retain(|_, at| at.elapsed() < Duration::from_secs(30 * 60));
    op.is_some_and(|op| m.contains_key(op))
}

fn mark_done(op: Option<&str>) {
    if let Some(op) = op.filter(|o| !o.is_empty() && o.len() <= 64) {
        DONE.lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(op.to_string(), Instant::now());
    }
}

/// Turns one photo or video `quarters` × 90° clockwise, and brings everything CloudForm knows
/// about it up to date (its size, thumbnail, placeholder and the version phones are told about).
/// A request whose `op` was done already changes nothing.
pub async fn turn(
    app: &Arc<App>,
    f: &cache::ItemFile,
    lib: &Library,
    quarters: u8,
    op: Option<&str>,
) -> ApiResult<()> {
    if !lib.writable {
        return Err(AppError::read_only());
    }
    if !lib.online() {
        return Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            codes::LIBRARY_OFFLINE,
            "That drive isn't connected.",
        ));
    }
    let lib_id = lib.id;
    let group = app
        .state
        .read(move |c| private::group_of_library(c, lib_id))
        .await?;
    if matches!(group, Some((_, 2))) {
        return Err(AppError::conflict(
            "This folder is being decrypted. Try again when that's done.",
        ));
    }
    let path = library::safe_join(&lib.path, &f.path)?;
    // Out of the background processing (and thumbnails made on request) while it's rewritten.
    let hold = scanner::hold(app, &f.uid).await.ok_or_else(|| {
        AppError::conflict("That photo is busy right now. Try again in a moment.")
    })?;
    // Checked while holding it: a copy of a request still being done waits for it, then sees it.
    if done_before(op) {
        return Ok(());
    }
    let (l2, p2) = (lib.clone(), path.clone());
    let prepared = tokio::task::spawn_blocking(move || prepare(&l2, &p2, quarters))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .map_err(refusal)?;
    // From here on, both versions count as this photo, whatever happens next.
    let (before, after) = (prepared.before.clone(), prepared.after.clone());
    if let Err(e) = app.state.write(move |c| remember(c, &before, &after)).await {
        if let Some(part) = &prepared.part {
            let _ = std::fs::remove_file(part);
        }
        return Err(e.into());
    }
    let after = prepared.after.clone();
    let (l2, p2) = (lib.clone(), path.clone());
    let done = tokio::task::spawn_blocking(move || commit(&l2, &p2, prepared))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .map_err(refusal)?;
    mark_done(op);

    // The file's hash, and the item: processed again now (its size and shape, thumbnail and
    // placeholder, and a new version for everything that shows it). Previews of the old version
    // go; the new ones have the new version in their names.
    let (uid, rel, old_v) = (f.uid.clone(), f.path.clone(), f.thumb_v);
    app.cache
        .write(move |c| {
            c.execute(
                "INSERT INTO hashes(library_id, path, size, mtime, hash) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(library_id, path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime, hash = excluded.hash",
                params![lib_id, rel, done.size as i64, done.mtime, after],
            )?;
            c.execute(
                "UPDATE items SET size = ?2, mtime = ?3, work = 1 WHERE uid = ?1",
                params![uid, done.size as i64, done.mtime],
            )?;
            c.execute("DELETE FROM previews WHERE uid = ?1", [&uid])?;
            Ok(())
        })
        .await?;
    let fmt = app.settings().thumbs.format;
    for s in crate::media::PREVIEW_SIZES {
        let _ = std::fs::remove_file(app.media.preview_path(&f.uid, s, old_v, fmt));
    }
    if let Err(e) = hold.process().await {
        tracing::warn!("processing {} after turning it: {e:#}", f.path);
    }
    drop(hold);
    // An encrypted group's sweep passes over a file while it's being rewritten.
    if group.is_some() {
        private::sweep_library(app, lib_id).await;
    }
    Ok(())
}

/// What a failed turn tells the person.
fn refusal(e: anyhow::Error) -> AppError {
    if let Some(c) = e.downcast_ref::<CantTurn>() {
        return AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            codes::UNSUPPORTED,
            c.0.clone(),
        );
    }
    if crypto::is_locked_any(&e) {
        return AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            codes::READ_ONLY,
            crypto::Locked.to_string(),
        );
    }
    // Windows: another program has the file open (a sharing or lock violation).
    if e.chain()
        .filter_map(|x| x.downcast_ref::<io::Error>())
        .any(|io| matches!(io.raw_os_error(), Some(32 | 33)))
    {
        return AppError::conflict(
            "That file is open in another program. Close it there, then try again.",
        );
    }
    e.into()
}

// ---------------------------------------------------------------------------
// Versions of a photo
// ---------------------------------------------------------------------------

/// The hash a photo had before CloudForm first changed it (`hash` itself when it never did).
fn original_of(c: &Connection, hash: &str) -> rusqlite::Result<String> {
    Ok(c.query_row(
        "SELECT original FROM edited_versions WHERE hash = ?1",
        [hash],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or_else(|| hash.to_string()))
}

/// Every version of the photo with this hash: as it first was and each one CloudForm made, `hash`
/// included. Just `[hash]` for a photo that was never edited.
pub fn versions(c: &Connection, hash: &str) -> anyhow::Result<Vec<String>> {
    let orig = original_of(c, hash)?;
    let mut st = c.prepare_cached("SELECT hash FROM edited_versions WHERE original = ?1")?;
    let mut out: Vec<String> = st
        .query_map([&orig], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for h in [orig, hash.to_string()] {
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Ok(out)
}

/// Are these the same photo, one of them turned by CloudForm?
pub fn same_photo(c: &Connection, a: &str, b: &str) -> anyhow::Result<bool> {
    Ok(a == b || original_of(c, a)? == original_of(c, b)?)
}

fn remember(c: &Connection, before: &str, after: &str) -> anyhow::Result<()> {
    let orig = original_of(c, before)?;
    for h in [before, after] {
        c.execute(
            "INSERT OR IGNORE INTO edited_versions(hash, original) VALUES (?1, ?2)",
            params![h, orig],
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Writing it
// ---------------------------------------------------------------------------

fn edits_dir(lib: &Library) -> PathBuf {
    lib.path.join(INTERNAL).join("edits")
}

/// The file as read, before anything is written: what to write and both versions' hashes.
struct Prepared {
    edit: Edit,
    /// Hashes of the plaintext (what phones know), before and after.
    before: String,
    after: String,
    /// Its length and modified time when read; it's written only if they're still these.
    size: u64,
    mtime: SystemTime,
    /// The whole new file (next to the note), when it's rewritten rather than patched: a change of
    /// length, or a sealed file (sealed again whole, so nothing is ever sealed twice with one key
    /// and nonce).
    part: Option<PathBuf>,
    new_size: u64,
}

/// A reader that hashes what passes through it.
struct Hashing<R> {
    inner: R,
    h: blake3::Hasher,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(b)?;
        self.h.update(&b[..n]);
        Ok(n)
    }
}

/// A writer that hashes what passes through it.
struct HashingW<W> {
    inner: W,
    h: blake3::Hasher,
}

impl<W: Write> Write for HashingW<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(b)?;
        self.h.update(&b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

fn prepare(lib: &Library, path: &Path, q: u8) -> anyhow::Result<Prepared> {
    let md = std::fs::metadata(path)?;
    let (size, mtime) = (md.len(), md.modified()?);
    let sealed = crypto::sealed(path)?;
    let key = match &sealed {
        Some(h) => Some((h.group, crypto::key_for(path, h)?)),
        None => None,
    };
    // The plaintext, from the start.
    let open = || -> io::Result<Box<dyn ReadSeek>> {
        let f = File::open(path)?;
        Ok(match (&sealed, &key) {
            (Some(h), Some((_, k))) => {
                Box::new(crypto::PlainReader::new(f, crypto::Opener::new(k, *h)))
            }
            _ => Box::new(BufReader::new(f)),
        })
    };
    let edit = rotate::plan_turn(&mut open()?, q)?;
    let plain_len = sealed.map_or(size, |h| h.len);
    let new_plain = edit.new_len(plain_len);
    let src = Hashing {
        inner: open()?,
        h: blake3::Hasher::new(),
    };
    let mut edited = rotate::edited(src, edit.clone());
    let (after, part, new_size) = if sealed.is_some() || edit.splice.is_some() {
        // The new copy needs room next to the original for a moment.
        if fsutil::disk_space(&lib.path).is_some_and(|(free, _)| free < new_plain + (256 << 20)) {
            return Err(AppError::new(
                StatusCode::INSUFFICIENT_STORAGE,
                codes::DISK_FULL,
                "There isn't enough free space on the drive to change it.",
            )
            .into());
        }
        let dir = edits_dir(lib);
        std::fs::create_dir_all(&dir)?;
        let part = dir.join(format!("{}.part", hex::encode(crypto::random::<8>())));
        let written = (|| -> anyhow::Result<String> {
            let dst = BufWriter::new(File::create(&part)?);
            let (after, dst) = match &key {
                Some((g, k)) => {
                    let mut dst = dst;
                    (crypto::seal(k, *g, new_plain, &mut edited, &mut dst)?, dst)
                }
                None => {
                    let mut w = HashingW {
                        inner: dst,
                        h: blake3::Hasher::new(),
                    };
                    io::copy(&mut edited, &mut w)?;
                    (w.h.finalize().to_hex().to_string(), w.inner)
                }
            };
            dst.into_inner().map_err(|e| e.into_error())?.sync_all()?;
            Ok(after)
        })();
        let after = match written {
            Ok(a) => a,
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
        };
        let new_size = std::fs::metadata(&part)?.len();
        (after, Some(part), new_size)
    } else {
        let mut h = blake3::Hasher::new();
        io::copy(&mut edited, &mut h)?;
        (h.finalize().to_hex().to_string(), None, size)
    };
    let before = edited.into_inner().h.finalize().to_hex().to_string();
    Ok(Prepared {
        edit,
        before,
        after,
        size,
        mtime,
        part,
        new_size,
    })
}

/// What an edit about to be written says, so a crash can't leave it half done.
#[derive(Serialize, Deserialize)]
struct Note {
    /// The file, relative to the library.
    rel: String,
    /// Its length and modified time (ns since 1970) before the edit, and its length after.
    size: u64,
    mtime_ns: u64,
    new_size: u64,
    /// The whole new file, in the same folder as the note...
    #[serde(default)]
    part: Option<String>,
    /// ...or bytes written in place: (offset, what was there, what goes there), hex.
    #[serde(default)]
    patches: Vec<(u64, String, String)>,
}

/// After writing: the file's length and modified time (ms).
struct Done {
    size: u64,
    mtime: i64,
}

fn ns_of(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

fn ms_of(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `t` moved `step` ms within its second (round to its start past the end), so the time shown
/// stays the same.
fn nudged(t: SystemTime, step: u32) -> SystemTime {
    let Ok(d) = t.duration_since(UNIX_EPOCH) else {
        return t + Duration::from_millis(u64::from(step));
    };
    let ms = (d.subsec_millis() + step) % 1000;
    UNIX_EPOCH + Duration::new(d.as_secs(), ms * 1_000_000 + d.subsec_nanos() % 1_000_000)
}

fn commit(lib: &Library, path: &Path, p: Prepared) -> anyhow::Result<Done> {
    let drop_part = |p: &Prepared| {
        if let Some(part) = &p.part {
            let _ = std::fs::remove_file(part);
        }
    };
    // Changed while it was read (an editor saving it): theirs stays.
    let md = std::fs::metadata(path)?;
    if md.len() != p.size || md.modified()? != p.mtime {
        drop_part(&p);
        return Err(AppError::conflict("That file changed just now. Try again.").into());
    }
    let rel = library::rel_of(&lib.path, path).context("outside the library")?;
    // Never alongside an encryption sweep's rewrite of the same file; sealed readers wait meanwhile.
    let mut busy = None;
    for _ in 0..100 {
        busy = crypto::Busy::try_new(path);
        if busy.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(_busy) = busy else {
        drop_part(&p);
        return Err(AppError::conflict(
            "That file is being encrypted or decrypted. Try again in a moment.",
        )
        .into());
    };
    // Opened for writing before anything is noted: a file another program holds stays exactly as
    // it is, with nothing left behind.
    let opened = match private::open_rewrite(path) {
        Ok(o) => o,
        Err(e) => {
            drop_part(&p);
            return Err(e.into());
        }
    };
    let patches = match &p.part {
        Some(_) => vec![],
        None => {
            let mut f = File::open(path)?;
            let mut out = vec![];
            for x in &p.edit.patches {
                let mut was = vec![0; x.bytes.len()];
                f.seek(SeekFrom::Start(x.offset))?;
                f.read_exact(&mut was)?;
                out.push((x.offset, hex::encode(was), hex::encode(&x.bytes)));
            }
            out
        }
    };
    let note = Note {
        rel,
        size: p.size,
        mtime_ns: ns_of(p.mtime),
        new_size: p.new_size,
        part: p
            .part
            .as_ref()
            .and_then(|x| x.file_name())
            .map(|x| x.to_string_lossy().into_owned()),
        patches,
    };
    let note_path = edits_dir(lib).join(format!("{}.json", hex::encode(crypto::random::<8>())));
    let noted = (|| -> io::Result<()> {
        std::fs::create_dir_all(edits_dir(lib))?;
        let mut nf = File::create(&note_path)?;
        nf.write_all(&serde_json::to_vec(&note)?)?;
        nf.sync_all()
    })();
    if let Err(e) = noted {
        let _ = std::fs::remove_file(&note_path);
        drop_part(&p);
        return Err(e.into());
    }
    let first = nudged(p.mtime, 1);
    let wrote = match &p.part {
        Some(part) => private::rewrite(path, opened, part, first),
        None => patch(path, opened, &p.edit.patches, first),
    };
    // Failed part-way: once more from the note, as the next start would (and failing that, it will).
    if let Err(e) = wrote
        && !matches!(finish(lib, &edits_dir(lib), &note), Ok(true))
    {
        return Err(e.into());
    }
    let mtime = settle(path, p.mtime)?;
    let _ = std::fs::remove_file(&note_path);
    drop_part(&p);
    Ok(Done {
        size: std::fs::metadata(path)?.len(),
        mtime,
    })
}

/// Writes `patches` into the opened file, gives it time `t`, and its read-only mark back.
fn patch(
    path: &Path,
    (mut f, readonly): (File, bool),
    patches: &[Patch],
    t: SystemTime,
) -> io::Result<()> {
    let r = (|| {
        for x in patches {
            f.seek(SeekFrom::Start(x.offset))?;
            f.write_all(&x.bytes)?;
        }
        f.sync_all()?;
        f.set_modified(t)
    })();
    drop(f);
    if readonly {
        private::mark_readonly(path);
    }
    r
}

/// The file's modified time (ms) once it reads differently from `orig`: a drive that can't keep a
/// millisecond's change (exFAT keeps tens of them; FAT32, two seconds) gets a bigger one.
fn settle(path: &Path, orig: SystemTime) -> io::Result<i64> {
    let was = ms_of(orig);
    let now = || std::fs::metadata(path).map(|m| fsutil::mtime_ms(&m));
    let mut cur = now()?;
    for t in [nudged(orig, 10), orig + Duration::from_secs(2)] {
        if cur != was {
            break;
        }
        let (f, readonly) = private::open_rewrite(path)?;
        let r = f.set_modified(t);
        drop(f);
        if readonly {
            private::mark_readonly(path);
        }
        r?;
        cur = now()?;
    }
    Ok(cur)
}

// ---------------------------------------------------------------------------
// After a crash
// ---------------------------------------------------------------------------

/// At startup, before anything reads the libraries: edits a crash interrupted are finished.
pub async fn startup(app: &Arc<App>) {
    let libs = app.state.read(library::all).await.unwrap_or_default();
    for lib in libs {
        if lib.writable && lib.online() {
            let _ = tokio::task::spawn_blocking(move || finish_interrupted(&lib)).await;
        }
    }
}

/// Finishes each noted edit onto a file that's still the one noted, or visibly part-way through
/// being written; a file someone changed since keeps their change. New copies whose note was never
/// written are dropped (the original was never touched).
fn finish_interrupted(lib: &Library) {
    let dir = edits_dir(lib);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let note: Option<Note> = std::fs::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(note) = &note {
            match finish(lib, &dir, note) {
                Ok(true) => tracing::info!("finished an interrupted edit of {}", note.rel),
                Ok(false) => tracing::warn!(
                    "{} changed since its edit was interrupted; left as it is",
                    note.rel
                ),
                Err(e) => tracing::warn!("couldn't finish editing {}: {e:#}", note.rel),
            }
            if let Some(part) = &note.part {
                let _ = std::fs::remove_file(dir.join(part));
            }
        }
        let _ = std::fs::remove_file(&p);
    }
    // Every note is done with: copies still here never got one (this runs before any edit).
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("part") {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

fn finish(lib: &Library, dir: &Path, note: &Note) -> anyhow::Result<bool> {
    let target = library::safe_join(&lib.path, &note.rel)?;
    let md = std::fs::metadata(&target)?;
    let orig = UNIX_EPOCH + Duration::from_nanos(note.mtime_ns);
    let first = nudged(orig, 1);
    match &note.part {
        Some(name) => {
            let part = dir.join(name);
            if std::fs::metadata(&part)?.len() != note.new_size {
                return Ok(false);
            }
            let untouched = md.len() == note.size && fsutil::mtime_ms(&md) == ms_of(orig);
            if !untouched && !private::starts_alike(&target, &part) {
                return Ok(false);
            }
            private::overwrite(&target, &part, first)?;
        }
        None => {
            if md.len() != note.size {
                return Ok(false);
            }
            let mut patches = vec![];
            let mut f = File::open(&target)?;
            for (offset, was, now) in &note.patches {
                let (was, now) = (hex::decode(was)?, hex::decode(now)?);
                let mut have = vec![0; now.len()];
                f.seek(SeekFrom::Start(*offset))?;
                f.read_exact(&mut have)?;
                if have != was && have != now {
                    return Ok(false);
                }
                patches.push(Patch {
                    offset: *offset,
                    bytes: now,
                });
            }
            drop(f);
            patch(&target, private::open_rewrite(&target)?, &patches, first)?;
        }
    }
    settle(&target, orig)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(dir: &Path) -> Library {
        Library {
            id: 1,
            name: "Photos".into(),
            path: dir.to_path_buf(),
            writable: true,
            marker_id: String::new(),
            kind: library::Kind::Photos,
        }
    }

    fn jpeg() -> Vec<u8> {
        let img =
            image::RgbImage::from_fn(8, 4, |x, y| image::Rgb([x as u8 * 30, y as u8 * 50, 9]));
        let mut b = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut io::Cursor::new(&mut b), image::ImageFormat::Jpeg)
            .unwrap();
        b
    }

    fn mtime(p: &Path) -> SystemTime {
        std::fs::metadata(p).unwrap().modified().unwrap()
    }

    #[test]
    fn nudges_stay_within_the_second() {
        let t = UNIX_EPOCH + Duration::new(1_700_000_000, 999_123_456);
        let n = nudged(t, 1);
        assert_eq!(n, UNIX_EPOCH + Duration::new(1_700_000_000, 123_456));
        assert_eq!(
            nudged(UNIX_EPOCH + Duration::new(5, 1_000_000), 10),
            UNIX_EPOCH + Duration::new(5, 11_000_000)
        );
    }

    /// Turned twice: the first time grows the file (a new EXIF block), the second patches it. The
    /// file keeps its date (to the second), changes its millisecond, and both turns read back.
    #[test]
    fn a_turned_file_keeps_its_date_and_reads_turned() {
        let dir = tempfile::tempdir().unwrap();
        let l = lib(dir.path());
        let p = dir.path().join("2019").join("IMG.jpg");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, jpeg()).unwrap();
        let t = UNIX_EPOCH + Duration::new(1_550_000_000, 250_000_000);
        File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(t)
            .unwrap();
        let plain_before = fsutil::hash_file(&p).unwrap();

        let prep = prepare(&l, &p, 1).unwrap();
        assert_eq!(prep.before, plain_before);
        assert!(prep.part.is_some(), "a new EXIF block: rewritten whole");
        let after = prep.after.clone();
        let done = commit(&l, &p, prep).unwrap();
        assert_eq!(fsutil::hash_file(&p).unwrap(), after);
        assert_eq!(done.mtime, ms_of(t) + 1);
        assert_eq!(mtime(&p), t + Duration::from_millis(1));
        assert_eq!(cf_media_orientation(&p), 6);
        assert!(
            std::fs::read_dir(edits_dir(&l)).unwrap().next().is_none(),
            "nothing left behind"
        );

        let prep = prepare(&l, &p, 1).unwrap();
        assert!(prep.part.is_none(), "now just the tag, in place");
        assert_eq!(prep.before, after);
        commit(&l, &p, prep).unwrap();
        assert_eq!(cf_media_orientation(&p), 3);
        assert_eq!(mtime(&p), t + Duration::from_millis(2));
    }

    fn cf_media_orientation(p: &Path) -> u32 {
        exif::Reader::new()
            .read_from_container(&mut BufReader::new(File::open(p).unwrap()))
            .unwrap()
            .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .unwrap()
            .value
            .get_uint(0)
            .unwrap()
    }

    /// A crash after the note: the next start finishes the edit, for a rewrite and for a patch,
    /// and leaves alone a file someone changed since.
    #[test]
    fn an_interrupted_edit_is_finished_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let l = lib(dir.path());
        let p = dir.path().join("a.jpg");
        std::fs::write(&p, jpeg()).unwrap();
        let t = mtime(&p);

        // A rewrite noted but not done.
        let prep = prepare(&l, &p, 1).unwrap();
        let after = prep.after.clone();
        let part = prep.part.clone().unwrap();
        let note = Note {
            rel: "a.jpg".into(),
            size: prep.size,
            mtime_ns: ns_of(prep.mtime),
            new_size: prep.new_size,
            part: Some(part.file_name().unwrap().to_string_lossy().into_owned()),
            patches: vec![],
        };
        std::fs::write(
            edits_dir(&l).join("n1.json"),
            serde_json::to_vec(&note).unwrap(),
        )
        .unwrap();
        // ...and a copy whose note was never written.
        std::fs::write(edits_dir(&l).join("stray.part"), b"x").unwrap();
        finish_interrupted(&l);
        assert_eq!(fsutil::hash_file(&p).unwrap(), after);
        assert_eq!(mtime(&p), nudged(t, 1));
        assert!(std::fs::read_dir(edits_dir(&l)).unwrap().next().is_none());

        // A patch half written (one of its places done), then a crash.
        let prep = prepare(&l, &p, 1).unwrap();
        assert!(prep.part.is_none());
        let after = prep.after.clone();
        let x = &prep.edit.patches[0];
        let mut was = vec![0; x.bytes.len()];
        let mut f = File::open(&p).unwrap();
        f.seek(SeekFrom::Start(x.offset)).unwrap();
        f.read_exact(&mut was).unwrap();
        drop(f);
        let note = Note {
            rel: "a.jpg".into(),
            size: prep.size,
            mtime_ns: ns_of(t),
            new_size: prep.new_size,
            part: None,
            patches: vec![(x.offset, hex::encode(&was), hex::encode(&x.bytes))],
        };
        std::fs::write(
            edits_dir(&l).join("n2.json"),
            serde_json::to_vec(&note).unwrap(),
        )
        .unwrap();
        finish_interrupted(&l);
        assert_eq!(fsutil::hash_file(&p).unwrap(), after);

        // A file changed by someone since its edit was noted: left as they made it.
        std::fs::write(
            edits_dir(&l).join("n3.json"),
            serde_json::to_vec(&note).unwrap(),
        )
        .unwrap();
        std::fs::write(&p, b"someone else's file, the same length? no").unwrap();
        let theirs = fsutil::hash_file(&p).unwrap();
        finish_interrupted(&l);
        assert_eq!(fsutil::hash_file(&p).unwrap(), theirs);
        assert!(std::fs::read_dir(edits_dir(&l)).unwrap().next().is_none());
    }

    #[test]
    fn versions_are_one_photo() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE edited_versions (hash TEXT PRIMARY KEY, original TEXT NOT NULL);",
        )
        .unwrap();
        remember(&c, "a", "b").unwrap();
        remember(&c, "b", "c").unwrap();
        let mut v = versions(&c, "c").unwrap();
        v.sort();
        assert_eq!(v, ["a", "b", "c"]);
        assert!(same_photo(&c, "a", "c").unwrap());
        assert!(same_photo(&c, "b", "a").unwrap());
        assert!(!same_photo(&c, "a", "z").unwrap());
        assert_eq!(versions(&c, "z").unwrap(), ["z"]);
    }
}
