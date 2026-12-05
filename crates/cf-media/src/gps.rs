//! Location removal as same-length in-place patches, and the ISOBMFF reading it shares with HEIF
//! probing. Pure, bounded parsing (no decoding), so it is safe to run in the server process.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// Overwrite `bytes.len()` bytes at `offset`. Patches never change the file length.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub offset: u64,
    pub bytes: Vec<u8>,
}

impl Patch {
    /// Applies the part of this patch that falls inside `buf`, which holds the file from
    /// `buf_offset` on (so patches can be applied while streaming a file in chunks).
    pub fn apply(&self, buf: &mut [u8], buf_offset: u64) {
        let start = self.offset.max(buf_offset);
        let end = (self.offset + self.bytes.len() as u64).min(buf_offset + buf.len() as u64);
        if start < end {
            let (b, p) = (
                (start - buf_offset) as usize,
                (start - self.offset) as usize,
            );
            let n = (end - start) as usize;
            buf[b..b + n].copy_from_slice(&self.bytes[p..p + n]);
        }
    }
}

const MAX_SCAN: u64 = 512 << 20;
const MAX_BOX: u64 = 64 << 20;

/// Patches that remove location data from `path`, sorted by offset: the EXIF GPS IFD in JPEG
/// (embedded MPF images included), PNG `eXIf` (with its CRC), WebP and HEIF/AVIF; `©xyz`/`loci`
/// atoms and `com.apple.quicktime.location.*` / `©xyz` metadata values in MP4/MOV.
/// Unknown formats give an empty list. `path` is only read.
pub fn gps_patches(path: &Path) -> Result<Vec<Patch>> {
    gps_patches_from(&mut File::open(path)?)
}

/// [`gps_patches`] of any readable, seekable source (an encrypted file's plaintext, say).
pub fn gps_patches_from<R: Read + Seek>(f: &mut R) -> Result<Vec<Patch>> {
    let len = f.seek(SeekFrom::End(0))?;
    f.seek(SeekFrom::Start(0))?;
    let head = read_head(f)?;
    let mut zero = Vec::new();
    let mut patches = Vec::new();
    let whole = |f: &mut R| -> Result<Vec<u8>> {
        ensure!(len <= MAX_SCAN, "file too large to scan");
        let mut buf = Vec::with_capacity(len as usize);
        f.seek(SeekFrom::Start(0))?;
        f.read_to_end(&mut buf)?;
        Ok(buf)
    };
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let buf = whole(f)?;
        for tiff in jpeg_exif(&buf) {
            zero.extend(tiff_gps(&buf, tiff, 0));
        }
    } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_gps(&whole(f)?, &mut zero, &mut patches);
    } else if head.len() == 12 && &head[..4] == b"RIFF" && &head[8..] == b"WEBP" {
        let buf = whole(f)?;
        for tiff in webp_exif(&buf) {
            zero.extend(tiff_gps(&buf, tiff, 0));
        }
    } else if is_bmff_head(&head) {
        bmff_gps(f, &mut zero, &mut patches)?;
    }

    zero.retain(|r| r.start < r.end);
    zero.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<u64>> = Vec::new();
    for r in zero {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    patches.extend(merged.into_iter().map(|r| Patch {
        offset: r.start,
        bytes: vec![0; (r.end - r.start) as usize],
    }));
    patches.sort_by_key(|p| p.offset);
    Ok(patches)
}

pub(crate) fn read_head<R: Read>(f: &mut R) -> Result<Vec<u8>> {
    let mut head = Vec::with_capacity(12);
    f.by_ref().take(12).read_to_end(&mut head)?;
    Ok(head)
}

/// TIFF blocks of every APP1 `Exif` segment. `FF E1` cannot occur in entropy-coded data, so a
/// plain scan also finds the EXIF of embedded (MPF) images.
fn jpeg_exif(buf: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
    buf.windows(10)
        .enumerate()
        .filter(|(_, w)| w[..2] == [0xFF, 0xE1] && &w[4..] == b"Exif\0\0")
        .map(|(i, w)| {
            let end = i + 2 + usize::from(u16::from_be_bytes([w[2], w[3]]));
            i + 10..end.min(buf.len())
        })
}

fn png_gps(buf: &[u8], zero: &mut Vec<Range<u64>>, patches: &mut Vec<Patch>) {
    let mut pos = 8;
    while let Some(len) = buf.get(pos..pos + 4).map(be32) {
        let data = pos + 8..pos + 8 + len as usize;
        if data.end + 4 > buf.len() {
            break;
        }
        if &buf[pos + 4..pos + 8] == b"eXIf" {
            let gps = tiff_gps(buf, data.clone(), 0);
            if !gps.is_empty() {
                // The chunk CRC covers type + data, so it changes with them.
                let mut chunk = buf[pos + 4..data.end].to_vec();
                for r in &gps {
                    chunk[r.start as usize - (pos + 4)..r.end as usize - (pos + 4)].fill(0);
                }
                patches.push(Patch {
                    offset: data.end as u64,
                    bytes: crc32fast::hash(&chunk).to_be_bytes().to_vec(),
                });
                zero.extend(gps);
            }
        }
        pos = data.end + 4;
    }
}

fn webp_exif(buf: &[u8]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut pos = 12;
    while let (Some(kind), Some(len)) = (buf.get(pos..pos + 4), buf.get(pos + 4..pos + 8)) {
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        let data = pos + 8..(pos + 8 + len).min(buf.len());
        if kind == b"EXIF" {
            let skip = if buf[data.clone()].starts_with(b"Exif\0\0") {
                6
            } else {
                0
            };
            out.push(data.start + skip..data.end);
        }
        pos += 8 + len + (len & 1);
    }
    out
}

/// File ranges (`base` = file offset of `buf`) that empty the GPS IFD of the TIFF block `buf[tiff]`.
fn tiff_gps(buf: &[u8], tiff: Range<usize>, base: u64) -> Vec<Range<u64>> {
    let start = base + tiff.start as u64;
    let ranges = buf.get(tiff).and_then(gps_ifd).unwrap_or_default();
    ranges
        .into_iter()
        .map(|r| start + r.start as u64..start + r.end as u64)
        .collect()
}

/// IFD0 tag 0x8825 → GPS IFD: its entry count (zeroed → no entries), the entries and every
/// out-of-line value they point to.
fn gps_ifd(t: &[u8]) -> Option<Vec<Range<usize>>> {
    let le = match t.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let uint = |at: usize, n: usize| {
        let b = t.get(at..at.checked_add(n)?)?;
        let acc = |v: usize, &x: &u8| (v << 8) | usize::from(x);
        Some(if le {
            b.iter().rev().fold(0, acc)
        } else {
            b.iter().fold(0, acc)
        })
    };
    let count = |ifd: usize| uint(ifd, 2).filter(|n| ifd.saturating_add(2 + n * 12) <= t.len());
    let ifd0 = uint(4, 4)?;
    let entry = |ifd: usize, i: usize| ifd + 2 + i * 12;
    let gps = (0..count(ifd0)?)
        .map(|i| entry(ifd0, i))
        .find(|&e| uint(e, 2) == Some(0x8825))?;
    let gps = uint(gps + 8, 4)?;
    let n = count(gps)?;
    // `count` checked that every entry is inside `t`, so the reads below cannot fail.
    let mut out: Vec<Range<usize>> = (0..n)
        .map(|i| entry(gps, i))
        .filter_map(|e| {
            let unit = match uint(e + 2, 2)? {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                5 | 10 | 12 => 8,
                _ => 0,
            };
            let (size, at) = (unit * uint(e + 4, 4)?, uint(e + 8, 4)?);
            (size > 4 && at.checked_add(size).is_some_and(|end| end <= t.len()))
                .then(|| at..at + size)
        })
        .collect();
    out.push(gps..entry(gps, n));
    Some(out)
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

// ---------------------------------------------------------------------------
// ISOBMFF (HEIF/AVIF, MP4/MOV)
// ---------------------------------------------------------------------------

pub(crate) fn is_bmff(path: &Path) -> Result<bool> {
    Ok(is_bmff_head(&read_head(&mut File::open(path)?)?))
}

pub(crate) fn is_bmff_head(head: &[u8]) -> bool {
    head.get(4..8)
        .is_some_and(|t| matches!(t, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip"))
}

/// Top-level boxes, read by seeking: (type, payload offset, payload length).
pub(crate) fn top_boxes<R: Read + Seek>(f: &mut R) -> Result<Vec<([u8; 4], u64, u64)>> {
    let len = f.seek(SeekFrom::End(0))?;
    let (mut pos, mut out) = (0, Vec::new());
    while pos + 8 <= len {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(pos))?;
        f.read_exact(&mut h[..8])?;
        let (hdr, size) = match be32(&h) {
            1 => {
                f.read_exact(&mut h[8..])?;
                (
                    16,
                    u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]),
                )
            }
            0 => (8, len - pos),
            s => (8, u64::from(s)),
        };
        if size < hdr || size > len - pos {
            break;
        }
        out.push(([h[4], h[5], h[6], h[7]], pos + hdr, size - hdr));
        pos += size;
    }
    Ok(out)
}

pub(crate) fn read_at<R: Read + Seek>(f: &mut R, offset: u64, len: u64) -> Result<Vec<u8>> {
    ensure!(len <= MAX_BOX, "metadata box too large");
    let mut buf = vec![0; len as usize];
    f.seek(SeekFrom::Start(offset))?;
    f.read_exact(&mut buf)?;
    Ok(buf)
}

pub(crate) struct Bx {
    pub(crate) kind: [u8; 4],
    /// Offset of the box header.
    pub(crate) at: usize,
    pub(crate) body: Range<usize>,
}

/// Child boxes of `b[range]`; all offsets index `b`.
pub(crate) fn boxes(b: &[u8], range: Range<usize>) -> impl Iterator<Item = Bx> + '_ {
    let end = range.end.min(b.len());
    let mut pos = range.start;
    std::iter::from_fn(move || {
        let mut c = Cur {
            b: &b[..end],
            p: pos,
        };
        let size = c.uint(4)?;
        let k = c.bytes(4)?;
        let kind = [k[0], k[1], k[2], k[3]];
        let size = match size {
            1 => usize::try_from(c.uint(8)?).ok()?,
            0 => end - pos,
            s => s as usize,
        };
        if size < c.p - pos || size > end - pos {
            return None;
        }
        let item = Bx {
            kind,
            at: pos,
            body: c.p..pos + size,
        };
        pos += size;
        Some(item)
    })
}

pub(crate) fn find_box(b: &[u8], range: Range<usize>, kind: &[u8; 4]) -> Option<Range<usize>> {
    boxes(b, range).find(|x| &x.kind == kind).map(|x| x.body)
}

/// Big-endian reader over `b[p..]`.
pub(crate) struct Cur<'a> {
    pub(crate) b: &'a [u8],
    pub(crate) p: usize,
}

impl<'a> Cur<'a> {
    pub(crate) fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.p..self.p.checked_add(n)?)?;
        self.p += n;
        Some(s)
    }

    /// `n` (0..=8) bytes as an unsigned integer; `n == 0` reads nothing and gives 0.
    pub(crate) fn uint(&mut self, n: usize) -> Option<u64> {
        Some(
            self.bytes(n)?
                .iter()
                .fold(0, |v, &x| (v << 8) | u64::from(x)),
        )
    }
}

pub(crate) struct HeifLayout {
    /// Primary item size (`ispe`) before rotation.
    pub width: u32,
    pub height: u32,
    /// `irot`/`imir` as an EXIF orientation value.
    pub orientation: u8,
    /// File extent (offset, length) of the `Exif` item.
    exif: Option<(u64, u64)>,
}

pub(crate) fn heif_layout(path: &Path) -> Result<HeifLayout> {
    let mut f = File::open(path)?;
    let (_, off, len) = top_boxes(&mut f)?
        .into_iter()
        .find(|b| &b.0 == b"meta")
        .context("no HEIF meta box")?;
    parse_meta(&read_at(&mut f, off, len)?).context("unreadable HEIF meta box")
}

/// [`heif_layout`] of a `meta` box payload already read.
pub(crate) fn heif_layout_of(m: &[u8]) -> Option<HeifLayout> {
    parse_meta(m)
}

/// A top-level HEIF `meta` box payload (FullBox: starts with version + flags).
fn parse_meta(m: &[u8]) -> Option<HeifLayout> {
    let body = 4..m.len();
    let mut c = Cur {
        b: m,
        p: find_box(m, body.clone(), b"pitm")?.start,
    };
    let primary = if c.uint(4)? >> 24 == 0 {
        c.uint(2)?
    } else {
        c.uint(4)?
    };

    let iprp = find_box(m, body.clone(), b"iprp")?;
    let props: Vec<Bx> = boxes(m, find_box(m, iprp.clone(), b"ipco")?).collect();
    let (mut width, mut height, mut rot, mut mirror) = (0, 0, 0, None);
    for ipma in boxes(m, iprp).filter(|x| &x.kind == b"ipma") {
        let mut c = Cur {
            b: &m[..ipma.body.end],
            p: ipma.body.start,
        };
        let vf = c.uint(4)?;
        let (version, flags) = (vf >> 24, vf & 0xFF_FFFF);
        for _ in 0..c.uint(4)? {
            let item = c.uint(if version < 1 { 2 } else { 4 })?;
            for _ in 0..c.uint(1)? {
                let idx = (if flags & 1 == 1 {
                    c.uint(2)? & 0x7FFF
                } else {
                    c.uint(1)? & 0x7F
                }) as usize;
                let Some(prop) = props.get(idx.wrapping_sub(1)).filter(|_| item == primary) else {
                    continue;
                };
                let mut p = Cur {
                    b: &m[..prop.body.end],
                    p: prop.body.start,
                };
                match &prop.kind {
                    b"ispe" => {
                        p.uint(4)?;
                        (width, height) = (p.uint(4)? as u32, p.uint(4)? as u32);
                    }
                    b"irot" => rot = p.uint(1)? & 3,
                    b"imir" => mirror = Some(p.uint(1)? & 1),
                    _ => {}
                }
            }
        }
    }
    // `irot` turns counter-clockwise, then `imir` mirrors (axis 0: left↔right, 1: top↔bottom).
    // ponytail: assumes that property order (the usual one).
    let orientation = match (rot, mirror) {
        (0, None) => 1,
        (1, None) => 8,
        (2, None) => 3,
        (_, None) => 6,
        (0, Some(0)) => 2,
        (1, Some(0)) => 7,
        (2, Some(0)) => 4,
        (_, Some(0)) => 5,
        (0, Some(_)) => 4,
        (1, Some(_)) => 5,
        (2, Some(_)) => 2,
        (_, Some(_)) => 7,
    };
    Some(HeifLayout {
        width,
        height,
        orientation,
        exif: exif_extent(m, body),
    })
}

/// The `Exif` item's data when stored as one extent in the file (`iinf` + `iloc`).
pub(crate) fn exif_extent(m: &[u8], body: Range<usize>) -> Option<(u64, u64)> {
    let iinf = find_box(m, body.clone(), b"iinf")?;
    let skip = if *m.get(iinf.start)? == 0 { 6 } else { 8 };
    let id = boxes(m, iinf.start + skip..iinf.end)
        .filter(|x| &x.kind == b"infe")
        .find_map(|infe| {
            let mut c = Cur {
                b: &m[..infe.body.end],
                p: infe.body.start,
            };
            let id = match c.uint(4)? >> 24 {
                2 => c.uint(2)?,
                3 => c.uint(4)?,
                _ => return None,
            };
            c.uint(2)?; // protection index
            (c.bytes(4)? == b"Exif").then_some(id)
        })?;

    let iloc = find_box(m, body, b"iloc")?;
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
    let wide = if version < 2 { 2 } else { 4 };
    for _ in 0..c.uint(wide)? {
        let item = c.uint(wide)?;
        let method = if version == 1 || version == 2 {
            c.uint(2)? & 15
        } else {
            0
        };
        c.uint(2)?; // data reference index
        let base = c.uint(base_size)?;
        let extents = c.uint(2)?;
        let mut first = None;
        for _ in 0..extents {
            c.uint(idx_size)?;
            let extent = (c.uint(off_size)?, c.uint(len_size)?);
            first.get_or_insert(extent);
        }
        if item == id {
            let (off, len) = first?;
            return (method == 0 && extents == 1).then_some((base.checked_add(off)?, len));
        }
    }
    None
}

fn bmff_gps<R: Read + Seek>(
    f: &mut R,
    zero: &mut Vec<Range<u64>>,
    patches: &mut Vec<Patch>,
) -> Result<()> {
    for (kind, off, len) in top_boxes(f)? {
        match &kind {
            b"meta" => {
                let Some((at, n)) = parse_meta(&read_at(f, off, len)?).and_then(|l| l.exif) else {
                    continue;
                };
                // Item data: u32 offset to the TIFF header, then (usually "Exif\0\0" and) the TIFF block.
                let item = read_at(f, at, n)?;
                let tiff = item.get(..4).map_or(0, be32) as usize + 4;
                zero.extend(tiff_gps(&item, tiff..item.len(), at));
            }
            b"moov" => {
                let m = read_at(f, off, len)?;
                let (mut z, mut renamed) = (Vec::new(), Vec::new());
                mp4_location(&m, 0..m.len(), 0, &mut z, &mut renamed);
                zero.extend(
                    z.into_iter()
                        .map(|r| off + r.start as u64..off + r.end as u64),
                );
                patches.extend(renamed.into_iter().map(|at| Patch {
                    offset: off + at as u64 + 4,
                    bytes: b"free".to_vec(),
                }));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Location data under `range` of a `moov` buffer. `©xyz` (QuickTime) and `loci` (3GPP/MP4)
/// boxes are blanked and renamed to `free` (their header offsets go to `renamed`); `meta`/`ilst`
/// location values are blanked.
fn mp4_location(
    m: &[u8],
    range: Range<usize>,
    depth: u8,
    zero: &mut Vec<Range<usize>>,
    renamed: &mut Vec<usize>,
) {
    if depth > 8 {
        return;
    }
    for b in boxes(m, range) {
        match &b.kind {
            b"\xa9xyz" | b"loci" => {
                zero.push(b.body);
                renamed.push(b.at);
            }
            b"udta" | b"trak" => mp4_location(m, b.body, depth + 1, zero, renamed),
            b"meta" => meta_location(m, b.body, zero),
            _ => {}
        }
    }
}

fn meta_location(m: &[u8], body: Range<usize>, zero: &mut Vec<Range<usize>>) {
    // The ISO `meta` box is a FullBox; QuickTime's is not.
    let body = if m.get(body.start..body.start + 4) == Some(&[0; 4]) {
        body.start + 4..body.end
    } else {
        body
    };
    // `keys` entries are laid out like boxes: size, namespace, name.
    let keys: Vec<Range<usize>> = find_box(m, body.clone(), b"keys")
        .map(|k| boxes(m, k.start + 8..k.end).map(|e| e.body).collect())
        .unwrap_or_default();
    let Some(ilst) = find_box(m, body, b"ilst") else {
        return;
    };
    for item in boxes(m, ilst) {
        let key = keys.get((u32::from_be_bytes(item.kind) as usize).wrapping_sub(1));
        let name = key.map_or(&item.kind[..], |k| &m[k.clone()]);
        if name == b"\xa9xyz" || name.starts_with(b"com.apple.quicktime.location") {
            // `data` payload: type (4) + locale (4) + value. Blanking the key name too keeps
            // readers from parsing the zeroed value as a 0°,0° location.
            zero.extend(key.cloned());
            zero.extend(
                boxes(m, item.body)
                    .filter(|d| &d.kind == b"data")
                    .map(|d| d.body.start + 8..d.body.end),
            );
        }
    }
}
