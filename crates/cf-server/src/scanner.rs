//! Folder scanner: full scans (startup, nightly), live watching (ReadDirectoryChangesW via notify),
//! and the processing queue that fills metadata and thumbnails, newest first.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use cf_proto::MediaKind;
use notify::{RecursiveMode, Watcher};
use rusqlite::{Connection, OptionalExtension, params};

use crate::app::App;
use crate::db::now_ms;
use crate::fsutil::mtime_ms;
use crate::ingest::local_offset;
use crate::library::{self, INTERNAL, Library, rel_of};

pub struct Scanner {
    in_flight: Mutex<HashSet<String>>,
    wake: tokio::sync::Notify,
    watchers: Mutex<HashMap<i64, notify::RecommendedWatcher>>,
    scanning: Mutex<HashSet<i64>>,
    pub processed: AtomicU64,
    pub failed: AtomicU64,
    pub last_full_scan: Mutex<HashMap<i64, i64>>,
    /// Per library: do file ids survive renames on its drive?
    stable: Mutex<HashMap<i64, bool>>,
}

impl Scanner {
    pub fn new() -> Self {
        Self {
            in_flight: Mutex::new(HashSet::new()),
            wake: tokio::sync::Notify::new(),
            watchers: Mutex::new(HashMap::new()),
            scanning: Mutex::new(HashSet::new()),
            processed: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            last_full_scan: Mutex::new(HashMap::new()),
            stable: Mutex::new(HashMap::new()),
        }
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// `Some(true)` when a library's photos are tracked by path (see `ids_stable`).
    pub fn tracked_by_path(&self, lib_id: i64) -> Option<bool> {
        self.stable
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&lib_id)
            .map(|s| !s)
    }

    pub fn is_scanning(&self) -> bool {
        !self
            .scanning
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_empty()
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

fn kind_code(k: MediaKind) -> i64 {
    match k {
        MediaKind::Image => 1,
        MediaKind::Video => 2,
    }
}

pub fn month_key(utc_ms: i64, tz: i32) -> String {
    chrono::DateTime::from_timestamp_millis(utc_ms + tz as i64 * 60_000)
        .map(|d| d.format("%Y-%m").to_string())
        .unwrap_or_else(|| "1970-01".into())
}

/// Stable id from the NTFS volume serial + file id: survives renames, moves on the drive and cache rebuilds.
pub fn file_uid(path: &Path) -> Option<String> {
    let id = file_id::get_file_id(path).ok()?;
    let key = format!("{id:?}");
    Some(blake3::hash(key.as_bytes()).to_hex()[..32].to_string())
}

/// Id for drives whose file ids change on rename (e.g. pooled drives): derived from the path the
/// file was first seen at. Renames carry it over (see `carry_over` and `move_rows`).
pub fn path_uid(lib_id: i64, rel: &str) -> String {
    blake3::hash(format!("path:{lib_id}/{rel}").as_bytes()).to_hex()[..32].to_string()
}

/// Do file ids on this library's drive survive renames? Normal NTFS and ReFS drives: yes, and a
/// photo's id is its file id. Drive pools (e.g. StableBit DrivePool, which presents itself as
/// NTFS) and other file systems: no, and a photo is tracked by path, with renames carried over.
///
/// Decided once per library and remembered: switching from paths to file ids would give every
/// photo a new id (dropping it from albums and hearts), so that never happens. The other way is
/// safe and happens if a drive stops keeping file ids.
pub fn ids_stable(app: &App, lib: &Library) -> bool {
    if let Some(v) = app
        .scanner
        .stable
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&lib.id)
    {
        return *v;
    }
    let id = lib.id;
    let stored: Option<String> = app
        .state
        .read_blocking(move |c| {
            Ok(
                c.query_row("SELECT id_mode FROM libraries WHERE id = ?1", [id], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .optional()?
                .flatten(),
            )
        })
        .unwrap_or(None);
    // Some(false): this drive doesn't keep file ids; None: couldn't tell right now.
    let detect = || -> Option<bool> {
        if !volume_looks_stable(&lib.path) {
            return Some(false);
        }
        if !lib.writable {
            return Some(true);
        }
        probe_ids(lib)
    };
    let v = match stored.as_deref() {
        Some("path") => false,
        Some("file") => detect() != Some(false),
        _ => detect().unwrap_or(false),
    };
    if stored.as_deref() != Some(if v { "file" } else { "path" }) {
        if !v {
            tracing::info!(
                "{}: file ids don't survive renames on this drive (a drive pool?); tracking files by path",
                lib.name
            );
            // Keep the ids photos have now, whatever they were derived from.
            if let Err(e) = snapshot_ids(app, lib.id) {
                tracing::warn!("{}: saving photo ids: {e:#}", lib.name);
            }
        }
        let mode = if v { "file" } else { "path" };
        let _ = app.state.write_blocking(move |c| {
            c.execute(
                "UPDATE libraries SET id_mode = ?2 WHERE id = ?1",
                params![id, mode],
            )?;
            Ok(())
        });
    }
    app.scanner
        .stable
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(lib.id, v);
    v
}

/// Renames a scratch file in the library and compares its file id before and after.
fn probe_ids(lib: &Library) -> Option<bool> {
    let dir = lib.tmp_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let tag = crate::app::random_hex(6);
    let (a, b) = (
        dir.join(format!("idprobe-{tag}-a")),
        dir.join(format!("idprobe-{tag}-b")),
    );
    let same = (|| -> Option<bool> {
        std::fs::write(&a, b"probe").ok()?;
        let one = file_id::get_file_id(&a).ok()?;
        std::fs::rename(&a, &b).ok()?;
        let two = file_id::get_file_id(&b).ok()?;
        Some(one == two)
    })();
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
    same
}

/// Writes every photo's current id into `path_ids`, for a library that starts tracking by path.
fn snapshot_ids(app: &App, lib_id: i64) -> Result<()> {
    let rows: Vec<(String, String)> = app.cache.read_blocking(|c| {
        let mut st = c.prepare("SELECT uid, path FROM items WHERE library_id = ?1")?;
        let rows = st.query_map([lib_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })?;
    app.state.write_blocking(|c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM path_ids WHERE library_id = ?1", [lib_id])?;
        for (uid, path) in &rows {
            if *uid != path_uid(lib_id, path) {
                tx.execute(
                    "INSERT OR REPLACE INTO path_ids(library_id, path, uid) VALUES (?1, ?2, ?3)",
                    params![lib_id, path, uid],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

/// Records where photos went (`uid` now at `path`), so a rebuilt cache finds them under the same
/// id. Only ids that differ from what the path alone would give need a row.
async fn remap(app: &Arc<App>, lib_id: i64, moved: Vec<(String, String)>) -> Result<()> {
    if moved.is_empty() {
        return Ok(());
    }
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            for (uid, path) in &moved {
                tx.execute("DELETE FROM path_ids WHERE uid = ?1", [uid])?;
                tx.execute(
                    "DELETE FROM path_ids WHERE library_id = ?1 AND path = ?2",
                    params![lib_id, path],
                )?;
                if *uid != path_uid(lib_id, path) {
                    tx.execute(
                        "INSERT INTO path_ids(library_id, path, uid) VALUES (?1, ?2, ?3)",
                        params![lib_id, path, uid],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

/// Drops the recorded places of photos that are gone.
async fn forget(app: &Arc<App>, uids: Vec<String>) -> Result<()> {
    if uids.is_empty() {
        return Ok(());
    }
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            for u in &uids {
                tx.execute("DELETE FROM path_ids WHERE uid = ?1", [u])?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

/// Recorded ids by path for one library (see `remap`).
fn mapped_ids(app: &App, lib_id: i64) -> Result<HashMap<String, String>> {
    app.state.read_blocking(|c| {
        let mut st = c.prepare("SELECT path, uid FROM path_ids WHERE library_id = ?1")?;
        let rows = st.query_map([lib_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
    })
}

#[cfg(windows)]
fn volume_looks_stable(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut root = [0u16; 520];
    if unsafe { GetVolumePathNameW(w.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return false;
    }
    let mut fs = [0u16; 64];
    let mut flags = 0u32;
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut flags,
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    if ok == 0 {
        return false;
    }
    let fs = String::from_utf16_lossy(&fs[..fs.iter().position(|c| *c == 0).unwrap_or(fs.len())]);
    const HARD_LINKS: u32 = 0x0040_0000;
    const OPEN_BY_ID: u32 = 0x0100_0000;
    match fs.as_str() {
        "NTFS" => flags & HARD_LINKS != 0 && flags & OPEN_BY_ID != 0,
        "ReFS" => flags & OPEN_BY_ID != 0,
        _ => false,
    }
}

#[cfg(not(windows))]
fn volume_looks_stable(_path: &Path) -> bool {
    true
}

/// Files whose path vanished, by (size, modified time): candidates for a rename or move.
type Lost<T> = HashMap<(u64, i64), Vec<(String, T)>>;

/// The vanished file that a new file most likely is: same size and modified time, preferring
/// the same name (a move), else the only candidate (a rename). Ambiguous matches are skipped.
fn take_match<T>(lost: &mut Lost<T>, name: &str, size: u64, mtime: i64) -> Option<T> {
    let v = lost.get_mut(&(size, mtime))?;
    let i = v
        .iter()
        .position(|(n, _)| n == name)
        .or((v.len() == 1).then_some(0))?;
    Some(v.swap_remove(i).1)
}

fn existing_uid(app: &App, lib_id: i64, rel: &str) -> Option<String> {
    app.cache
        .read_blocking(|c| {
            Ok(c.query_row(
                "SELECT uid FROM items WHERE library_id = ?1 AND path = ?2",
                params![lib_id, rel],
                |r| r.get(0),
            )
            .optional()?)
        })
        .ok()
        .flatten()
}

/// The id a file at `rel` already has: its row in the cache, else the id recorded for its path.
fn known_uid(app: &App, lib_id: i64, rel: &str) -> Option<String> {
    existing_uid(app, lib_id, rel).or_else(|| {
        app.state
            .read_blocking(|c| {
                Ok(c.query_row(
                    "SELECT uid FROM path_ids WHERE library_id = ?1 AND path = ?2",
                    params![lib_id, rel],
                    |r| r.get(0),
                )
                .optional()?)
            })
            .ok()
            .flatten()
    })
}

/// Folders never indexed: CloudForm's own, hidden tool folders, recycle bins.
fn skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
        || name == "@eaDir"
        || name == "#recycle"
}

/// Retries items whose worker crashed or timed out last time (and, at startup, ones interrupted
/// by a stop before this fix existed).
pub async fn retry_transient(app: &Arc<App>) {
    let _ = app
        .cache
        .write(|c| {
            c.execute("UPDATE items SET work = 1 WHERE work = 3 OR (work = 2 AND error LIKE 'media worker failed%')", [])?;
            Ok(())
        })
        .await;
    app.scanner.wake();
}

/// Starts watchers, the processing loop, and the first full scan of every library.
pub fn start(app: &Arc<App>) {
    let a = app.clone();
    tokio::spawn(async move {
        retry_transient(&a).await;
        process_loop(a).await
    });
    let a = app.clone();
    tokio::spawn(async move {
        let libs = match a.state.read(library::photos).await {
            Ok(l) => l,
            Err(e) => {
                tracing::error!("scanner: can't list libraries: {e:#}");
                return;
            }
        };
        for lib in &libs {
            watch(&a, lib);
        }
        for lib in libs {
            if let Err(e) = full_scan(&a, &lib).await {
                tracing::warn!("scan of {} failed: {e:#}", lib.name);
            }
        }
    });
}

/// Re-reads library settings and (re)starts the watcher for one library.
pub fn watch(app: &Arc<App>, lib: &Library) {
    if !lib.photos() {
        return;
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<notify::Result<notify::Event>>();
    let mut w = match notify::recommended_watcher(move |res| {
        let _ = tx.send(res);
    }) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!("can't watch {}: {e}", lib.path.display());
            return;
        }
    };
    if let Err(e) = w.watch(&lib.path, RecursiveMode::Recursive) {
        tracing::warn!(
            "can't watch {} ({e}); changes are picked up by the nightly rescan",
            lib.path.display()
        );
        return;
    }
    app.scanner
        .watchers
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(lib.id, w);
    let app = app.clone();
    let lib_id = lib.id;
    tokio::spawn(async move {
        loop {
            let Some(first) = rx.recv().await else { return };
            let mut events = vec![first];
            // Debounce: gather everything that arrives within a short quiet window.
            loop {
                match tokio::time::timeout(Duration::from_millis(1500), rx.recv()).await {
                    Ok(Some(e)) => events.push(e),
                    Ok(None) => return,
                    Err(_) => break,
                }
            }
            let Ok(Some(lib)) = app.state.read(move |c| library::load(c, lib_id)).await else {
                return;
            };
            let mut paths = HashSet::new();
            let mut rescan = false;
            for e in events {
                match e {
                    Ok(ev) => {
                        if ev.need_rescan() {
                            rescan = true;
                        }
                        paths.extend(ev.paths);
                    }
                    Err(_) => rescan = true,
                }
            }
            let r = if rescan {
                full_scan(&app, &lib).await
            } else {
                apply_paths(&app, &lib, paths).await
            };
            if let Err(e) = r {
                tracing::warn!("watch update for {} failed: {e:#}", lib.name);
            }
        }
    });
}

pub fn unwatch(app: &App, lib_id: i64) {
    app.scanner
        .watchers
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&lib_id);
}

async fn apply_paths(app: &Arc<App>, lib: &Library, paths: HashSet<PathBuf>) -> Result<()> {
    let internal = lib.path.join(INTERNAL);
    let (mut present, mut gone) = (vec![], vec![]);
    for p in paths {
        if p.starts_with(&internal) || !p.starts_with(&lib.path) {
            continue;
        }
        if p.exists() {
            present.push(p)
        } else {
            gone.push(p)
        }
    }
    if !ids_stable(app, lib) && !gone.is_empty() && !present.is_empty() {
        carry_over(app, lib, &present, &gone).await?;
    }
    // Existing paths first, so a rename updates the row (same uid) before the old path is cleared.
    for p in present {
        if p.is_dir() {
            scan_tree(app, lib, &p, None).await?;
        } else if let Some(rel) = rel_of(&lib.path, &p) {
            index_one(app, lib, &rel, None).await?;
        }
    }
    for p in gone {
        if let Some(rel) = rel_of(&lib.path, &p) {
            remove_prefix(app, lib.id, &rel).await?;
        }
    }
    app.scanner.wake();
    Ok(())
}

/// On drives without stable file ids, an Explorer rename arrives as "old path gone, new path
/// appeared". Rows move to the new path (keeping their uid, so albums and favorites follow)
/// when name, size and modified time match.
async fn carry_over(
    app: &Arc<App>,
    lib: &Library,
    present: &[PathBuf],
    gone: &[PathBuf],
) -> Result<()> {
    let (app2, lib2, present, gone) = (app.clone(), lib.clone(), present.to_vec(), gone.to_vec());
    let moves: Vec<(String, String)> = tokio::task::spawn_blocking(move || -> Result<Vec<(String, String)>> {
        let mut lost: Lost<String> = HashMap::new();
        for g in &gone {
            let Some(rel) = rel_of(&lib2.path, g) else { continue };
            let rows: Vec<(String, String, i64, i64)> = app2.cache.read_blocking(|c| {
                let mut st = c.prepare(
                    "SELECT path, name, size, mtime FROM items
                     WHERE library_id = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')",
                )?;
                let rows = st.query_map(params![lib2.id, rel], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })?;
            for (path, name, size, mtime) in rows {
                lost.entry((size as u64, mtime)).or_default().push((name, path));
            }
        }
        if lost.is_empty() {
            return Ok(vec![]);
        }
        let mut moves = vec![];
        for p in &present {
            let files: Vec<PathBuf> = if p.is_dir() {
                walkdir::WalkDir::new(p)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_file())
                    .map(|e| e.into_path())
                    .collect()
            } else {
                vec![p.clone()]
            };
            for f in files {
                let (Some(rel), Ok(md)) = (rel_of(&lib2.path, &f), std::fs::metadata(&f)) else { continue };
                if cf_media::kind_for(&f).is_none() || existing_uid(&app2, lib2.id, &rel).is_some() {
                    continue;
                }
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(old) = take_match(&mut lost, &name, md.len(), mtime_ms(&md)) {
                    moves.push((old, rel));
                }
            }
        }
        Ok(moves)
    })
    .await??;
    for (old, new) in moves {
        move_rows(app, lib.id, &old, &new).await?;
        crate::albums::fix_paths(app, lib.id, &old, &new).await?;
    }
    Ok(())
}

/// Rewrites the paths of rows at `from` (a file) or below it (a folder) to `to`, keeping uids,
/// and records the new places so they survive a cache rebuild.
async fn move_rows(app: &Arc<App>, lib_id: i64, from: &str, to: &str) -> Result<()> {
    repath(app, lib_id, from, to).await?;
    let (app2, from, to) = (app.clone(), from.to_string(), to.to_string());
    let moved = app
        .cache
        .write(move |c| {
            let rows: Vec<(String, String)> = {
                let mut st = c.prepare(
                    "SELECT uid, path FROM items
                     WHERE library_id = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')",
                )?;
                let rows = st.query_map(params![lib_id, from], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            let tx = c.transaction()?;
            let mut moved = Vec::with_capacity(rows.len());
            for (uid, path) in rows {
                let new_path = format!("{to}{}", &path[from.len()..]);
                let (dir, name) = match new_path.rsplit_once('/') {
                    Some((d, n)) => (d.to_string(), n.to_string()),
                    None => (String::new(), new_path.clone()),
                };
                tx.execute("DELETE FROM items WHERE library_id = ?1 AND path = ?2 AND uid != ?3", params![lib_id, new_path, uid])?;
                tx.execute(
                    "UPDATE items SET path = ?2, dir = ?3, name = ?4, seq = ?5 WHERE uid = ?1",
                    params![uid, new_path, dir, name, app2.next_seq()],
                )?;
                moved.push((uid, new_path));
            }
            tx.commit()?;
            Ok(moved)
        })
        .await?;
    remap(app, lib_id, moved).await
}

/// Forgets who added what at or below `rel` (backups in the ledger, browser uploads' owners): no
/// file there is theirs any more. In the caller's transaction.
pub(crate) fn forget_owners(c: &rusqlite::Connection, lib_id: i64, rel: &str) -> Result<()> {
    for table in ["ledger", "file_owners"] {
        c.execute(
            &format!(
                "DELETE FROM {table}
                 WHERE library_id = ?1 AND (rel_path = ?2 OR substr(rel_path, 1, length(?2) + 1) = ?2 || '/')"
            ),
            params![lib_id, rel],
        )?;
    }
    Ok(())
}

/// Keeps the records kept by path (backups in the ledger, browser uploads' owners) on files that
/// moved, so the phone that sent one, or whoever uploaded it, can still verify or delete it.
pub(crate) async fn repath(app: &Arc<App>, lib_id: i64, from: &str, to: &str) -> Result<()> {
    let (from, to) = (from.to_string(), to.to_string());
    app.state
        .write(move |c| {
            for table in ["ledger", "file_owners"] {
                c.execute(
                    &format!(
                        "UPDATE OR REPLACE {table} SET rel_path = ?3 || substr(rel_path, length(?2) + 1)
                         WHERE library_id = ?1 AND (rel_path = ?2 OR substr(rel_path, 1, length(?2) + 1) = ?2 || '/')"
                    ),
                    params![lib_id, from, to],
                )?;
            }
            Ok(())
        })
        .await
}

/// Updates the gallery after CloudForm renamed or moved a file or folder (`from` → `to`).
/// Rows move in place, so a photo keeps its albums and heart on every kind of drive.
pub async fn moved(app: &Arc<App>, lib: &Library, from: &str, to: &str) -> Result<()> {
    if lib.music() {
        return Ok(()); // music.rs watches its own libraries
    }
    if !lib.photos() {
        // Files libraries aren't indexed, but who added what still follows the move.
        return repath(app, lib.id, from, to).await;
    }
    move_rows(app, lib.id, from, to).await?;
    let p = library::safe_join(&lib.path, to).map_err(|e| anyhow::anyhow!("{e}"))?;
    if p.is_dir() {
        scan_tree(app, lib, &p, None).await?;
    } else {
        index_one(app, lib, to, None).await?;
    }
    remove_prefix(app, lib.id, from).await?;
    app.scanner.wake();
    Ok(())
}

/// Re-indexes a folder or file CloudForm just restored or created.
pub async fn refresh(app: &Arc<App>, lib: &Library, rel: &str) -> Result<()> {
    if !lib.photos() {
        return Ok(());
    }
    let p = library::safe_join(&lib.path, rel).map_err(|e| anyhow::anyhow!("{e}"))?;
    if p.is_dir() {
        scan_tree(app, lib, &p, None).await?;
    } else {
        index_one(app, lib, rel, None).await?;
    }
    app.scanner.wake();
    Ok(())
}

/// Indexes a file CloudForm itself just wrote (backup commit, upload, move), right away.
pub fn index_new(app: &Arc<App>, lib_id: i64, rel: &str, origin: Option<i64>) {
    let (app, rel) = (app.clone(), rel.to_string());
    tokio::spawn(async move {
        let r = async {
            let lib = app
                .state
                .read(move |c| library::load(c, lib_id))
                .await?
                .context("library gone")?;
            if !lib.photos() {
                return Ok(());
            }
            index_one(&app, &lib, &rel, origin).await
        }
        .await;
        if let Err(e) = r {
            tracing::warn!("index {rel}: {e:#}");
        }
        app.scanner.wake();
    });
}

/// Origin device of files that came through backup, by path.
fn ledger_origins(app: &App, lib_id: i64) -> Result<HashMap<String, i64>> {
    app.state.read_blocking(|c| {
        // Rows that added the file come last, so they win over phones that only matched it.
        let mut st = c.prepare(
            "SELECT rel_path, device_id FROM ledger WHERE library_id = ?1 ORDER BY added",
        )?;
        let rows = st.query_map([lib_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
    })
}

struct Found {
    rel: String,
    uid: String,
    size: u64,
    mtime: i64,
    kind: MediaKind,
    mime: &'static str,
}

fn upsert(
    c: &Connection,
    app: &App,
    lib_id: i64,
    f: &Found,
    origin: Option<i64>,
    scan_gen: i64,
) -> Result<()> {
    // A different file now has this path (replaced in Explorer): drop the old row first.
    let other: Option<String> = c
        .query_row(
            "SELECT uid FROM items WHERE library_id = ?1 AND path = ?2 AND uid != ?3",
            params![lib_id, f.rel, f.uid],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(old) = other {
        delete_uid(c, app, &old)?;
    }
    let (dir, name) = match f.rel.rsplit_once('/') {
        Some((d, n)) => (d.to_string(), n.to_string()),
        None => (String::new(), f.rel.clone()),
    };
    // Until the worker reads the real date: a date in the file name, else the modified time.
    let named = crate::ingest::name_date(&name);
    let taken = named.unwrap_or(f.mtime);
    let tz = local_offset(taken);
    let seq = app.next_seq();
    c.execute(
        "INSERT INTO items(uid, library_id, path, dir, name, kind, size, mtime, taken_at, tz, month, mime, work, seq, scan_gen,
                           origin_device, date_source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?15, ?9, ?10, ?11, 1, ?12, ?13, ?14, ?16)
         ON CONFLICT(uid) DO UPDATE SET
           work = CASE WHEN items.size != excluded.size OR items.mtime != excluded.mtime THEN 1 ELSE items.work END,
           seq = CASE WHEN items.library_id != excluded.library_id OR items.path != excluded.path
                        OR items.size != excluded.size OR items.mtime != excluded.mtime THEN excluded.seq ELSE items.seq END,
           library_id = excluded.library_id, path = excluded.path, dir = excluded.dir, name = excluded.name,
           size = excluded.size, mtime = excluded.mtime, kind = excluded.kind, mime = excluded.mime,
           scan_gen = excluded.scan_gen, origin_device = COALESCE(excluded.origin_device, items.origin_device)",
        params![
            f.uid,
            lib_id,
            f.rel,
            dir,
            name,
            kind_code(f.kind),
            f.size as i64,
            f.mtime,
            tz,
            month_key(taken, tz),
            f.mime,
            seq,
            scan_gen,
            origin,
            taken,
            if named.is_some() { "filename" } else { "file" }
        ],
    )?;
    c.execute("DELETE FROM tombstones WHERE uid = ?1", [&f.uid])?;
    Ok(())
}

fn delete_uid(c: &Connection, app: &App, uid: &str) -> Result<()> {
    if c.execute("DELETE FROM items WHERE uid = ?1", [uid])? > 0 {
        c.execute(
            "INSERT INTO tombstones(uid, seq) VALUES (?1, ?2) ON CONFLICT(uid) DO UPDATE SET seq = excluded.seq",
            params![uid, app.next_seq()],
        )?;
    }
    Ok(())
}

fn stat(lib: &Library, path: &Path, stable: bool, existing: Option<String>) -> Option<Found> {
    let kind = cf_media::kind_for(path)?;
    let md = std::fs::metadata(path).ok()?;
    if !md.is_file() {
        return None;
    }
    let rel = rel_of(&lib.path, path)?;
    let uid = if stable {
        file_uid(path)?
    } else {
        existing.unwrap_or_else(|| path_uid(lib.id, &rel))
    };
    Some(Found {
        rel,
        uid,
        size: md.len(),
        mtime: mtime_ms(&md),
        kind,
        mime: cf_media::mime_for(path),
    })
}

pub async fn index_one(
    app: &Arc<App>,
    lib: &Library,
    rel: &str,
    origin: Option<i64>,
) -> Result<()> {
    let path = library::safe_join(&lib.path, rel).map_err(|e| anyhow::anyhow!("{e}"))?;
    let (lib2, app3, rel3) = (lib.clone(), app.clone(), rel.to_string());
    let found = tokio::task::spawn_blocking(move || {
        let stable = ids_stable(&app3, &lib2);
        let existing = if stable {
            None
        } else {
            known_uid(&app3, lib2.id, &rel3)
        };
        stat(&lib2, &path, stable, existing)
    })
    .await?;
    let Some(found) = found else { return Ok(()) };
    let origin = match origin {
        Some(o) => Some(o),
        None => {
            let (rel, lib_id) = (found.rel.clone(), lib.id);
            app.state
                .read(move |c| {
                    Ok(c.query_row(
                        "SELECT device_id FROM ledger WHERE library_id = ?1 AND rel_path = ?2",
                        params![lib_id, rel],
                        |r| r.get(0),
                    )
                    .optional()?)
                })
                .await?
        }
    };
    let (app2, lib_id) = (app.clone(), lib.id);
    let generation = current_gen(app, lib.id).await;
    app.cache
        .write(move |c| upsert(c, &app2, lib_id, &found, origin, generation))
        .await?;
    Ok(())
}

async fn current_gen(app: &Arc<App>, lib_id: i64) -> i64 {
    *app.scanner
        .last_full_scan
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&lib_id)
        .unwrap_or(&0)
}

/// Removes the row for `rel`, or every row below it when `rel` was a folder.
pub async fn remove_prefix(app: &Arc<App>, lib_id: i64, rel: &str) -> Result<()> {
    let (app2, rel) = (app.clone(), rel.to_string());
    let gone = app
        .cache
        .write(move |c| {
            let prefix = format!("{rel}/");
            let uids: Vec<String> = {
                let mut st = c.prepare(
                    "SELECT uid FROM items WHERE library_id = ?1 AND (path = ?2 OR substr(path, 1, length(?3)) = ?3)",
                )?;
                let rows = st.query_map(params![lib_id, rel, prefix], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let tx = c.transaction()?;
            for u in &uids {
                delete_uid(&tx, &app2, u)?;
            }
            tx.commit()?;
            Ok(uids)
        })
        .await?;
    forget(app, gone).await
}

/// Walks one subtree and indexes every media file in it (no deletions).
async fn scan_tree(
    app: &Arc<App>,
    lib: &Library,
    root: &Path,
    generation: Option<i64>,
) -> Result<()> {
    let (app2, lib2, root) = (app.clone(), lib.clone(), root.to_path_buf());
    let generation = match generation {
        Some(g) => g,
        None => current_gen(app, lib.id).await,
    };
    tokio::task::spawn_blocking(move || -> Result<()> {
        let origins = ledger_origins(&app2, lib2.id)?;
        let stable = ids_stable(&app2, &lib2);
        let mut batch = vec![];
        for e in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !(e.file_type().is_dir() && skip_dir(&e.file_name().to_string_lossy()))
            })
        {
            let Ok(e) = e else { continue };
            if !e.file_type().is_file() || cf_media::kind_for(e.path()).is_none() {
                continue;
            }
            let existing = if stable {
                None
            } else {
                rel_of(&lib2.path, e.path()).and_then(|r| known_uid(&app2, lib2.id, &r))
            };
            if let Some(f) = stat(&lib2, e.path(), stable, existing) {
                batch.push(f);
            }
            if batch.len() >= 500 {
                write_batch(
                    &app2,
                    lib2.id,
                    std::mem::take(&mut batch),
                    &origins,
                    generation,
                )?;
            }
        }
        write_batch(&app2, lib2.id, batch, &origins, generation)
    })
    .await?
}

fn write_batch(
    app: &Arc<App>,
    lib_id: i64,
    batch: Vec<Found>,
    origins: &HashMap<String, i64>,
    generation: i64,
) -> Result<()> {
    write_batch_ref(app, lib_id, &batch, origins, generation)
}

fn write_batch_ref(
    app: &Arc<App>,
    lib_id: i64,
    batch: &[Found],
    origins: &HashMap<String, i64>,
    generation: i64,
) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    app.cache.write_blocking(|c| {
        let tx = c.transaction()?;
        for f in batch {
            upsert(
                &tx,
                app,
                lib_id,
                f,
                origins.get(&f.rel).copied(),
                generation,
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// Full scan of a library: index new/changed files, forget files that are gone.
/// Skipped entirely when the drive is missing, so an unplugged drive never empties the gallery.
pub async fn full_scan(app: &Arc<App>, lib: &Library) -> Result<()> {
    if !lib.photos() {
        return Ok(()); // never photos: music.rs indexes music, and Files libraries aren't indexed
    }
    {
        let mut s = app
            .scanner
            .scanning
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if !s.insert(lib.id) {
            return Ok(());
        }
    }
    let r = full_scan_inner(app, lib).await;
    app.scanner
        .scanning
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&lib.id);
    app.scanner.wake();
    // Files copied into an encrypted group's folder (with Explorer, say) get encrypted too.
    crate::private::sweep_library(app, lib.id).await;
    r
}

async fn full_scan_inner(app: &Arc<App>, lib: &Library) -> Result<()> {
    if !lib.online() {
        tracing::warn!("skipping scan of {}: drive not available", lib.name);
        return Ok(());
    }
    let started = std::time::Instant::now();
    let generation = now_ms();
    let (app2, lib2) = (app.clone(), lib.clone());
    type Outcome = (u64, Vec<String>, Vec<(String, String)>);
    let (count, removed, carried) = tokio::task::spawn_blocking(move || -> Result<Outcome> {
        let existing: HashMap<String, (String, u64, i64)> = app2.cache.read_blocking(|c| {
            let mut st =
                c.prepare("SELECT path, uid, size, mtime FROM items WHERE library_id = ?1")?;
            let rows = st.query_map([lib2.id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get(1)?, r.get::<_, i64>(2)? as u64, r.get(3)?),
                ))
            })?;
            Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
        })?;
        let origins = ledger_origins(&app2, lib2.id)?;
        let stable = ids_stable(&app2, &lib2);
        // Ids recorded for renamed photos (drives tracked by path), for when the cache is new.
        let mapped = if stable {
            HashMap::new()
        } else {
            mapped_ids(&app2, lib2.id)?
        };
        let mut fresh: Vec<Found> = vec![];
        let mut seen = vec![];
        let mut seen_paths: HashSet<String> = HashSet::new();
        let mut count = 0u64;
        let mut root_ok = true;
        for e in walkdir::WalkDir::new(&lib2.path)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !(e.file_type().is_dir() && skip_dir(&e.file_name().to_string_lossy()))
            })
        {
            let e = match e {
                Ok(e) => e,
                Err(err) => {
                    if err.depth() == 0 {
                        root_ok = false;
                    }
                    continue;
                }
            };
            if !e.file_type().is_file() || cf_media::kind_for(e.path()).is_none() {
                continue;
            }
            count += 1;
            let Some(rel) = rel_of(&lib2.path, e.path()) else {
                continue;
            };
            let md = match e.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            seen_paths.insert(rel.clone());
            match existing.get(&rel) {
                Some((uid, size, mtime)) if *size == md.len() && *mtime == mtime_ms(&md) => {
                    seen.push(uid.clone())
                }
                other => {
                    let known = other
                        .map(|o| o.0.clone())
                        .or_else(|| mapped.get(&rel).cloned());
                    if let Some(f) = stat(&lib2, e.path(), stable, known) {
                        fresh.push(f);
                    }
                }
            }
            if seen.len() >= 5000 {
                mark_seen(&app2, std::mem::take(&mut seen), generation)?;
            }
        }
        mark_seen(&app2, seen, generation)?;
        if !root_ok || !lib2.online() {
            anyhow::bail!("library became unavailable during the scan; nothing was removed");
        }
        let mut carried = vec![];
        if !stable {
            // Files renamed or moved while CloudForm wasn't watching keep their uid.
            let mut lost: Lost<String> = HashMap::new();
            for (path, (uid, size, mtime)) in &existing {
                if !seen_paths.contains(path) {
                    let name = path.rsplit('/').next().unwrap_or(path).to_string();
                    lost.entry((*size, *mtime))
                        .or_default()
                        .push((name, uid.clone()));
                }
            }
            for f in fresh.iter_mut().filter(|f| !existing.contains_key(&f.rel)) {
                let name = f.rel.rsplit('/').next().unwrap_or(&f.rel).to_string();
                if let Some(uid) = take_match(&mut lost, &name, f.size, f.mtime) {
                    carried.push((uid.clone(), f.rel.clone()));
                    f.uid = uid;
                }
            }
        }
        for chunk in fresh.chunks(500) {
            write_batch_ref(&app2, lib2.id, chunk, &origins, generation)?;
        }
        // Rows not seen in this pass are files that are gone.
        let removed = app2.cache.write_blocking(|c| {
            let stale: Vec<String> = {
                let mut st =
                    c.prepare("SELECT uid FROM items WHERE library_id = ?1 AND scan_gen != ?2")?;
                let rows = st.query_map(params![lib2.id, generation], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let tx = c.transaction()?;
            for u in &stale {
                delete_uid(&tx, &app2, u)?;
            }
            tx.commit()?;
            Ok(stale)
        })?;
        Ok((count, removed, carried))
    })
    .await??;
    let removed_n = removed.len();
    forget(app, removed).await?;
    remap(app, lib.id, carried).await?;
    app.scanner
        .last_full_scan
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(lib.id, generation);
    tracing::info!(
        "scanned {}: {count} media files, {removed_n} removed, in {:.1}s",
        lib.name,
        started.elapsed().as_secs_f32()
    );
    Ok(())
}

fn mark_seen(app: &Arc<App>, uids: Vec<String>, generation: i64) -> Result<()> {
    if uids.is_empty() {
        return Ok(());
    }
    app.cache.write_blocking(|c| {
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare("UPDATE items SET scan_gen = ?2 WHERE uid = ?1")?;
            for u in &uids {
                st.execute(params![u, generation])?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

/// Thumbnail generation counter; bumping it re-renders every thumbnail in the background.
pub fn thumb_gen(c: &Connection) -> Result<u32> {
    Ok(
        c.query_row("SELECT value FROM meta WHERE key = 'thumb_gen'", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .and_then(|v| v.parse().ok())
        .unwrap_or(1),
    )
}

pub async fn bump_thumb_gen(app: &Arc<App>) -> Result<()> {
    app.cache
        .write(|c| {
            let g = thumb_gen(c)? + 1;
            c.execute(
                "INSERT INTO meta(key, value) VALUES ('thumb_gen', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [g.to_string()],
            )?;
            c.execute("UPDATE items SET work = 1 WHERE work != 1", [])?;
            Ok(())
        })
        .await?;
    app.scanner.wake();
    Ok(())
}

struct Job {
    uid: String,
    library_id: i64,
    path: String,
    size: u64,
    mtime: i64,
}

/// Feeds items needing metadata/thumbnails to the background worker pool, newest first.
async fn process_loop(app: Arc<App>) {
    let (tx, rx) = async_channel();
    let workers = 3;
    for _ in 0..workers {
        let (app, rx) = (app.clone(), rx.clone());
        tokio::spawn(async move {
            while let Some(job) = recv(&rx).await {
                let uid = job.uid.clone();
                if let Err(e) = process_job(&app, job).await {
                    tracing::debug!("processing {uid}: {e:#}");
                }
                app.scanner
                    .in_flight
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&uid);
            }
        });
    }
    loop {
        if app.shutdown.is_cancelled() {
            return;
        }
        let jobs: Vec<Job> = app
            .cache
            .read(|c| {
                let mut st = c.prepare("SELECT uid, library_id, path, size, mtime FROM items WHERE work = 1 ORDER BY mtime DESC LIMIT 64")?;
                let rows = st.query_map([], |r| {
                    Ok(Job { uid: r.get(0)?, library_id: r.get(1)?, path: r.get(2)?, size: r.get::<_, i64>(3)? as u64, mtime: r.get(4)? })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap_or_default();
        let mut sent = 0;
        for j in jobs {
            let new = app
                .scanner
                .in_flight
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(j.uid.clone());
            if new {
                sent += 1;
                if tx.send(j).await.is_err() {
                    return;
                }
            }
        }
        if sent == 0 {
            tokio::select! {
                _ = app.scanner.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(30)) => {}
                _ = app.shutdown.cancelled() => return,
            }
        }
    }
}

// A tiny MPMC channel from tokio primitives (bounded, so the dispatcher waits for free workers).
type Rx = Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<Job>>>;
fn async_channel() -> (tokio::sync::mpsc::Sender<Job>, Rx) {
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    (tx, Arc::new(tokio::sync::Mutex::new(rx)))
}
async fn recv(rx: &Rx) -> Option<Job> {
    rx.lock().await.recv().await
}

async fn process_job(app: &Arc<App>, job: Job) -> Result<()> {
    let lib_id = job.library_id;
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .context("library gone")?;
    if !lib.online() {
        return Ok(());
    }
    let path = library::safe_join(&lib.path, &job.path).map_err(|e| anyhow::anyhow!("{e}"))?;
    let settings = app.settings().thumbs;
    let spec = cf_media::ThumbSpec::from(&settings);
    let out = app.media.thumb_path(&job.uid, settings.format);
    let generation = app.cache.read(thumb_gen).await.unwrap_or(1);
    let result = app.media.process(&path, spec, &out, false).await;
    // An encrypted group's locations and blurred placeholders stay inside its files: the metadata
    // cache isn't encrypted.
    let sealed = crate::crypto::sealed(&path).ok().flatten().is_some();
    let result = result.map(|(mut m, thumbhash)| {
        if sealed {
            (m.lat, m.lon) = (None, None);
        }
        (m, thumbhash.filter(|_| !sealed))
    });
    // A worker that crashed, timed out or was stopped with the server says nothing about the file:
    // try again later (work = 3) instead of marking it unreadable.
    // A locked encrypted group waits the same way, until one of its members signs in.
    let transient = matches!(&result, Err(e) if format!("{e:#}").starts_with("media worker failed")
        || crate::crypto::is_locked_any(e));
    if transient && app.shutdown.is_cancelled() {
        return Ok(());
    }
    // A file whose pixels can't be decoded still gets its date and size, so it sorts correctly.
    let fallback = match (&result, transient) {
        (Err(_), false) => app.media.probe(&path).await.map(|mut m| {
            if sealed {
                (m.lat, m.lon) = (None, None);
            }
            m
        }),
        _ => None,
    };
    let app2 = app.clone();
    let uid = job.uid.clone();
    let ok = result.is_ok();
    app.cache
        .write(move |c| {
            // Skip if the file changed while we worked; it is queued again.
            let cur: Option<(i64, i64)> =
                c.query_row("SELECT size, mtime FROM items WHERE uid = ?1", [&uid], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            if cur != Some((job.size as i64, job.mtime)) {
                return Ok(());
            }
            let seq = app2.next_seq();
            match result {
                Ok((m, thumbhash)) => {
                    let taken = m.taken_at.unwrap_or(job.mtime);
                    let tz = m.tz_offset_min.unwrap_or_else(|| local_offset(taken));
                    let v = crate::media::thumb_version(&uid, job.size, job.mtime, generation);
                    c.execute(
                        "UPDATE items SET taken_at = ?2, tz = ?3, month = ?4, date_source = ?5, width = ?6, height = ?7,
                           duration_ms = ?8, camera = ?9, lat = ?10, lon = ?11, mime = ?12, thumbhash = ?13, thumb_v = ?14,
                           work = 0, error = NULL, seq = ?15, kind = ?16 WHERE uid = ?1",
                        params![
                            uid,
                            taken,
                            tz,
                            month_key(taken, tz),
                            m.date_source,
                            m.width,
                            m.height,
                            m.duration_ms.map(|d| d as i64),
                            m.camera,
                            m.lat,
                            m.lon,
                            m.mime,
                            thumbhash,
                            v,
                            seq,
                            kind_code(m.kind)
                        ],
                    )?;
                }
                Err(e) if transient => {
                    c.execute("UPDATE items SET work = 3, error = ?2 WHERE uid = ?1", params![uid, format!("{e:#}")])?;
                }
                Err(e) => {
                    c.execute("UPDATE items SET work = 2, error = ?2, seq = ?3 WHERE uid = ?1", params![uid, format!("{e:#}"), seq])?;
                    if let Some(m) = fallback {
                        let taken = m.taken_at.unwrap_or(job.mtime);
                        let tz = m.tz_offset_min.unwrap_or_else(|| local_offset(taken));
                        c.execute(
                            "UPDATE items SET taken_at = ?2, tz = ?3, month = ?4, date_source = ?5, width = ?6, height = ?7,
                               duration_ms = ?8, camera = ?9, lat = ?10, lon = ?11 WHERE uid = ?1",
                            params![
                                uid,
                                taken,
                                tz,
                                month_key(taken, tz),
                                m.date_source,
                                m.width,
                                m.height,
                                m.duration_ms.map(|d| d as i64),
                                m.camera,
                                m.lat,
                                m.lon
                            ],
                        )?;
                    }
                }
            }
            Ok(())
        })
        .await?;
    if ok {
        app.scanner.processed.fetch_add(1, Ordering::Relaxed);
    } else {
        app.scanner.failed.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

/// An item kept out of the background processing (and thumbnails made on request) while its file
/// is rewritten; let go when dropped.
pub struct Hold {
    app: Arc<App>,
    uid: String,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.app
            .scanner
            .in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.uid);
    }
}

/// Holds an item, once a run already processing it has finished (waiting up to a minute).
pub async fn hold(app: &Arc<App>, uid: &str) -> Option<Hold> {
    for _ in 0..240 {
        let free = app
            .scanner
            .in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(uid.to_string());
        if free {
            return Some(Hold {
                app: app.clone(),
                uid: uid.to_string(),
            });
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    None
}

impl Hold {
    /// Processes the held item again now (its file just changed): its size and shape, thumbnail
    /// and placeholder, and a new version for everything that shows it.
    pub async fn process(&self) -> Result<()> {
        let uid = self.uid.clone();
        let row: Option<(i64, String, i64, i64)> = self
            .app
            .cache
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT library_id, path, size, mtime FROM items WHERE uid = ?1",
                    [&uid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?)
            })
            .await?;
        let Some((library_id, path, size, mtime)) = row else {
            return Ok(());
        };
        process_job(
            &self.app,
            Job {
                uid: self.uid.clone(),
                library_id,
                path,
                size: size as u64,
                mtime,
            },
        )
        .await
    }
}

/// Makes a grid thumbnail now for a request that's waiting on it.
pub async fn thumb_now(app: &Arc<App>, uid: &str) -> Result<Option<PathBuf>> {
    let uid2 = uid.to_string();
    let row: Option<(i64, String, i64, i64)> = app
        .cache
        .read(move |c| {
            Ok(c.query_row(
                "SELECT library_id, path, size, mtime FROM items WHERE uid = ?1 AND work != 2",
                [&uid2],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?)
        })
        .await?;
    let Some((lib_id, rel, size, mtime)) = row else {
        return Ok(None);
    };
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .context("library")?;
    let path = library::safe_join(&lib.path, &rel).map_err(|e| anyhow::anyhow!("{e}"))?;
    let settings = app.settings().thumbs;
    let out = app.media.thumb_path(uid, settings.format);
    let job_uid = uid.to_string();
    let first = app
        .scanner
        .in_flight
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(job_uid.clone());
    if !first {
        // The background pool is on it; give it a moment.
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if out.exists() {
                return Ok(Some(out));
            }
        }
        return Ok(out.exists().then_some(out));
    }
    let r = process_job(
        app,
        Job {
            uid: job_uid.clone(),
            library_id: lib_id,
            path: rel,
            size: size as u64,
            mtime,
        },
    )
    .await;
    app.scanner
        .in_flight
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&job_uid);
    r?;
    let _ = path;
    Ok(out.exists().then_some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_keys_use_local_time() {
        // 2026-01-01T00:30 at UTC+2 is still 2025-12-31 22:30 UTC.
        let t = chrono::DateTime::parse_from_rfc3339("2025-12-31T22:30:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(month_key(t, 120), "2026-01");
        assert_eq!(month_key(t, 0), "2025-12");
    }

    #[test]
    fn uid_survives_rename() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.jpg");
        std::fs::write(&a, b"x").unwrap();
        let u1 = file_uid(&a).unwrap();
        let b = d.path().join("b.jpg");
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(file_uid(&b).unwrap(), u1);
        let c = d.path().join("c.jpg");
        std::fs::write(&c, b"x").unwrap();
        assert_ne!(file_uid(&c).unwrap(), u1);
    }

    #[test]
    fn rename_matching() {
        let mut lost: Lost<&str> = HashMap::new();
        lost.entry((10, 1))
            .or_default()
            .push(("a.jpg".into(), "uid-a"));
        assert_eq!(take_match(&mut lost, "renamed.jpg", 10, 1), Some("uid-a")); // unique: a rename
        lost.entry((10, 1))
            .or_default()
            .extend([("b.jpg".into(), "uid-b"), ("c.jpg".into(), "uid-c")]);
        assert_eq!(take_match(&mut lost, "c.jpg", 10, 1), Some("uid-c")); // same name: a move
        lost.entry((10, 1))
            .or_default()
            .push(("d.jpg".into(), "uid-d"));
        assert_eq!(take_match(&mut lost, "x.jpg", 10, 1), None); // ambiguous
        assert_eq!(take_match(&mut lost, "b.jpg", 11, 1), None); // different size
    }

    #[test]
    fn skip_rules() {
        assert!(skip_dir(".cloudform") && skip_dir(".stversions") && skip_dir("$RECYCLE.BIN"));
        assert!(!skip_dir("2026") && !skip_dir("Beach trip"));
    }
}
