//! Library folders: markers, online checks, free space, safe paths and same-drive file moves.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};

use crate::error::AppError;

/// Hidden folder inside each library root for CloudForm's own files.
pub const INTERNAL: &str = ".cloudform";

/// What a library holds. Only photo libraries are scanned into the gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photos,
    /// Music for TrueForm phones (music.rs).
    Music,
    /// Any files, browsed in Files; never in Photos, never a backup destination.
    Files,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Photos => "photos",
            Kind::Music => "music",
            Kind::Files => "files",
        }
    }
    fn parse(s: &str) -> Kind {
        match s {
            "music" => Kind::Music,
            "files" => Kind::Files,
            _ => Kind::Photos,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Library {
    pub id: i64,
    pub name: String,
    pub path: PathBuf,
    pub writable: bool,
    pub marker_id: String,
    pub kind: Kind,
}

impl Library {
    /// Scanned into the gallery: the timeline, folders' photos, search, albums and backups.
    pub fn photos(&self) -> bool {
        self.kind == Kind::Photos
    }
    pub fn music(&self) -> bool {
        self.kind == Kind::Music
    }
    pub fn internal(&self) -> PathBuf {
        self.path.join(INTERNAL)
    }
    pub fn tmp_dir(&self) -> PathBuf {
        self.internal().join("tmp")
    }
    pub fn trash_dir(&self) -> PathBuf {
        self.internal().join("trash")
    }
    fn marker(&self) -> PathBuf {
        self.internal().join("library.json")
    }

    /// Writable libraries must hold their marker (right drive, mounted); read-only ones must exist.
    pub fn online(&self) -> bool {
        if !self.path.is_dir() {
            return false;
        }
        if !self.writable {
            return true;
        }
        std::fs::read_to_string(self.marker())
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| {
                v.get("marker")
                    .and_then(|m| m.as_str())
                    .map(|m| m == self.marker_id)
            })
            .unwrap_or(false)
    }

    /// Creates `.cloudform` and the marker. Only called when the folder is added or made writable.
    pub fn write_marker(&self, server_id: &str) -> Result<()> {
        let dir = self.internal();
        std::fs::create_dir_all(dir.join("tmp"))?;
        std::fs::create_dir_all(dir.join("trash"))?;
        hide(&dir);
        let body = serde_json::json!({
            "marker": self.marker_id,
            "server": server_id,
            "note": "CloudForm keeps backups in progress and its trash here. Safe to leave alone."
        });
        crate::fsutil::write_atomic(
            &self.marker(),
            serde_json::to_string_pretty(&body)?.as_bytes(),
        )
    }

    /// Ensures this library can take writes now: writable, online, enough room for `need` more bytes.
    pub fn check_writable(&self, need: u64, floor_gb: u32) -> Result<(), AppError> {
        if !self.writable {
            return Err(AppError::read_only());
        }
        if !self.online() {
            return Err(AppError::new(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                cf_proto::codes::LIBRARY_OFFLINE,
                format!(
                    "The drive for \"{}\" isn't connected. Backups are paused until it's back.",
                    self.name
                ),
            ));
        }
        if let Some(free) = free_space(&self.path) {
            let floor = floor_gb as u64 * 1_000_000_000;
            if free < floor.saturating_add(need) {
                return Err(AppError::new(
                    axum::http::StatusCode::INSUFFICIENT_STORAGE,
                    cf_proto::codes::DISK_FULL,
                    format!(
                        "The drive for \"{}\" is nearly full ({} free). Backups are paused until some space is freed.",
                        self.name,
                        human_bytes(free)
                    ),
                ));
            }
        }
        Ok(())
    }
}

pub fn human_bytes(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", b as f64 / 1e6)
    }
}

pub fn load(c: &Connection, id: i64) -> Result<Option<Library>> {
    Ok(c.prepare_cached(
        "SELECT id, name, path, writable, marker_id, kind FROM libraries WHERE id = ?1",
    )?
    .query_row([id], row)
    .optional()?)
}

/// Every library, whatever it holds.
pub fn all(c: &Connection) -> Result<Vec<Library>> {
    let mut st =
        c.prepare("SELECT id, name, path, writable, marker_id, kind FROM libraries ORDER BY id")?;
    let rows = st.query_map([], row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// The photo libraries: what the scanner, backups and the photo views use.
pub fn photos(c: &Connection) -> Result<Vec<Library>> {
    Ok(all(c)?.into_iter().filter(Library::photos).collect())
}

/// The music libraries (Settings → Music sync).
pub fn music(c: &Connection) -> Result<Vec<Library>> {
    Ok(all(c)?.into_iter().filter(Library::music).collect())
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Library> {
    Ok(Library {
        id: r.get(0)?,
        name: r.get(1)?,
        path: PathBuf::from(r.get::<_, String>(2)?),
        writable: r.get(3)?,
        marker_id: r.get(4)?,
        kind: Kind::parse(&r.get::<_, String>(5)?),
    })
}

/// Validates a client-supplied relative path and joins it to `root`. Rejects `..`, absolute paths,
/// drive letters, alternate data streams and CloudForm's internal folder, by any name Windows
/// opens it under: one ending in dots or spaces (`.cloudform.` is `.cloudform`) or a short name.
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, AppError> {
    let mut out = root.to_path_buf();
    for (i, seg) in rel.split(['/', '\\']).filter(|s| !s.is_empty()).enumerate() {
        // Windows drops trailing dots and spaces (`x.` opens `x`), and can't make such names.
        if seg == "." || seg == ".." || seg.contains([':', '\0']) || seg.ends_with(['.', ' ']) {
            return Err(AppError::bad("That path isn't allowed."));
        }
        if i == 0 && (seg.eq_ignore_ascii_case(INTERNAL) || short_name_of_internal(root, seg)) {
            return Err(AppError::bad("That folder is CloudForm's own."));
        }
        out.push(seg);
    }
    Ok(out)
}

/// A short (8.3) name a drive gave the internal folder, like `CLOUDF~1`: it opens the same folder.
fn short_name_of_internal(root: &Path, seg: &str) -> bool {
    seg.contains('~')
        && std::fs::canonicalize(root.join(seg))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.eq_ignore_ascii_case(INTERNAL)))
            .unwrap_or(false)
}

/// Normalizes a relative path to `/`-separated without leading/trailing slashes.
pub fn norm_rel(rel: &str) -> String {
    rel.split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// `path` relative to `root`, `/`-separated.
pub fn rel_of(root: &Path, path: &Path) -> Option<String> {
    let r = path.strip_prefix(root).ok()?;
    Some(
        r.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Makes a name safe as a Windows file name.
pub fn sanitize_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    let s = s.trim_start().to_string();
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if s.is_empty() {
        "file".into()
    } else if reserved {
        format!("_{s}")
    } else {
        s.chars().take(200).collect()
    }
}

/// Splits `IMG_1.jpg` into (`IMG_1`, `.jpg`).
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// First free name in `dir`: `name`, then `stem (tag).ext`, then `stem (tag) (2).ext`, ...
/// Without a tag: `stem (2).ext`, `stem (3).ext`, ...
pub fn free_name(dir: &Path, name: &str, tag: Option<&str>) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = split_ext(name);
    let base = match tag {
        Some(t) => format!("{stem} ({t})"),
        None => stem.to_string(),
    };
    if tag.is_some() {
        let p = dir.join(format!("{base}{ext}"));
        if !p.exists() {
            return p;
        }
    }
    for n in 2.. {
        let p = dir.join(format!("{base} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    unreachable!()
}

/// The files in `dir` that a file called `name` may already be: `name` itself, then those named
/// the way [free_name] names one beside it (`stem (tag).ext`, `stem (tag) (2).ext`, ... or without
/// a tag `stem (2).ext`, ...), in that order. Names compare as the disk does: on Windows, without case.
pub fn names_taken_by(dir: &Path, name: &str, tag: Option<&str>) -> Vec<String> {
    let fold = |s: &str| {
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    };
    let (stem, ext) = split_ext(name);
    let base = fold(&match tag {
        Some(t) => format!("{stem} ({t})"),
        None => stem.to_string(),
    });
    let (whole, ext) = (fold(name), fold(ext));
    let tagged = format!("{base}{ext}");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut found: Vec<(u64, String)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| {
            let f = fold(&n);
            let rank = if f == whole {
                0
            } else if tag.is_some() && f == tagged {
                1
            } else {
                let num = f
                    .strip_prefix(&base)?
                    .strip_prefix(" (")?
                    .strip_suffix(&ext)?
                    .strip_suffix(')')?;
                if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                num.parse::<u64>().ok()?
            };
            Some((rank, n))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, n)| n).collect()
}

/// Is it one file under both names? Windows finds a file by its name in any case, so `trip` is
/// already "there" when it's to be called `Trip`.
fn only_case(from: &Path, to: &Path) -> bool {
    let fold = |p: &Path| p.to_string_lossy().to_lowercase();
    cfg!(windows) && from != to && fold(from) == fold(to)
}

/// Moves a file or folder within one drive without ever replacing an existing target. A refusal the
/// person can do something about is an [`AppError`] that says so.
pub fn move_no_replace(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let taken = || AppError::conflict("Something with that name is already there.");
    if to.exists() && !only_case(from, to) {
        return Err(taken().into());
    }
    let Err(e) = crate::fsutil::rename_no_replace(from, to) else {
        return Ok(());
    };
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let refusal = if e.kind() == std::io::ErrorKind::AlreadyExists {
        taken()
    } else if crate::fsutil::in_use(&e) {
        AppError::open_elsewhere(&format!("“{name}”"))
    } else if cfg!(windows) && e.raw_os_error() == Some(5) && from.is_dir() {
        // What Windows calls "access denied" is, for a folder, nearly always an open file in it.
        AppError::conflict(format!(
            "“{name}” can't be moved now. Something in it is probably open in another program: close it there, then try again."
        ))
    } else if e.kind() == std::io::ErrorKind::NotFound && !from.exists() {
        AppError::not_found(format!("“{name}” isn't there anymore."))
    } else {
        return Err(e).with_context(|| format!("move {} -> {}", from.display(), to.display()));
    };
    tracing::info!("can't move {}: {e}", from.display());
    Err(refusal.into())
}

pub fn free_space(path: &Path) -> Option<u64> {
    crate::fsutil::disk_space(path).map(|(free, _)| free)
}

#[cfg(windows)]
fn hide(p: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, GetFileAttributesW, SetFileAttributesW,
    };
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let a = GetFileAttributesW(w.as_ptr());
        if a != u32::MAX {
            SetFileAttributesW(w.as_ptr(), a | FILE_ATTRIBUTE_HIDDEN);
        }
    }
}

#[cfg(not(windows))]
fn hide(_p: &Path) {}

#[cfg(test)]
mod props {
    use super::*;
    use proptest::prelude::*;

    /// Path-ish strings: names, dots, both separators, drive and stream colons, spaces.
    fn pathish() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop_oneof![
                Just("..".to_string()),
                Just(".".to_string()),
                Just("/".to_string()),
                Just("\\".to_string()),
                Just("C:".to_string()),
                Just(".cloudform".to_string()),
                Just(" ".to_string()),
                "[a-zA-Z0-9 ._-]{1,8}",
            ],
            0..12,
        )
        .prop_map(|v| v.concat())
    }

    proptest! {
        /// Whatever a client sends, a joined path stays inside the library and out of `.cloudform`.
        #[test]
        fn safe_join_stays_inside(rel in pathish()) {
            let root = Path::new("D:/Media");
            if let Ok(p) = safe_join(root, &rel) {
                let inner = p.strip_prefix(root).unwrap();
                for (i, c) in inner.components().enumerate() {
                    let std::path::Component::Normal(n) = c else {
                        return Err(TestCaseError::fail(format!("{rel:?} gave {c:?}")));
                    };
                    prop_assert!(i > 0 || !n.eq_ignore_ascii_case(INTERNAL), "{:?}", rel);
                }
            }
        }

        /// Sanitized names are always valid Windows file names.
        #[test]
        fn sanitized_names_are_valid(name in r"\PC{0,60}|(CON|nul|Com1|LPT9)(\.[a-z]{0,3})?") {
            let s = sanitize_name(&name);
            prop_assert!(!s.is_empty() && s.chars().count() <= 200);
            prop_assert!(!s.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)), "{:?}", s);
            prop_assert!(!s.ends_with('.') && !s.ends_with(' ') && !s.starts_with(' '), "{:?}", s);
            prop_assert!(s != "." && s != "..");
            let stem = s.split('.').next().unwrap().to_ascii_uppercase();
            prop_assert!(!["CON", "PRN", "AUX", "NUL", "COM1", "LPT9"].contains(&stem.as_str()), "{:?}", s);
        }

        /// A clash never overwrites: the name returned is free, in the same folder, same extension.
        #[test]
        fn free_name_never_reuses(
            stem in "[a-zA-Z0-9_]{1,10}",
            ext in prop_oneof![Just(""), Just(".jpg"), Just(".tar.gz")],
            taken in prop::collection::vec(prop_oneof![Just(0u8), Just(1), Just(2), Just(3)], 0..6),
            tag in prop::option::of("[A-Za-z ]{1,8}"),
        ) {
            let d = tempfile::tempdir().unwrap();
            let name = format!("{stem}{ext}");
            let (st, ex) = split_ext(&name);
            for t in &taken {
                let f = match (t, &tag) {
                    (0, _) => name.clone(),
                    (1, Some(tg)) => format!("{st} ({tg}){ex}"),
                    (2, _) => format!("{st} (2){ex}"),
                    _ => format!("{st} (3){ex}"),
                };
                std::fs::write(d.path().join(f), b"x").unwrap();
            }
            let p = free_name(d.path(), &name, tag.as_deref());
            prop_assert!(!p.exists());
            prop_assert_eq!(p.parent().unwrap(), d.path());
            prop_assert!(p.file_name().unwrap().to_string_lossy().ends_with(ex));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_rejects_escapes() {
        let root = Path::new("D:/Media");
        assert!(safe_join(root, "2026/a.jpg").is_ok());
        assert!(safe_join(root, "../x").is_err());
        assert!(safe_join(root, "a/../../x").is_err());
        assert!(safe_join(root, "C:/Windows").is_err());
        assert!(safe_join(root, "a.jpg:stream").is_err());
        assert!(safe_join(root, ".cloudform/tmp").is_err());
        assert!(safe_join(root, "x/.cloudform").is_ok());
    }

    #[test]
    fn a_move_replaces_nothing_but_may_change_only_the_case() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        std::fs::create_dir(p("trip")).unwrap();
        std::fs::write(p("trip/a.jpg"), b"a").unwrap();
        std::fs::write(p("trip/b.jpg"), b"b").unwrap();
        let refusal = |from: &str, to: &str| {
            let e = move_no_replace(&p(from), &p(to)).unwrap_err();
            e.downcast::<AppError>().unwrap().message
        };
        assert_eq!(
            refusal("trip/a.jpg", "trip/b.jpg"),
            "Something with that name is already there."
        );
        assert_eq!(std::fs::read(p("trip/b.jpg")).unwrap(), b"b");
        assert_eq!(
            refusal("trip/gone.jpg", "c.jpg"),
            "“gone.jpg” isn't there anymore."
        );
        move_no_replace(&p("trip"), &p("Trip")).unwrap();
        move_no_replace(&p("Trip/a.jpg"), &p("Trip/A.JPG")).unwrap();
        let names = |dir: std::path::PathBuf| -> Vec<String> {
            let entries = std::fs::read_dir(dir).unwrap().flatten();
            let mut v: Vec<_> = entries
                .map(|e| e.file_name().into_string().unwrap())
                .collect();
            v.sort();
            v
        };
        assert_eq!(names(d.path().to_path_buf()), ["Trip"]);
        assert_eq!(names(p("Trip")), ["A.JPG", "b.jpg"]);
    }

    #[test]
    fn safe_join_refuses_names_windows_shortens() {
        let root = Path::new("D:/Media");
        for rel in [
            ".cloudform.",
            ".cloudform./trash/0e2e",
            ".CLOUDFORM ./tmp",
            ".cloudform../library.json",
            "2025./a.jpg",
            "2025 /a.jpg",
            "2025/a.jpg.",
            "2025/a.jpg ",
        ] {
            assert!(safe_join(root, rel).is_err(), "{rel}");
        }
        assert!(safe_join(root, "a.b/c.d.jpg").is_ok());
        assert!(safe_join(root, " lead/~$notes.docx").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn safe_join_refuses_the_internal_folders_short_name() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let d = tempfile::tempdir().unwrap();
        let internal = d.path().join(INTERNAL);
        std::fs::create_dir_all(internal.join("trash")).unwrap();
        let wide: Vec<u16> = internal.as_os_str().encode_wide().chain([0]).collect();
        let mut buf = vec![0u16; 1024];
        // SAFETY: `wide` is NUL-terminated and `buf` holds `buf.len()` u16s.
        let n = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(
                wide.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        } as usize;
        assert!(n > 0 && n < buf.len());
        let short = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
        let name = short.file_name().unwrap().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(INTERNAL) {
            eprintln!("this drive makes no short names; nothing to check");
            return;
        }
        assert!(
            safe_join(d.path(), &format!("{name}/trash")).is_err(),
            "{name}"
        );
        assert!(
            safe_join(d.path(), "OTHER~1/x").is_ok(),
            "a short-looking name of nothing"
        );
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("a<b>:c.jpg"), "a_b__c.jpg");
        assert_eq!(sanitize_name("trailing. "), "trailing");
        assert_eq!(sanitize_name("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_name(""), "file");
    }

    #[test]
    fn free_name_adds_tag_then_counter() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(
            free_name(d.path(), "IMG.jpg", Some("Pixel"))
                .file_name()
                .unwrap(),
            "IMG.jpg"
        );
        std::fs::write(d.path().join("IMG.jpg"), b"1").unwrap();
        assert_eq!(
            free_name(d.path(), "IMG.jpg", Some("Pixel"))
                .file_name()
                .unwrap(),
            "IMG (Pixel).jpg"
        );
        std::fs::write(d.path().join("IMG (Pixel).jpg"), b"2").unwrap();
        assert_eq!(
            free_name(d.path(), "IMG.jpg", Some("Pixel"))
                .file_name()
                .unwrap(),
            "IMG (Pixel) (2).jpg"
        );
        assert_eq!(
            free_name(d.path(), "IMG.jpg", None).file_name().unwrap(),
            "IMG (2).jpg"
        );
    }

    #[test]
    fn names_taken_are_the_name_and_its_copies() {
        let d = tempfile::tempdir().unwrap();
        for n in [
            "IMG (10).jpg",
            "IMG.jpg",
            "IMG (2).jpg",
            "IMG (Pixel).jpg",
            "IMG (Pixel) (2).jpg",
            "IMG (x).jpg",
            "IMG (2).png",
            "IMGa.jpg",
            "IMG ().jpg",
        ] {
            std::fs::write(d.path().join(n), b"x").unwrap();
        }
        std::fs::create_dir(d.path().join("IMG (3).jpg")).unwrap();
        assert_eq!(
            names_taken_by(d.path(), "IMG.jpg", None),
            ["IMG.jpg", "IMG (2).jpg", "IMG (10).jpg"]
        );
        assert_eq!(
            names_taken_by(d.path(), "IMG.jpg", Some("Pixel")),
            ["IMG.jpg", "IMG (Pixel).jpg", "IMG (Pixel) (2).jpg"]
        );
        assert_eq!(
            names_taken_by(d.path(), "notes", None),
            Vec::<String>::new()
        );
        assert_eq!(
            names_taken_by(&d.path().join("gone"), "IMG.jpg", None),
            Vec::<String>::new()
        );
    }

    #[test]
    fn move_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        let b = d.path().join("b.txt");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        assert!(move_no_replace(&a, &b).is_err());
        assert_eq!(std::fs::read(&b).unwrap(), b"b");
        let c = d.path().join("sub/c.txt");
        move_no_replace(&a, &c).unwrap();
        assert!(!a.exists() && c.exists());
    }
}
