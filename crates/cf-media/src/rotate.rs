//! Turning photos and videos without re-encoding them. Which way up they're shown is metadata (a
//! JPEG's EXIF Orientation, a HEIF/AVIF image's `irot`, an MP4/MOV video track's display matrix),
//! so a turn rewrites a few bytes and keeps every pixel, sample, date and other tag. Pure, bounded
//! parsing (no decoding), like the location patches.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use anyhow::Result;

use crate::gps::{self, Cur, Patch, boxes, find_box};

/// What turning a file takes: bytes overwritten in place, and at most one stretch replaced by
/// bytes of another length.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    /// At offsets of the file as it is; never inside `splice`'s cut.
    pub patches: Vec<Patch>,
    pub splice: Option<Splice>,
}

/// `cut` bytes at `at` replaced by `insert`: a JPEG given EXIF or an Orientation tag, a HEIF image
/// given an `irot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splice {
    pub at: u64,
    pub cut: u64,
    pub insert: Vec<u8>,
}

impl Edit {
    /// The file's length after the edit, from its length before.
    pub fn new_len(&self, len: u64) -> u64 {
        match &self.splice {
            None => len,
            Some(s) => len - s.cut + s.insert.len() as u64,
        }
    }
}

/// Why a file can't be turned, said for people.
#[derive(Debug)]
pub struct CantTurn(pub String);

impl fmt::Display for CantTurn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CantTurn {}

fn cant(why: &str) -> anyhow::Error {
    anyhow::Error::new(CantTurn(why.into()))
}

/// Said when a file is of a kind (or built in a way) this can't turn.
pub const UNSUPPORTED: &str =
    "Only JPEG, HEIC and AVIF photos and MP4 or MOV videos can be turned.";
const DAMAGED: &str = "This file is damaged, so it can't be turned.";
const BAD_EXIF: &str = "This photo's EXIF can't be read, so it can't be turned.";
const BAD_HEIF: &str = "This photo's HEIF data can't be read, so it can't be turned.";

/// What turning the file read from `f` by `quarters` × 90° clockwise takes. A file this can't turn
/// gives an error whose cause is [`CantTurn`]; others are the file's read errors.
pub fn plan_turn<R: Read + Seek>(f: &mut R, quarters: u8) -> Result<Edit> {
    let q = quarters % 4;
    if q == 0 {
        return Err(cant("A whole turn changes nothing."));
    }
    let plan = (|| {
        f.seek(SeekFrom::Start(0))?;
        let head = gps::read_head(f)?;
        if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return jpeg(f, q);
        }
        if gps::is_bmff_head(&head) {
            let tops = top_level(f)?;
            let moov = tops.iter().find(|b| &b.kind == b"moov");
            // An image file (its `meta` names a primary item); a video can have a `meta` too.
            if let Some(meta) = tops.iter().find(|b| &b.kind == b"meta")
                && let Ok(mb) = gps::read_at(f, meta.at, meta.len)
                && find_box(&mb, meta.hdr as usize + 4..mb.len(), b"pitm").is_some()
            {
                return heif(f, meta, q, moov.is_some());
            }
            if let Some(moov) = moov {
                return video(f, moov, q);
            }
        }
        Err(cant(UNSUPPORTED))
    })();
    // A file that ends where its own structure says there's more is damaged, not unreadable.
    plan.map_err(|e| match e.downcast_ref::<io::Error>() {
        Some(io) if io.kind() == io::ErrorKind::UnexpectedEof => cant(DAMAGED),
        _ => e,
    })
}

/// The source, read from its start, as it reads after `edit`: for hashing, copying or sealing it.
/// It reads every byte of the source once, front to back (what's cut is read and dropped), so a
/// hashing reader under it sees the file as it was.
pub fn edited<R: Read>(src: R, edit: Edit) -> Edited<R> {
    Edited {
        src,
        edit,
        src_pos: 0,
        inserted: 0,
        past_splice: false,
    }
}

/// See [`edited`].
pub struct Edited<R> {
    src: R,
    edit: Edit,
    /// How far into the source.
    src_pos: u64,
    /// How much of the splice's insert was given out.
    inserted: usize,
    past_splice: bool,
}

impl<R> Edited<R> {
    /// The source back (once it's been read through).
    pub fn into_inner(self) -> R {
        self.src
    }
}

impl<R: Read> Read for Edited<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut limit = buf.len();
        if let Some(s) = self.edit.splice.as_ref().filter(|_| !self.past_splice) {
            if self.src_pos >= s.at {
                let n = buf.len().min(s.insert.len() - self.inserted);
                buf[..n].copy_from_slice(&s.insert[self.inserted..self.inserted + n]);
                self.inserted += n;
                if self.inserted == s.insert.len() {
                    let dropped = io::copy(&mut (&mut self.src).take(s.cut), &mut io::sink())?;
                    if dropped != s.cut {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    self.src_pos += s.cut;
                    self.past_splice = true;
                }
                if n > 0 {
                    return Ok(n);
                }
            } else {
                limit = limit.min((s.at - self.src_pos) as usize);
            }
        }
        let n = self.src.read(&mut buf[..limit])?;
        for p in &self.edit.patches {
            p.apply(&mut buf[..n], self.src_pos);
        }
        self.src_pos += n as u64;
        Ok(n)
    }
}

// ---------------------------------------------------------------------------
// EXIF orientation
// ---------------------------------------------------------------------------

/// Each EXIF orientation (1..=8) as (mirrored left↔right first, then this many clockwise quarter
/// turns): what turns the stored pixels into the picture shown.
const PARTS: [(bool, u8); 8] = [
    (false, 0), // 1
    (true, 0),  // 2: mirrored
    (false, 2), // 3: upside down
    (true, 2),  // 4: mirrored top↔bottom
    (true, 3),  // 5
    (false, 1), // 6: turned right
    (true, 1),  // 7
    (false, 3), // 8: turned left
];

/// Orientation `o` turned `q` more quarter turns clockwise (an unknown value counts as 1).
pub fn turned(o: u8, q: u8) -> u8 {
    let (mirror, r) = PARTS[usize::from(o.clamp(1, 8)) - 1];
    let want = (mirror, (r + q) % 4);
    PARTS
        .iter()
        .position(|&p| p == want)
        .map_or(1, |i| i as u8 + 1)
}

/// A TIFF block (EXIF) in either byte order.
struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
}

impl<'a> Tiff<'a> {
    fn parse(b: &'a [u8]) -> Option<Self> {
        match b.get(..4)? {
            b"II*\0" => Some(Tiff { b, le: true }),
            b"MM\0*" => Some(Tiff { b, le: false }),
            _ => None,
        }
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let s = self.b.get(at..at + 2)?;
        Some(if self.le {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let s = self.b.get(at..at + 4)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some(if self.le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }

    fn put16(&self, v: u16) -> [u8; 2] {
        if self.le {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    fn put32(&self, v: u32) -> [u8; 4] {
        if self.le {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    /// IFD0: where its entries start and how many there are.
    fn ifd0(&self) -> Option<(usize, usize)> {
        let at = self.u32(4)? as usize;
        let count = usize::from(self.u16(at)?);
        let entries = at + 2;
        // The entries, then the next IFD's offset.
        (self.b.len() >= entries + 12 * count + 4).then_some((entries, count))
    }

    /// IFD0's Orientation entry: (where it starts, its type, its value).
    fn orientation(&self) -> Option<Option<(usize, u16, u8)>> {
        let (entries, count) = self.ifd0()?;
        Some((0..count).map(|i| entries + 12 * i).find_map(|e| {
            (self.u16(e) == Some(ORIENTATION)).then(|| {
                let ty = self.u16(e + 2).unwrap_or(3);
                let v = match ty {
                    4 => self.u32(e + 8).unwrap_or(1) as u8,
                    _ => self.u16(e + 8).unwrap_or(1) as u8,
                };
                (e, ty, v)
            })
        }))
    }

    /// The bytes after an entry's tag that give it `value` (written as stored: a LONG stays a
    /// LONG; anything else becomes a plain SHORT), and where they go relative to the entry.
    fn value_bytes(&self, ty: u16, value: u8) -> (usize, Vec<u8>) {
        if ty == 4 {
            return (8, self.put32(u32::from(value)).to_vec());
        }
        let mut b = Vec::with_capacity(10);
        b.extend(self.put16(3));
        b.extend(self.put32(1));
        b.extend(self.put16(u16::from(value)));
        b.extend([0, 0]);
        (2, b)
    }
}

const ORIENTATION: u16 = 0x0112;

/// A TIFF block holding only an Orientation tag (little-endian).
fn new_tiff(o: u8) -> Vec<u8> {
    let mut t = b"II*\0".to_vec();
    t.extend(8u32.to_le_bytes());
    t.extend(1u16.to_le_bytes());
    t.extend(ORIENTATION.to_le_bytes());
    t.extend(3u16.to_le_bytes()); // SHORT
    t.extend(1u32.to_le_bytes());
    t.extend(u16::from(o).to_le_bytes());
    t.extend([0, 0]);
    t.extend(0u32.to_le_bytes()); // no next IFD
    t
}

/// An APP1 segment (marker and length included) carrying `tiff` as EXIF.
fn app1(tiff: &[u8]) -> Result<Vec<u8>> {
    let len = 2 + 6 + tiff.len();
    if len > 0xFFFF {
        return Err(cant(
            "This photo's EXIF is too big to change, so it can't be turned.",
        ));
    }
    let mut s = vec![0xFF, 0xE1];
    s.extend((len as u16).to_be_bytes());
    s.extend(b"Exif\0\0");
    s.extend(tiff);
    Ok(s)
}

fn jpeg<R: Read + Seek>(f: &mut R, q: u8) -> Result<Edit> {
    // The metadata segments come before the image data (Start of Scan).
    let mut pos = 2u64;
    let mut after_app0 = None;
    let mut leading_app0 = true;
    loop {
        let mut m = [0u8; 2];
        f.seek(SeekFrom::Start(pos))?;
        f.read_exact(&mut m)?;
        if m[0] != 0xFF {
            return Err(cant(DAMAGED));
        }
        let mut marker = m[1];
        while marker == 0xFF {
            // Fill bytes before a marker.
            f.read_exact(&mut m[1..2])?;
            marker = m[1];
            pos += 1;
        }
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            pos += 2;
            continue;
        }
        let mut l = [0u8; 2];
        f.read_exact(&mut l)?;
        let len = u64::from(u16::from_be_bytes(l));
        if len < 2 {
            return Err(cant(DAMAGED));
        }
        if marker == 0xE1 && len >= 2 + 6 + 8 {
            let data = gps::read_at(f, pos + 4, len - 2)?;
            if data.starts_with(b"Exif\0\0") {
                return exif_turn(&data, pos, len, q);
            }
        }
        // A new APP1 goes after JFIF's APP0 (and its extension), where readers look for it.
        leading_app0 &= marker == 0xE0;
        if leading_app0 {
            after_app0 = Some(pos + 2 + len);
        }
        pos += 2 + len;
    }
    Ok(Edit {
        patches: vec![],
        splice: Some(Splice {
            at: after_app0.unwrap_or(2),
            cut: 0,
            insert: app1(&new_tiff(turned(1, q)))?,
        }),
    })
}

/// `data`: an APP1 payload ("Exif\0\0" + TIFF) whose segment starts at `seg` with length `len`.
fn exif_turn(data: &[u8], seg: u64, len: u64, q: u8) -> Result<Edit> {
    let tb = &data[6..];
    let t = Tiff::parse(tb).ok_or_else(|| cant(BAD_EXIF))?;
    let tiff_at = seg + 4 + 6; // where the TIFF block starts in the file
    if let Some((e, ty, cur)) = t.orientation().ok_or_else(|| cant(BAD_EXIF))? {
        let (off, bytes) = t.value_bytes(ty, turned(cur, q));
        return Ok(Edit {
            patches: vec![Patch {
                offset: tiff_at + (e + off) as u64,
                bytes,
            }],
            splice: None,
        });
    }
    // No Orientation tag: IFD0 again with it added, at the end of the TIFF block (everything the
    // entries point to stays where it is), and the header pointed at the new one.
    let (entries, count) = t.ifd0().ok_or_else(|| cant(BAD_EXIF))?;
    let mut out = tb.to_vec();
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let new_at = out.len();
    let mut list: Vec<Vec<u8>> = (0..count)
        .map(|i| tb[entries + 12 * i..entries + 12 * (i + 1)].to_vec())
        .collect();
    let mut o = t.put16(ORIENTATION).to_vec();
    o.extend(t.value_bytes(3, turned(1, q)).1);
    list.push(o);
    list.sort_by_key(|e| t.u16_of(e));
    out.extend(t.put16(list.len() as u16));
    for e in &list {
        out.extend(e);
    }
    // The next IFD (the thumbnail's), as it was.
    out.extend(&tb[entries + 12 * count..entries + 12 * count + 4]);
    let header = u32::try_from(new_at).map_err(|_| cant(BAD_EXIF))?;
    out[4..8].copy_from_slice(&t.put32(header));
    Ok(Edit {
        patches: vec![],
        splice: Some(Splice {
            at: seg,
            cut: 2 + len,
            insert: app1(&out)?,
        }),
    })
}

impl Tiff<'_> {
    /// The tag of an entry's bytes.
    fn u16_of(&self, e: &[u8]) -> u16 {
        if self.le {
            u16::from_le_bytes([e[0], e[1]])
        } else {
            u16::from_be_bytes([e[0], e[1]])
        }
    }
}

// ---------------------------------------------------------------------------
// ISOBMFF: MP4/MOV video tracks, HEIF/AVIF images
// ---------------------------------------------------------------------------

/// A top-level box: where it starts, how long its header is, its whole length.
struct Top {
    kind: [u8; 4],
    at: u64,
    hdr: u64,
    len: u64,
}

fn top_level<R: Read + Seek>(f: &mut R) -> Result<Vec<Top>> {
    let end = f.seek(SeekFrom::End(0))?;
    let (mut pos, mut out) = (0, Vec::new());
    while pos + 8 <= end {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(pos))?;
        f.read_exact(&mut h[..8])?;
        let (hdr, len) = match u32::from_be_bytes([h[0], h[1], h[2], h[3]]) {
            1 => {
                f.read_exact(&mut h[8..])?;
                (16, u64::from_be_bytes(h[8..16].try_into()?))
            }
            0 => (8, end - pos),
            s => (8, u64::from(s)),
        };
        if len < hdr || len > end - pos {
            break;
        }
        out.push(Top {
            kind: [h[4], h[5], h[6], h[7]],
            at: pos,
            hdr,
            len,
        });
        pos += len;
    }
    Ok(out)
}

/// The display matrices (a, b, c, d in 16.16) of a turn of 0, 1, 2 or 3 quarters clockwise, as
/// phones write them (Android's `setOrientationHint`, ffmpeg's display matrix, iPhones).
const MATRIX: [(i32, i32, i32, i32); 4] = [
    (0x10000, 0, 0, 0x10000),
    (0, 0x10000, -0x10000, 0),
    (-0x10000, 0, 0, -0x10000),
    (0, -0x10000, 0x10000, 0),
];

fn video<R: Read + Seek>(f: &mut R, moov: &Top, q: u8) -> Result<Edit> {
    const ODD: &str = "This video is turned or mirrored in a way that can't be changed here.";
    let base = moov.at + moov.hdr;
    let m = gps::read_at(f, base, moov.len - moov.hdr)?;
    let mut patches = Vec::new();
    for trak in boxes(&m, 0..m.len()).filter(|b| &b.kind == b"trak") {
        let Some(mdia) = find_box(&m, trak.body.clone(), b"mdia") else {
            continue;
        };
        let Some(hdlr) = find_box(&m, mdia, b"hdlr") else {
            continue;
        };
        if m.get(hdlr.start + 8..hdlr.start + 12) != Some(b"vide") {
            continue;
        }
        let tkhd = find_box(&m, trak.body.clone(), b"tkhd").ok_or_else(|| cant(DAMAGED))?;
        let mx = tkhd.start
            + if m.get(tkhd.start) == Some(&1) {
                52
            } else {
                40
            };
        // The matrix, then the track's width and height.
        if mx + 44 > tkhd.end {
            return Err(cant(DAMAGED));
        }
        let at = |i: usize| i32::from_be_bytes(m[mx + 4 * i..mx + 4 * i + 4].try_into().unwrap());
        let now = (at(0), at(1), at(3), at(4));
        let cur = MATRIX
            .iter()
            .position(|&x| x == now)
            .ok_or_else(|| cant(ODD))?;
        let r = (cur + usize::from(q)) % 4;
        let (a, b, c, d) = MATRIX[r];
        // iPhones move the turned picture back into view (x, y); Android and ffmpeg leave it at 0
        // and players don't mind. Kept the way the file had it.
        let (tx, ty) = if at(6) == 0 && at(7) == 0 {
            (0, 0)
        } else {
            let (w, h) = (at(9), at(10));
            [(0, 0), (h, 0), (w, h), (0, w)][r]
        };
        let mut bytes = Vec::with_capacity(36);
        for v in [a, b, 0, c, d, 0, tx, ty, 0x4000_0000] {
            bytes.extend(v.to_be_bytes());
        }
        patches.push(Patch {
            offset: base + mx as u64,
            bytes,
        });
    }
    if patches.is_empty() {
        return Err(cant("This video has no picture to turn."));
    }
    Ok(Edit {
        patches,
        splice: None,
    })
}

/// One item's property associations in an `ipma` box.
struct Assoc {
    /// Its `ipma` box's offset, and whether that box's links take two bytes.
    ipma_at: usize,
    wide: bool,
    /// (property index, offset of the link), in order.
    links: Vec<(usize, usize)>,
    /// Where its association count is, and where its last link ends.
    count_at: usize,
    end: usize,
}

/// Each item's associations (the first entry naming it).
fn associations(m: &[u8], iprp: Range<usize>) -> Option<HashMap<u64, Assoc>> {
    let mut out = HashMap::new();
    for ipma in boxes(m, iprp).filter(|b| &b.kind == b"ipma") {
        let mut c = Cur {
            b: &m[..ipma.body.end],
            p: ipma.body.start,
        };
        let vf = c.uint(4)?;
        let (version, wide) = (vf >> 24, vf & 1 == 1);
        for _ in 0..c.uint(4)? {
            let item = c.uint(if version < 1 { 2 } else { 4 })?;
            let count_at = c.p;
            let mut links = Vec::new();
            for _ in 0..c.uint(1)? {
                let at = c.p;
                let v = if wide {
                    c.uint(2)? & 0x7FFF
                } else {
                    c.uint(1)? & 0x7F
                };
                links.push((v as usize, at));
            }
            out.entry(item).or_insert(Assoc {
                ipma_at: ipma.at,
                wide,
                links,
                count_at,
                end: c.p,
            });
        }
    }
    Some(out)
}

fn primary_item(m: &[u8], body: Range<usize>) -> Option<u64> {
    let p = find_box(m, body, b"pitm")?;
    let mut c = Cur { b: m, p: p.start };
    if c.uint(4)? >> 24 == 0 {
        c.uint(2)
    } else {
        c.uint(4)
    }
}

/// Items that are thumbnails of `primary` (`iref` `thmb`): they turn with it.
fn thumbnails_of(m: &[u8], body: Range<usize>, primary: u64) -> Vec<u64> {
    let Some(iref) = find_box(m, body, b"iref") else {
        return vec![];
    };
    let w = if m.get(iref.start) == Some(&0) { 2 } else { 4 };
    let mut out = vec![];
    for r in boxes(m, iref.start + 4..iref.end).filter(|b| &b.kind == b"thmb") {
        let mut c = Cur {
            b: &m[..r.body.end],
            p: r.body.start,
        };
        let (Some(from), Some(n)) = (c.uint(w), c.uint(2)) else {
            continue;
        };
        for _ in 0..n {
            if c.uint(w) == Some(primary) {
                out.push(from);
            }
        }
    }
    out
}

/// A new link to property `idx` in an item's associations.
struct Link {
    ipma_at: usize,
    wide: bool,
    pos: usize,
    count_at: usize,
    idx: usize,
}

fn heif<R: Read + Seek>(f: &mut R, meta: &Top, q: u8, has_moov: bool) -> Result<Edit> {
    let bad = || cant(BAD_HEIF);
    let mut mb = gps::read_at(f, meta.at, meta.len)?;
    let body = meta.hdr as usize + 4..mb.len(); // a FullBox: version and flags first
    let before = gps::heif_layout_of(&mb[meta.hdr as usize..])
        .ok_or_else(bad)?
        .orientation;
    let primary = primary_item(&mb, body.clone()).ok_or_else(bad)?;
    let iprp = boxes(&mb, body.clone())
        .find(|b| &b.kind == b"iprp")
        .ok_or_else(bad)?;
    let ipco = boxes(&mb, iprp.body.clone())
        .find(|b| &b.kind == b"ipco")
        .ok_or_else(bad)?;
    let props: Vec<([u8; 4], Range<usize>)> = boxes(&mb, ipco.body.clone())
        .map(|b| (b.kind, b.body))
        .collect();
    let assocs = associations(&mb, iprp.body.clone()).ok_or_else(bad)?;
    let kind_of = |i: usize| props.get(i.wrapping_sub(1)).map(|p| p.0);

    // The primary image and its thumbnails turn together.
    let mut items = vec![primary];
    items.extend(thumbnails_of(&mb, body.clone(), primary));
    let mut changed: Vec<usize> = vec![]; // bytes of `mb` changed in place
    let mut new_props: Vec<u8> = vec![]; // `irot` angles to add after the existing properties
    let mut links: Vec<Link> = vec![];
    for item in items {
        let Some(a) = assocs.get(&item) else {
            if item == primary {
                return Err(bad());
            }
            continue;
        };
        let irot = a
            .links
            .iter()
            .position(|&(i, _)| kind_of(i) == Some(*b"irot"));
        let imir = a
            .links
            .iter()
            .position(|&(i, _)| kind_of(i) == Some(*b"imir"));
        // `irot` turns counter-clockwise. Mirrored after turning (the usual order, and where a new
        // `irot` goes), a clockwise turn of the picture adds to it; otherwise it takes away.
        let mirror_after = match (irot, imir) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some(r), Some(m)) => m > r,
        };
        match irot {
            Some(k) => {
                let body = &props[a.links[k].0 - 1].1;
                if body.is_empty() {
                    return Err(bad());
                }
                let at = body.start;
                if changed.contains(&at) {
                    continue; // shared with an item already turned
                }
                let old = *mb.get(at).ok_or_else(bad)?;
                let r = old & 3;
                let new = if mirror_after {
                    (r + q) % 4
                } else {
                    (r + 4 - q) % 4
                };
                mb[at] = (old & !3) | new;
                changed.push(at);
            }
            None => {
                let angle = if mirror_after { q } else { (4 - q) % 4 };
                let k = new_props
                    .iter()
                    .position(|&x| x == angle)
                    .unwrap_or_else(|| {
                        new_props.push(angle);
                        new_props.len() - 1
                    });
                links.push(Link {
                    ipma_at: a.ipma_at,
                    wide: a.wide,
                    // Before the mirroring, so it's turned first.
                    pos: imir.map_or(a.end, |m| a.links[m].1),
                    count_at: a.count_at,
                    idx: props.len() + 1 + k,
                });
            }
        }
    }

    // An EXIF Orientation written to match (as iPhones do) is kept matching, for programs that
    // read it instead of `irot`.
    let meta_range = meta.at..meta.at + meta.len;
    let mut patches = exif_item(f, &mb, body.clone(), before, turned(before, q), &meta_range)?;
    if links.is_empty() {
        patches.extend(changed.iter().map(|&at| Patch {
            offset: meta.at + at as u64,
            bytes: vec![mb[at]],
        }));
        patches.sort_by_key(|p| p.offset);
        return Ok(Edit {
            patches,
            splice: None,
        });
    }

    // New `irot` properties and links to them: the `meta` box grows, so item data stored after it
    // moves along (`iloc` says where). A file that's also a video would need its track's offsets
    // moved too: not done here.
    if has_moov {
        return Err(cant(UNSUPPORTED));
    }
    let prop_bytes: Vec<u8> = new_props
        .iter()
        .flat_map(|&v| [0, 0, 0, 9, b'i', b'r', b'o', b't', v])
        .collect();
    let mut per_ipma: HashMap<usize, u64> = HashMap::new();
    for l in &links {
        if l.idx > if l.wide { 0x7FFF } else { 0x7F } || mb[l.count_at] == 0xFF {
            return Err(bad());
        }
        mb[l.count_at] += 1;
        *per_ipma.entry(l.ipma_at).or_default() += if l.wide { 2 } else { 1 };
    }
    let grown = prop_bytes.len() as u64 + per_ipma.values().sum::<u64>();
    // Sizes and offsets first, while everything found above is still where it was; then the
    // insertions, from the back so the earlier ones stay put.
    if let Some(iloc) = find_box(&mb, body, b"iloc") {
        shift_iloc(&mut mb, iloc, meta_range.end, grown).ok_or_else(bad)?;
    }
    for (&at, &n) in &per_ipma {
        grow(&mut mb, at, n).ok_or_else(bad)?;
    }
    grow(&mut mb, ipco.at, prop_bytes.len() as u64).ok_or_else(bad)?;
    grow(&mut mb, iprp.at, grown).ok_or_else(bad)?;
    grow(&mut mb, 0, grown).ok_or_else(bad)?;
    let mut inserts: Vec<(usize, Vec<u8>)> = links
        .iter()
        .map(|l| {
            let link = if l.wide {
                (0x8000 | l.idx as u16).to_be_bytes().to_vec()
            } else {
                vec![0x80 | l.idx as u8]
            };
            (l.pos, link)
        })
        .collect();
    inserts.push((ipco.body.end, prop_bytes));
    inserts.sort_by_key(|i| std::cmp::Reverse(i.0));
    for (pos, bytes) in inserts {
        mb.splice(pos..pos, bytes);
    }
    Ok(Edit {
        patches,
        splice: Some(Splice {
            at: meta.at,
            cut: meta.len,
            insert: mb,
        }),
    })
}

/// The `Exif` item's Orientation set to `after` when it says `before` (outside the `meta` box).
fn exif_item<R: Read + Seek>(
    f: &mut R,
    m: &[u8],
    body: Range<usize>,
    before: u8,
    after: u8,
    meta: &Range<u64>,
) -> Result<Vec<Patch>> {
    let Some((off, len)) = gps::exif_extent(m, body) else {
        return Ok(vec![]);
    };
    if !(12..=1 << 20).contains(&len) || meta.contains(&off) {
        return Ok(vec![]);
    }
    let data = gps::read_at(f, off, len)?;
    // A 4-byte offset to the TIFF header (after "Exif\0\0", usually), then the TIFF block.
    let skip = 4 + u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let Some(t) = data.get(skip..).and_then(Tiff::parse) else {
        return Ok(vec![]);
    };
    Ok(match t.orientation().flatten() {
        Some((e, ty, v)) if v == before => {
            let (at, bytes) = t.value_bytes(ty, after);
            vec![Patch {
                offset: off + (skip + e + at) as u64,
                bytes,
            }]
        }
        _ => vec![],
    })
}

/// A box's size field (at `at`) grown by `by`.
fn grow(b: &mut [u8], at: usize, by: u64) -> Option<()> {
    match u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) {
        0 => None,
        1 => {
            let v = u64::from_be_bytes(b.get(at + 8..at + 16)?.try_into().ok()?).checked_add(by)?;
            b[at + 8..at + 16].copy_from_slice(&v.to_be_bytes());
            Some(())
        }
        s => {
            let v = u32::try_from(u64::from(s) + by).ok()?;
            b[at..at + 4].copy_from_slice(&v.to_be_bytes());
            Some(())
        }
    }
}

/// Moves `iloc`'s file offsets that point at or past `from` on by `by` (item data in the file,
/// construction method 0); data inside `idat` or other items is relative and stays.
fn shift_iloc(m: &mut [u8], iloc: Range<usize>, from: u64, by: u64) -> Option<()> {
    let mut fix: Vec<(usize, usize, u64)> = Vec::new(); // (where, width, new value)
    {
        let mut c = Cur {
            b: &m[..iloc.end],
            p: iloc.start,
        };
        let version = c.uint(4)? >> 24;
        let sizes = c.uint(2)?;
        let (off_size, len_size, base_size) = (
            (sizes >> 12) as usize,
            ((sizes >> 8) & 15) as usize,
            ((sizes >> 4) & 15) as usize,
        );
        let idx_size = if version == 1 || version == 2 {
            (sizes & 15) as usize
        } else {
            0
        };
        // Fields are 0, 4 or 8 bytes wide; anything else isn't a file this can move.
        if [off_size, len_size, base_size, idx_size]
            .iter()
            .any(|&w| w > 8)
        {
            return None;
        }
        let wide = if version < 2 { 2 } else { 4 };
        for _ in 0..c.uint(wide)? {
            c.uint(wide)?; // item
            let method = if version == 1 || version == 2 {
                c.uint(2)? & 15
            } else {
                0
            };
            let dref = c.uint(2)?;
            let base_at = c.p;
            let base = c.uint(base_size)?;
            let n = c.uint(2)?;
            let in_file = method == 0 && dref == 0;
            let base_moved = in_file && base_size > 0 && base >= from;
            if base_moved {
                fix.push((base_at, base_size, base.checked_add(by)?));
            }
            for _ in 0..n {
                c.uint(idx_size)?;
                let off_at = c.p;
                let off = c.uint(off_size)?;
                c.uint(len_size)?;
                if in_file && !base_moved && off_size > 0 && base.checked_add(off)? >= from {
                    fix.push((off_at, off_size, off.checked_add(by)?));
                }
            }
        }
    }
    for (at, w, v) in fix {
        if w < 8 && v >> (8 * w) != 0 {
            return None; // doesn't fit its field
        }
        let bytes = v.to_be_bytes();
        m[at..at + w].copy_from_slice(&bytes[8 - w..]);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::metadata::Orientation;
    use image::{DynamicImage, RgbImage};
    use std::io::Cursor;

    fn apply(e: &Edit, src: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        edited(Cursor::new(src.to_vec()), e.clone())
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out.len() as u64, e.new_len(src.len() as u64));
        out
    }

    fn plan(src: &[u8], q: u8) -> Edit {
        plan_turn(&mut Cursor::new(src), q).unwrap()
    }

    fn sample() -> DynamicImage {
        // Asymmetric, so every orientation looks different.
        DynamicImage::ImageRgb8(RgbImage::from_fn(6, 4, |x, y| {
            image::Rgb([x as u8 * 40, y as u8 * 60, 7])
        }))
    }

    fn jpeg_bytes() -> Vec<u8> {
        let mut b = Vec::new();
        sample()
            .write_to(&mut Cursor::new(&mut b), image::ImageFormat::Jpeg)
            .unwrap();
        b
    }

    fn orientation_of(b: &[u8]) -> u32 {
        let e = exif::Reader::new()
            .read_from_container(&mut Cursor::new(b))
            .unwrap();
        e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
            .unwrap()
    }

    fn shown(b: &[u8]) -> DynamicImage {
        let mut img = image::load_from_memory(b).unwrap();
        let o = exif::Reader::new()
            .read_from_container(&mut Cursor::new(b))
            .ok()
            .and_then(|e| {
                e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
                    .value
                    .get_uint(0)
            })
            .unwrap_or(1);
        img.apply_orientation(Orientation::from_exif(o as u8).unwrap());
        img
    }

    fn turn_cw(img: &DynamicImage, q: u8) -> DynamicImage {
        match q % 4 {
            1 => img.rotate90(),
            2 => img.rotate180(),
            3 => img.rotate270(),
            _ => img.clone(),
        }
    }

    #[test]
    fn orientations_turn_like_the_pictures_do() {
        let img = sample();
        for o in 1..=8u8 {
            let mut before = img.clone();
            before.apply_orientation(Orientation::from_exif(o).unwrap());
            for q in 1..=3u8 {
                let mut after = img.clone();
                after.apply_orientation(Orientation::from_exif(turned(o, q)).unwrap());
                assert_eq!(
                    after.to_rgb8(),
                    turn_cw(&before, q).to_rgb8(),
                    "orientation {o} turned {q}"
                );
            }
        }
    }

    #[test]
    fn a_jpeg_without_exif_gets_it_and_keeps_its_pixels() {
        let src = jpeg_bytes();
        let e = plan(&src, 1);
        let s = e.splice.as_ref().expect("a new APP1");
        assert_eq!(s.cut, 0);
        assert_eq!(s.at, 20, "after the JFIF APP0");
        let out = apply(&e, &src);
        assert_eq!(orientation_of(&out), 6);
        assert_eq!(shown(&out).to_rgb8(), turn_cw(&shown(&src), 1).to_rgb8());
        // Turned again: now just the tag changes, in place.
        let e2 = plan(&out, 1);
        assert!(e2.splice.is_none());
        let out2 = apply(&e2, &out);
        assert_eq!(out2.len(), out.len());
        assert_eq!(orientation_of(&out2), 3);
        // And back round to upright.
        let out3 = apply(&plan(&out2, 2), &out2);
        assert_eq!(orientation_of(&out3), 1);
        assert_eq!(shown(&out3).to_rgb8(), shown(&src).to_rgb8());
    }

    /// EXIF with other tags but no Orientation, in big-endian order: a copy of IFD0 gets it, and
    /// the other tags still read.
    #[test]
    fn exif_without_orientation_gets_it_and_keeps_the_rest() {
        let src = jpeg_bytes();
        // TIFF (MM): IFD0 with Make = "Pixel" (6 bytes incl. NUL, stored after the IFD).
        let mut t = b"MM\0*".to_vec();
        t.extend(8u32.to_be_bytes());
        t.extend(1u16.to_be_bytes());
        t.extend(0x010Fu16.to_be_bytes()); // Make
        t.extend(2u16.to_be_bytes()); // ASCII
        t.extend(6u32.to_be_bytes());
        t.extend(26u32.to_be_bytes()); // offset of the string
        t.extend(0u32.to_be_bytes());
        t.extend(b"Pixel\0");
        let seg = app1(&t).unwrap();
        let mut with = src[..2].to_vec();
        with.extend(&seg);
        with.extend(&src[2..]);
        let out = apply(&plan(&with, 3), &with);
        assert_eq!(orientation_of(&out), 8);
        let ex = exif::Reader::new()
            .read_from_container(&mut Cursor::new(&out))
            .unwrap();
        let make = ex.get_field(exif::Tag::Make, exif::In::PRIMARY).unwrap();
        assert_eq!(make.display_value().to_string(), "\"Pixel\"");
        assert_eq!(shown(&out).to_rgb8(), turn_cw(&shown(&src), 3).to_rgb8());
    }

    /// Hashing what goes through: the source as it was, every byte, even with a splice.
    #[test]
    fn the_edited_stream_reads_all_of_the_source() {
        struct Counting<R>(R, Vec<u8>);
        impl<R: Read> Read for Counting<R> {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                let n = self.0.read(b)?;
                self.1.extend(&b[..n]);
                Ok(n)
            }
        }
        let src: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
        let e = Edit {
            patches: vec![
                Patch {
                    offset: 10,
                    bytes: vec![1, 2, 3],
                },
                Patch {
                    offset: 4000,
                    bytes: vec![9],
                },
            ],
            splice: Some(Splice {
                at: 100,
                cut: 50,
                insert: vec![7; 80],
            }),
        };
        let mut r = edited(Counting(Cursor::new(src.clone()), vec![]), e.clone());
        let mut out: Vec<u8> = vec![];
        // Small reads, to cross every boundary.
        let mut buf = [0u8; 7];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            out.extend(&buf[..n]);
        }
        assert_eq!(r.src.1, src, "the source passed through whole");
        let mut want = src.clone();
        want[10..13].copy_from_slice(&[1, 2, 3]);
        want[4000] = 9;
        want.splice(100..150, vec![7; 80]);
        assert_eq!(out, want);
    }

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        b.extend(kind);
        b.extend(body);
        b
    }

    fn mp4(tkhd_version: u8, rot: usize, size: Option<(i32, i32)>) -> Vec<u8> {
        let tkhd = |rot: usize| {
            let mut t = vec![tkhd_version, 0, 0, 3];
            t.extend(vec![0; if tkhd_version == 1 { 48 } else { 36 }]);
            let (a, b, c, d) = MATRIX[rot];
            let (w, h) = size.unwrap_or((0, 0));
            let (tx, ty) = [(0, 0), (h, 0), (w, h), (0, w)][rot];
            for v in [a, b, 0, c, d, 0, tx, ty, 0x4000_0000] {
                t.extend(v.to_be_bytes());
            }
            t.extend(w.to_be_bytes());
            t.extend(h.to_be_bytes());
            t
        };
        let hdlr = |kind: &[u8; 4]| [&[0u8; 8][..], kind, &[0; 13]].concat();
        let trak = |rot, kind| {
            bx(
                b"trak",
                &[
                    bx(b"tkhd", &tkhd(rot)),
                    bx(b"mdia", &bx(b"hdlr", &hdlr(kind))),
                ]
                .concat(),
            )
        };
        let mut f = bx(b"ftyp", b"isom\0\0\0\0isom");
        f.extend(bx(b"mdat", &[1, 2, 3, 4]));
        f.extend(bx(
            b"moov",
            &[bx(b"mvhd", &[0; 100]), trak(0, b"soun"), trak(rot, b"vide")].concat(),
        ));
        f
    }

    /// Each track's turn, and its matrix's (x, y).
    fn tracks(f: &[u8]) -> Vec<(usize, (i32, i32))> {
        let tops = top_level(&mut Cursor::new(f)).unwrap();
        let moov = tops.iter().find(|t| &t.kind == b"moov").unwrap();
        let m = &f[(moov.at + moov.hdr) as usize..(moov.at + moov.len) as usize];
        boxes(m, 0..m.len())
            .filter(|b| &b.kind == b"trak")
            .map(|t| {
                let k = find_box(m, t.body.clone(), b"tkhd").unwrap();
                let mx = k.start + if m[k.start] == 1 { 52 } else { 40 };
                let at = |i: usize| {
                    i32::from_be_bytes(m[mx + 4 * i..mx + 4 * i + 4].try_into().unwrap())
                };
                let r = MATRIX
                    .iter()
                    .position(|&x| x == (at(0), at(1), at(3), at(4)))
                    .unwrap();
                (r, (at(6), at(7)))
            })
            .collect()
    }

    #[test]
    fn a_video_track_turns_and_the_sound_doesnt() {
        for v in [0u8, 1] {
            let src = mp4(v, 1, None);
            let out = apply(&plan(&src, 1), &src);
            assert_eq!(out.len(), src.len());
            assert_eq!(tracks(&out), vec![(0, (0, 0)), (2, (0, 0))]);
            let back = apply(&plan(&out, 2), &out);
            assert_eq!(tracks(&back), vec![(0, (0, 0)), (0, (0, 0))]);
        }
    }

    /// An iPhone's portrait video (turned a quarter, picture moved back into view by its height).
    #[test]
    fn an_iphone_video_keeps_its_picture_in_view() {
        let (w, h) = (1920 << 16, 1080 << 16);
        let src = mp4(0, 1, Some((w, h)));
        assert_eq!(tracks(&src)[1], (1, (h, 0)));
        let out = apply(&plan(&src, 1), &src);
        assert_eq!(tracks(&out)[1], (2, (w, h)));
        let out = apply(&plan(&out, 1), &out);
        assert_eq!(tracks(&out)[1], (3, (0, w)));
        let out = apply(&plan(&out, 1), &out);
        assert_eq!(tracks(&out)[1], (0, (0, 0)));
    }

    /// A HEIF file: ftyp, meta (hdlr, pitm, iinf, iref, iloc → data in mdat, iprp), mdat. Item 1
    /// is the image (data "DATA"), item 2 its thumbnail, item 3 its EXIF (Orientation `exif_o`).
    struct Heif {
        irot: Option<u8>,
        imir: Option<u8>,
        /// The thumbnail's own `irot`, or none (it shares the image's when it has one).
        thumb_irot: Option<Option<u8>>,
        exif_o: u16,
    }

    fn heif_file(h: &Heif) -> Vec<u8> {
        let hdlr = bx(b"hdlr", &[&[0; 8][..], b"pict", &[0; 13]].concat());
        let pitm = bx(b"pitm", &[0, 0, 0, 0, 0, 1]);
        let infe = |id: u8, kind: &[u8; 4]| {
            bx(
                b"infe",
                &[&[2, 0, 0, 0, 0, id, 0, 0][..], kind, b"\0"].concat(),
            )
        };
        let iinf = bx(
            b"iinf",
            &[
                &[0, 0, 0, 0, 0, 3][..],
                &infe(1, b"hvc1"),
                &infe(2, b"hvc1"),
                &infe(3, b"Exif"),
            ]
            .concat(),
        );
        let iref = bx(
            b"iref",
            &[&[0, 0, 0, 0][..], &bx(b"thmb", &[0, 2, 0, 1, 0, 1])].concat(),
        );
        // Properties: 1 ispe, 2 irot?, then imir?, then the thumbnail's irot?
        let mut props = bx(
            b"ispe",
            &[&[0; 4][..], &640u32.to_be_bytes(), &480u32.to_be_bytes()].concat(),
        );
        let mut image_links = vec![0x01];
        let mut n = 1;
        let mut shared_irot = None;
        if let Some(a) = h.irot {
            props.extend(bx(b"irot", &[a]));
            n += 1;
            image_links.push(0x80 | n);
            shared_irot = Some(n);
        }
        if let Some(axis) = h.imir {
            props.extend(bx(b"imir", &[axis]));
            n += 1;
            image_links.push(0x80 | n);
        }
        let mut thumb_links = vec![0x01];
        match h.thumb_irot {
            Some(Some(a)) => {
                props.extend(bx(b"irot", &[a]));
                n += 1;
                thumb_links.push(0x80 | n);
            }
            Some(None) => {}
            None => thumb_links.extend(shared_irot.map(|i| 0x80 | i)),
        }
        let ipco = bx(b"ipco", &props);
        let mut ipma = vec![0, 0, 0, 0, 0, 0, 0, 2];
        for (id, l) in [(1u8, &image_links), (2, &thumb_links)] {
            ipma.extend([0, id, l.len() as u8]);
            ipma.extend(l.iter());
        }
        let iprp = bx(b"iprp", &[ipco, bx(b"ipma", &ipma)].concat());
        let mut exif = vec![0, 0, 0, 6];
        exif.extend(b"Exif\0\0");
        let mut tiff = b"MM\0*".to_vec();
        tiff.extend(8u32.to_be_bytes());
        tiff.extend(1u16.to_be_bytes());
        tiff.extend(ORIENTATION.to_be_bytes());
        tiff.extend(3u16.to_be_bytes());
        tiff.extend(1u32.to_be_bytes());
        tiff.extend(h.exif_o.to_be_bytes());
        tiff.extend([0, 0, 0, 0, 0, 0]);
        exif.extend(tiff);
        let mdat_body = [b"DATA".as_slice(), b"THMB", &exif].concat();
        // iloc v0: offset 4, length 4, no base; three items with one extent each.
        let iloc = |data_at: u32| {
            let mut b = vec![0, 0, 0, 0, 0x44, 0x00, 0, 3];
            for (id, off, len) in [(1u16, 0u32, 4u32), (2, 4, 4), (3, 8, exif.len() as u32)] {
                b.extend(id.to_be_bytes());
                b.extend([0, 0, 0, 1]);
                b.extend((data_at + off).to_be_bytes());
                b.extend(len.to_be_bytes());
            }
            bx(b"iloc", &b)
        };
        let meta = |data_at| {
            bx(
                b"meta",
                &[
                    vec![0, 0, 0, 0],
                    hdlr.clone(),
                    pitm.clone(),
                    iinf.clone(),
                    iref.clone(),
                    iloc(data_at),
                    iprp.clone(),
                ]
                .concat(),
            )
        };
        let ftyp = bx(b"ftyp", b"heic\0\0\0\0mif1heic");
        let data_at = (ftyp.len() + meta(0).len() + 8) as u32;
        [ftyp, meta(data_at), bx(b"mdat", &mdat_body)].concat()
    }

    fn meta_of(f: &[u8]) -> Vec<u8> {
        let tops = top_level(&mut Cursor::new(f)).unwrap();
        let meta = tops.iter().find(|t| &t.kind == b"meta").unwrap();
        f[(meta.at + meta.hdr) as usize..(meta.at + meta.len) as usize].to_vec()
    }

    /// The image's orientation, as the gallery reads it.
    fn heif_orientation(f: &[u8]) -> u8 {
        gps::heif_layout_of(&meta_of(f)).unwrap().orientation
    }

    /// Each item's data, read where `iloc` says it is.
    fn heif_items(f: &[u8]) -> Vec<Vec<u8>> {
        let m = meta_of(f);
        let iloc = find_box(&m, 4..m.len(), b"iloc").unwrap();
        (0..3)
            .map(|i| {
                let e = iloc.start + 8 + 14 * i;
                let off = u32::from_be_bytes(m[e + 6..e + 10].try_into().unwrap()) as usize;
                let len = u32::from_be_bytes(m[e + 10..e + 14].try_into().unwrap()) as usize;
                f[off..off + len].to_vec()
            })
            .collect()
    }

    fn exif_orientation(f: &[u8]) -> u16 {
        let exif = &heif_items(f)[2];
        u16::from_be_bytes([exif[4 + 6 + 18], exif[4 + 6 + 19]])
    }

    /// The thumbnail's `irot` angle (0 when it has none).
    fn thumb_angle(f: &[u8]) -> u8 {
        let m = meta_of(f);
        let iprp = find_box(&m, 4..m.len(), b"iprp").unwrap();
        let ipco = find_box(&m, iprp.clone(), b"ipco").unwrap();
        let props: Vec<_> = boxes(&m, ipco).map(|b| (b.kind, b.body)).collect();
        let a = associations(&m, iprp).unwrap();
        a[&2]
            .links
            .iter()
            .find_map(|&(i, _)| (&props[i - 1].0 == b"irot").then(|| m[props[i - 1].1.start]))
            .unwrap_or(0)
    }

    #[test]
    fn a_heif_photo_gets_an_irot_and_its_data_moves_along() {
        let src = heif_file(&Heif {
            irot: None,
            imir: None,
            thumb_irot: Some(None),
            exif_o: 1,
        });
        let items = heif_items(&src);
        assert_eq!(&items[0], b"DATA");
        assert_eq!(heif_orientation(&src), 1);
        let e = plan(&src, 1);
        assert!(e.splice.is_some());
        let out = apply(&e, &src);
        assert_eq!(
            heif_items(&out)[..2],
            items[..2],
            "iloc points at the moved data"
        );
        assert_eq!(heif_orientation(&out), 6);
        assert_eq!(thumb_angle(&out), 3, "the thumbnail turns too");
        assert_eq!(exif_orientation(&out), 6, "EXIF kept matching");
        // Turned again: the irot changes in place.
        let e2 = plan(&out, 1);
        assert!(e2.splice.is_none());
        let out2 = apply(&e2, &out);
        assert_eq!(heif_orientation(&out2), 3);
        assert_eq!(thumb_angle(&out2), 2);
        assert_eq!(exif_orientation(&out2), 3);
        assert_eq!(heif_items(&out2)[..2], items[..2]);
    }

    #[test]
    fn a_heif_photo_with_irot_turns_in_place() {
        // A quarter turn counter-clockwise (orientation 8), shared with its thumbnail; EXIF that
        // doesn't match is left as it is.
        let src = heif_file(&Heif {
            irot: Some(1),
            imir: None,
            thumb_irot: None,
            exif_o: 1,
        });
        assert_eq!(heif_orientation(&src), 8);
        let out = apply(&plan(&src, 1), &src);
        assert_eq!(out.len(), src.len());
        assert_eq!(heif_orientation(&out), 1);
        assert_eq!(thumb_angle(&out), 0);
        assert_eq!(exif_orientation(&out), 1);
    }

    #[test]
    fn a_mirrored_heif_photo_turns_the_right_way() {
        for (irot, axis) in [(None, 0u8), (None, 1), (Some(1), 0), (Some(3), 1)] {
            let src = heif_file(&Heif {
                irot,
                imir: Some(axis),
                thumb_irot: Some(Some(0)),
                exif_o: 1,
            });
            let o = heif_orientation(&src);
            for q in 1..=3 {
                let out = apply(&plan(&src, q), &src);
                assert_eq!(
                    heif_orientation(&out),
                    turned(o, q),
                    "irot {irot:?}, imir {axis}, turned {q}"
                );
                assert_eq!(thumb_angle(&out), (4 - q) % 4);
            }
        }
    }

    /// Damaged files (bytes changed, cut short) are refused or read, never a panic: this runs in
    /// the server. (CI fuzzes it too.)
    #[test]
    fn damaged_files_never_panic() {
        let samples = [
            jpeg_bytes(),
            mp4(1, 1, Some((1920 << 16, 1080 << 16))),
            heif_file(&Heif {
                irot: None,
                imir: Some(0),
                thumb_irot: Some(None),
                exif_o: 1,
            }),
        ];
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for s in &samples {
            for _ in 0..3000 {
                let mut b = s.clone();
                for _ in 0..1 + rnd() % 4 {
                    let i = rnd() as usize % b.len();
                    b[i] = rnd() as u8;
                }
                if rnd() % 4 == 0 {
                    b.truncate(rnd() as usize % b.len());
                }
                if let Ok(e) = plan_turn(&mut Cursor::new(&b), 1 + (rnd() % 3) as u8) {
                    assert!(
                        e.splice
                            .as_ref()
                            .is_none_or(|s| s.at + s.cut <= b.len() as u64)
                    );
                    let mut out = Vec::new();
                    let _ = edited(Cursor::new(&b), e).read_to_end(&mut out);
                }
            }
        }
    }

    #[test]
    fn other_files_say_what_can_be_turned() {
        let png = b"\x89PNG\r\n\x1a\n rest".to_vec();
        let err = plan_turn(&mut Cursor::new(png), 1).unwrap_err();
        assert_eq!(err.downcast_ref::<CantTurn>().unwrap().0, UNSUPPORTED);
        let cut_short = jpeg_bytes()[..30].to_vec();
        let err = plan_turn(&mut Cursor::new(cut_short), 1).unwrap_err();
        assert_eq!(err.downcast_ref::<CantTurn>().unwrap().0, DAMAGED);
    }
}
