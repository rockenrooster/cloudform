//! Folder scanner: full scans (startup, nightly), live watching (ReadDirectoryChangesW via notify),
//! and the processing queue that fills metadata and thumbnails, newest first.
//!
//! A scan and the watcher work the same way: `compare` looks at some folders and the gallery's rows
//! for them, and `settle` brings the rows in line. Only files that are new or changed are opened or
//! written about, so a look at a big folder where nothing happened costs its listing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use cf_proto::MediaKind;
use notify::event::{EventKind, ModifyKind};
use notify::{RecursiveMode, Watcher};
use rusqlite::{Connection, OptionalExtension, params};

use crate::app::App;
use crate::cache;
use crate::db::now_ms;
use crate::fsutil::mtime_ms;
use crate::ingest::local_offset;
use crate::library::{self, INTERNAL, Library, rel_of};

pub struct Scanner {
    in_flight: Mutex<HashSet<String>>,
    wake: tokio::sync::Notify,
    watchers: Mutex<HashMap<i64, notify::RecommendedWatcher>>,
    /// Libraries whose drive was there the last time anyone looked (`check_drives`).
    here: Mutex<HashSet<i64>>,
    scanning: Mutex<HashSet<i64>>,
    /// Libraries with a scan waiting for its turn: another one would find the same.
    queued: Mutex<HashSet<i64>>,
    /// Per library: one scan, or one batch of what the watcher saw, at a time.
    turns: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// Looks at folders going on now: the library, and what got a row meanwhile.
    looks: Mutex<HashMap<u64, (i64, HashSet<String>)>>,
    next_look: AtomicU64,
    /// Photos that looks found gone lately, by library and path (see `match_late`).
    lately: Mutex<HashMap<(i64, String), (Instant, Row)>>,
    pub processed: AtomicU64,
    pub failed: AtomicU64,
    /// Per library: do file ids survive renames on its drive?
    stable: Mutex<HashMap<i64, bool>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Scanner {
    pub fn new() -> Self {
        Self {
            in_flight: Mutex::new(HashSet::new()),
            wake: tokio::sync::Notify::new(),
            watchers: Mutex::new(HashMap::new()),
            here: Mutex::new(HashSet::new()),
            scanning: Mutex::new(HashSet::new()),
            queued: Mutex::new(HashSet::new()),
            turns: Mutex::new(HashMap::new()),
            looks: Mutex::new(HashMap::new()),
            next_look: AtomicU64::new(0),
            lately: Mutex::new(HashMap::new()),
            processed: AtomicU64::new(0),
            failed: AtomicU64::new(0),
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

    /// A library is watched from now on: its drive is here.
    pub(crate) fn mark_here(&self, lib_id: i64) {
        lock(&self.here).insert(lib_id);
    }

    fn turn(&self, lib_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.turns).entry(lib_id).or_default().clone()
    }

    /// A row is being written for `rel`: looks at its library going on now may have passed it by.
    fn note(&self, lib_id: i64, rel: &str) {
        for (lib, seen) in lock(&self.looks).values_mut() {
            if *lib == lib_id {
                seen.insert(rel.to_string());
            }
        }
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

/// A look at some of a library's folders, from before its rows are read until they're settled.
struct Look {
    app: Arc<App>,
    id: u64,
}

impl Look {
    fn begin(app: &Arc<App>, lib_id: i64) -> Self {
        let id = app.scanner.next_look.fetch_add(1, Ordering::Relaxed);
        lock(&app.scanner.looks).insert(id, (lib_id, HashSet::new()));
        Self {
            app: app.clone(),
            id,
        }
    }

    /// Ends it: the paths that got a row since it began.
    fn end(self) -> HashSet<String> {
        lock(&self.app.scanner.looks)
            .remove(&self.id)
            .map(|l| l.1)
            .unwrap_or_default()
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        lock(&self.app.scanner.looks).remove(&self.id);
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
        if !volume_looks_stable(&lib.path)? {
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
                make_way(&tx, lib_id, path)?;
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

/// The id kept for a photo that was at `path` and is gone makes way for the one there now: it's
/// kept on under a name no file can have.
fn make_way(c: &Connection, lib_id: i64, path: &str) -> Result<()> {
    c.prepare_cached(
        "UPDATE OR REPLACE path_ids SET path = path || char(10) || uid
         WHERE library_id = ?1 AND path = ?2 AND gone_at IS NOT NULL",
    )?
    .execute(params![lib_id, path])?;
    Ok(())
}

/// SQL: does anything still go by this id: an album, a heart, a link?
pub(crate) fn referred(uid: &str) -> String {
    let by =
        |table: &str, col: &str| format!("EXISTS (SELECT 1 FROM {table} r WHERE r.{col} = {uid})");
    format!(
        "({} OR {} OR {} OR {})",
        by("album_items", "uid"),
        by("favorites", "uid"),
        by("share_items", "uid"),
        by("albums", "cover_uid")
    )
}

/// A photo whose file is gone.
struct Gone {
    path: String,
    uid: String,
    size: u64,
    mtime: i64,
}

/// Photos that are gone. In a library tracked by path, the ids recorded for them, and those
/// something still goes by, are kept for a while (`tasks.rs`), marked with what the file was: back
/// from the Trash, or with the disk it was on, a photo is itself again, and another one that lands
/// at its path isn't it.
async fn forget(app: &Arc<App>, lib_id: i64, gone: Vec<Gone>) -> Result<()> {
    if gone.is_empty() {
        return Ok(());
    }
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            {
                let by_path = tx
                    .prepare("SELECT 1 FROM libraries WHERE id = ?1 AND id_mode = 'path'")?
                    .exists([lib_id])?;
                let mut known = tx.prepare(
                    "UPDATE path_ids SET gone_at = ?2, gone_size = ?3, gone_mtime = ?4 WHERE uid = ?1",
                )?;
                let mut keep = tx.prepare(&format!(
                    "INSERT INTO path_ids(library_id, path, uid, gone_at, gone_size, gone_mtime)
                     SELECT ?5, ?6, ?1, ?2, ?3, ?4 WHERE {}",
                    referred("?1")
                ))?;
                for g in &gone {
                    let (now, size) = (now_ms(), g.size as i64);
                    if known.execute(params![g.uid, now, size, g.mtime])? == 0 && by_path {
                        make_way(&tx, lib_id, &g.path)?;
                        keep.execute(params![g.uid, now, size, g.mtime, lib_id, g.path])?;
                    }
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

/// None when Windows won't say (the drive just went away).
#[cfg(windows)]
fn volume_looks_stable(path: &Path) -> Option<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut root = [0u16; 520];
    if unsafe { GetVolumePathNameW(w.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return None;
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
        return None;
    }
    let fs = String::from_utf16_lossy(&fs[..fs.iter().position(|c| *c == 0).unwrap_or(fs.len())]);
    const HARD_LINKS: u32 = 0x0040_0000;
    const OPEN_BY_ID: u32 = 0x0100_0000;
    Some(match fs.as_str() {
        "NTFS" => flags & HARD_LINKS != 0 && flags & OPEN_BY_ID != 0,
        "ReFS" => flags & OPEN_BY_ID != 0,
        _ => false,
    })
}

#[cfg(not(windows))]
fn volume_looks_stable(_path: &Path) -> Option<bool> {
    Some(true)
}

/// Folders never indexed: CloudForm's own, hidden tool folders, recycle bins.
fn skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
        || name == "@eaDir"
        || name == "#recycle"
}

/// Files that look like photos and aren't: what Macs leave beside each photo on other drives, and
/// photos a phone has in its trash or is still writing (a folder synced from one has them).
fn skip_file(name: &str) -> bool {
    name.starts_with("._") || name.starts_with(".trashed-") || name.starts_with(".pending-")
}

/// Whether the file or folder at `rel` is in a folder that's never indexed.
fn in_skipped(rel: &str) -> bool {
    rel.rsplit_once('/')
        .is_some_and(|(dir, _)| dir.split('/').any(skip_dir))
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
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

/// Has another go at files that couldn't be read: one library's when its rescan is asked for, all
/// of them after an update (this version may read more).
pub async fn retry_unreadable(app: &Arc<App>, lib_id: Option<i64>) {
    let r = app
        .cache
        .write(move |c| {
            let which = lib_id.map_or(String::new(), |id| format!(" AND library_id = {id}"));
            Ok(c.execute(
                &format!("UPDATE items SET work = 1 WHERE work = 2{which}"),
                [],
            )?)
        })
        .await;
    if let Err(e) = r {
        tracing::warn!("retrying unreadable files: {e:#}");
    }
    app.scanner.wake();
}

/// The first start of another version: files the last one couldn't read get another try.
async fn retry_after_update(app: &Arc<App>) {
    let new = app
        .cache
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO meta(key, value) VALUES ('tried_by', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value != excluded.value",
                [crate::app::VERSION],
            )? > 0)
        })
        .await
        .unwrap_or(false);
    if new {
        retry_unreadable(app, None).await;
    }
}

// ---------------------------------------------------------------------------
// Watching
// ---------------------------------------------------------------------------

/// How often drives that come and go are looked for, and every how many looks at all of them.
const DRIVES_EVERY: Duration = Duration::from_secs(60);
const ALL_DRIVES: u32 = 10;
/// Changes are looked at once nothing more has happened for this long...
const QUIET: Duration = Duration::from_millis(1500);
/// ...or after this long, so a big copy shows as it goes.
const LONGEST: Duration = Duration::from_secs(10);
/// More changed paths than this, and one look at the whole library is less work.
const MANY: usize = 2000;

/// Starts the processing loop, and watches and scans every library whose drive is here (one whose
/// drive comes later, then).
pub fn start(app: &Arc<App>) {
    let a = app.clone();
    tokio::spawn(async move {
        retry_transient(&a).await;
        retry_after_update(&a).await;
        process_loop(a).await
    });
    let a = app.clone();
    tokio::spawn(async move {
        for n in 0u32.. {
            check_drives(&a, n.is_multiple_of(ALL_DRIVES)).await;
            tokio::select! {
                _ = tokio::time::sleep(DRIVES_EVERY) => {}
                _ = a.shutdown.cancelled() => return,
            }
        }
    });
}

/// Watches and scans each library whose drive came back since the last look: plugged in again, or
/// ready only some time after the PC started. Without this it would wait for the nightly rescan,
/// and go unwatched until CloudForm restarts. `all`: looks at every drive, not only where one may
/// have come or gone.
pub async fn check_drives(app: &Arc<App>, all: bool) {
    forget_lately(app);
    let libs = match app.state.read(library::all).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("scanner: can't list libraries: {e:#}");
            return;
        }
    };
    for lib in libs {
        if lib.kind == library::Kind::Files {
            continue; // read from the disk each time it's opened
        }
        if !all && !may_differ(app, &lib) {
            continue;
        }
        let (a, l) = (app.clone(), lib.clone());
        let back = tokio::task::spawn_blocking(move || came_back(&a, &l)).await;
        if !back.unwrap_or(false) {
            continue;
        }
        if lib.music() {
            crate::music::start_library(app, &lib);
            continue;
        }
        watch(app, &lib);
        if let Err(e) = full_scan(app, &lib).await {
            tracing::warn!("scan of {} failed: {e:#}", lib.name);
        }
    }
}

/// Could a library's drive have come or gone since the last look? One that was here is here still
/// while its watch runs (Windows ends that with the drive), so its disk can go on sleeping.
fn may_differ(app: &App, lib: &Library) -> bool {
    !lock(&app.scanner.here).contains(&lib.id)
        || match lib.music() {
            true => crate::music::watch_ended(app, lib.id),
            false => lock(&app.scanner.watchers).get(&lib.id).is_some_and(ended),
        }
}

/// Is this library's drive here, and was it away at the last look (or did its watch end since)?
fn came_back(app: &App, lib: &Library) -> bool {
    let online = lib.online();
    let was = {
        let mut here = lock(&app.scanner.here);
        if online {
            !here.insert(lib.id)
        } else {
            here.remove(&lib.id)
        }
    };
    match (was, online) {
        (false, true) => true,
        (false, false) => false,
        (true, false) => {
            tracing::warn!("{}: its drive is away; looking for it", lib.name);
            if lib.music() {
                crate::music::unwatch(app, lib.id);
            } else {
                unwatch(app, lib.id);
            }
            false
        }
        // The drive went and came back between two looks: Windows ended the watch.
        (true, true) if lib.music() => crate::music::watch_ended(app, lib.id),
        (true, true) => lock(&app.scanner.watchers).get(&lib.id).is_some_and(ended),
    }
}

/// Did a watch end by itself (its folder's drive went away)?
pub(crate) fn ended(w: &notify::RecommendedWatcher) -> bool {
    w.watched_paths().map_or(true, |p| p.is_empty())
}

/// What the watcher said about one path.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Seen {
    /// A folder here may have come with everything in it (made, renamed, moved in), rather than
    /// had something change in it.
    deep: bool,
    /// Something of this name went away.
    left: bool,
}

/// Changes the watcher reported since the last time they were looked at.
#[derive(Default)]
struct News {
    seen: HashMap<PathBuf, Seen>,
    /// Look at the whole library: Windows lost count of the changes, or there are too many.
    all: bool,
}

impl News {
    fn add(&mut self, ev: notify::Result<notify::Event>) {
        match ev {
            Ok(ev) if !ev.need_rescan() => {
                let (deep, left) = match ev.kind {
                    EventKind::Access(_) => return,
                    EventKind::Modify(ModifyKind::Name(_)) | EventKind::Remove(_) => (true, true),
                    EventKind::Modify(_) => (false, false),
                    _ => (true, false),
                };
                for p in ev.paths {
                    let s = self.seen.entry(p).or_default();
                    s.deep |= deep;
                    s.left |= left;
                }
            }
            _ => self.all = true,
        }
        if self.all || self.seen.len() > MANY {
            self.all = true;
            self.seen.clear();
        }
    }
}

/// Re-reads library settings and (re)starts the watcher for one library.
pub fn watch(app: &Arc<App>, lib: &Library) {
    if !lib.photos() {
        return;
    }
    unwatch(app, lib.id); // one that ended by itself, or couldn't start again
    app.scanner.mark_here(lib.id);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<notify::Result<notify::Event>>();
    let internal = lib.path.join(INTERNAL);
    let mut w = match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        // CloudForm's own folder is no news, and an upload writes there all the time.
        if let Ok(ev) = &res
            && !ev.need_rescan()
            && ev.paths.iter().all(|p| p.starts_with(&internal))
        {
            return;
        }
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
    lock(&app.scanner.watchers).insert(lib.id, w);
    let app = app.clone();
    let lib_id = lib.id;
    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            let mut news = News::default();
            news.add(first);
            // Gather everything that arrives until it's quiet, or for long enough.
            let until = tokio::time::Instant::now() + LONGEST;
            while tokio::time::Instant::now() < until {
                match tokio::time::timeout(QUIET, rx.recv()).await {
                    Ok(Some(e)) => news.add(e),
                    Ok(None) => return,
                    Err(_) => break,
                }
            }
            let Ok(Some(lib)) = app.state.read(move |c| library::load(c, lib_id)).await else {
                return;
            };
            let r = if news.all {
                full_scan(&app, &lib).await
            } else {
                apply_paths(&app, &lib, news.seen).await
            };
            if let Err(e) = r {
                tracing::warn!("watch update for {} failed: {e:#}", lib.name);
            }
        }
    });
}

pub fn unwatch(app: &App, lib_id: i64) {
    lock(&app.scanner.here).remove(&lib_id);
    lock(&app.scanner.watchers).remove(&lib_id);
}

/// What's at `p` (links and junctions lead elsewhere, so they don't count). Windows opens a file by
/// its name in any case: after `trip.jpg` was renamed to `Trip.jpg`, the old name still answers.
/// `left` (something of that name went away) makes sure of the name.
fn there(p: &Path, left: bool) -> Option<std::fs::Metadata> {
    let md = std::fs::symlink_metadata(p).ok()?;
    if md.file_type().is_symlink() {
        return None;
    }
    if left
        && cfg!(windows)
        && let Ok(real) = std::fs::canonicalize(p)
        && let (Some(is), Some(was)) = (real.file_name(), p.file_name())
        && is != was
        && is.to_string_lossy().to_lowercase() == was.to_string_lossy().to_lowercase()
    {
        return None;
    }
    Some(md)
}

/// Looks at the paths the watcher named, and settles what changed there in one go: a rename is one
/// file gone and one new.
async fn apply_paths(app: &Arc<App>, lib: &Library, paths: HashMap<PathBuf, Seen>) -> Result<()> {
    let turn = app.scanner.turn(lib.id);
    let _turn = turn.lock().await;
    let look = Look::begin(app, lib.id);
    let (app2, lib2) = (app.clone(), lib.clone());
    let found = tokio::task::spawn_blocking(move || -> Result<Diff> {
        let mut diff = Diff::default();
        let mut gone = vec![];
        for (p, seen) in paths {
            let Some(rel) = rel_of(&lib2.path, &p).filter(|r| !in_skipped(r)) else {
                continue;
            };
            let r = match there(&p, seen.left) {
                Some(md) if md.is_dir() && skip_dir(file_name(&rel)) => Ok(()),
                Some(md) if md.is_dir() => compare(&app2, &lib2, &rel, seen.deep, &mut diff),
                Some(md) => compare_file(&app2, &lib2, &rel, &p, &md, &mut diff),
                None => {
                    // The library's own folder gone is its drive gone: that empties nothing.
                    gone.extend((!rel.is_empty()).then_some(rel));
                    Ok(())
                }
            };
            // One that can't be looked at doesn't keep the others from it.
            if let Err(e) = r {
                tracing::warn!("{}: {e:#}", lib2.name);
            }
        }
        for rel in gone {
            diff.lost.extend(rows_at(&app2, lib2.id, &rel)?);
        }
        Ok(diff)
    })
    .await??;
    settle(app, lib, found, look).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Comparing folders with the gallery
// ---------------------------------------------------------------------------

/// What the gallery has for a path.
#[derive(Clone)]
struct Row {
    uid: String,
    size: u64,
    mtime: i64,
}

/// A media file that is new to its path, or changed.
#[derive(Debug)]
struct Found {
    rel: String,
    /// Empty for one new to a library tracked by path: its row's writing picks one (`pick_uid`).
    uid: String,
    size: u64,
    mtime: i64,
    kind: MediaKind,
    mime: &'static str,
    /// Whose place it took: the id of another file that was at this path.
    over: Option<String>,
    /// CloudForm put it there: a backup, an upload, a file moved or restored.
    ours: bool,
}

/// How some folders differ from the gallery's rows for them.
#[derive(Default)]
struct Diff {
    /// Media files looked at.
    count: u64,
    fresh: Vec<Found>,
    /// Rows, by path, whose file isn't there any more.
    lost: HashMap<String, Row>,
}

fn read_rows(
    app: &App,
    which: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<HashMap<String, Row>> {
    app.cache.read_blocking(|c| {
        let mut st = c.prepare(&format!(
            "SELECT i.path, i.uid, i.size, i.mtime FROM items i WHERE i.library_id = ?1 AND {which}"
        ))?;
        let rows = st.query_map(params, |r| {
            Ok((
                r.get(0)?,
                Row {
                    uid: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                    mtime: r.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

/// The rows of a folder's own photos; `deep`: and of those below it (`""` is the whole library).
fn rows_in(app: &App, lib_id: i64, dir: &str, deep: bool) -> Result<HashMap<String, Row>> {
    let which = if deep {
        cache::under(dir, "?2")
    } else {
        "i.dir = ?2".into()
    };
    read_rows(app, &which, &[&lib_id, &dir])
}

/// The row of a file at `rel`, or those of everything below it when it was a folder.
fn rows_at(app: &App, lib_id: i64, rel: &str) -> Result<HashMap<String, Row>> {
    let which = cache::at_or_below("i.path", "?2");
    read_rows(app, &which, &[&lib_id, &rel])
}

/// Compares a folder (`""`: the library's own) with its rows; `deep`: and everything below it.
fn compare(app: &App, lib: &Library, dir: &str, deep: bool, diff: &mut Diff) -> Result<()> {
    let stable = ids_stable(app, lib);
    let mut rows = rows_in(app, lib.id, dir, deep)?;
    let root = library::safe_join(&lib.path, dir).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut unread = vec![];
    let entries = walkdir::WalkDir::new(&root)
        .follow_links(false)
        .max_depth(if deep { usize::MAX } else { 1 })
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir() && skip_dir(&e.file_name().to_string_lossy()))
        });
    for e in entries {
        let e = match e {
            Ok(e) => e,
            // Gone since it was noticed: so are its photos. The library's own folder is another matter.
            Err(err) if err.depth() == 0 && !dir.is_empty() && !root.exists() => break,
            Err(err) if err.depth() == 0 => {
                anyhow::bail!("{} can't be read: {err}", root.display())
            }
            // A folder that can't be read right now says nothing about the photos in it.
            Err(err) => {
                tracing::warn!("{}: {err}", lib.name);
                unread.extend(err.path().and_then(|p| rel_of(&lib.path, p)));
                continue;
            }
        };
        if !e.file_type().is_file()
            || skip_file(&e.file_name().to_string_lossy())
            || cf_media::kind_for(e.path()).is_none()
        {
            continue;
        }
        let Some(rel) = rel_of(&lib.path, e.path()) else {
            continue;
        };
        diff.count += 1;
        let row = rows.remove(&rel);
        if let Ok(md) = e.metadata() {
            note_file(lib, rel, e.path(), &md, stable, row, diff);
        }
    }
    rows.retain(|path, _| {
        !unread.iter().any(|d| {
            path.strip_prefix(d.as_str())
                .is_some_and(|r| r.starts_with('/'))
        })
    });
    diff.lost.extend(rows);
    Ok(())
}

/// Compares one file with its row.
fn compare_file(
    app: &App,
    lib: &Library,
    rel: &str,
    path: &Path,
    md: &std::fs::Metadata,
    diff: &mut Diff,
) -> Result<()> {
    if skip_file(file_name(rel)) || cf_media::kind_for(path).is_none() {
        return Ok(());
    }
    diff.count += 1;
    let row = read_rows(app, "i.path = ?2", &[&lib.id, &rel])?.remove(rel);
    let stable = ids_stable(app, lib);
    note_file(lib, rel.to_string(), path, md, stable, row, diff);
    Ok(())
}

/// Adds a file to `diff` unless its row says just what the disk does.
fn note_file(
    lib: &Library,
    rel: String,
    path: &Path,
    md: &std::fs::Metadata,
    stable: bool,
    row: Option<Row>,
    diff: &mut Diff,
) {
    if let Some(r) = &row
        && r.size == md.len()
        && r.mtime == mtime_ms(md)
    {
        return;
    }
    let known = row.as_ref().map(|r| r.uid.clone());
    let Some(f) = found(rel, path, md, stable, known) else {
        return tracing::debug!("{}: can't tell what {} is", lib.name, path.display());
    };
    // The photo that was here may be the one that turns up elsewhere (renamed to make room).
    if f.over.is_some()
        && let Some(r) = row
    {
        diff.lost.insert(f.rel.clone(), r);
    }
    diff.fresh.push(f);
}

/// A media file as it is on disk; `known` is the id its path has in the gallery.
fn found(
    rel: String,
    path: &Path,
    md: &std::fs::Metadata,
    stable: bool,
    known: Option<String>,
) -> Option<Found> {
    let kind = cf_media::kind_for(path)?;
    if !md.is_file() {
        return None;
    }
    let (uid, over) = if stable {
        let uid = file_uid(path)?;
        let over = known.filter(|k| *k != uid);
        (uid, over)
    } else {
        (known.unwrap_or_default(), None)
    };
    Some(Found {
        rel,
        uid,
        size: md.len(),
        mtime: mtime_ms(md),
        kind,
        mime: cf_media::mime_for(path),
        over,
        ours: false,
    })
}

/// Finds the photos that went from one path to another outside CloudForm: gone here (taken out of
/// `lost`), new there. Told apart by file id where the drive keeps those. Else by size and modified
/// time: under the same name (moved), or when only one is gone and one new (renamed); those get
/// their id back. Returns where each went from and to.
fn match_moves(
    fresh: &mut [Found],
    lost: &mut HashMap<String, Row>,
    stable: bool,
) -> Vec<(String, String)> {
    let mut moves = vec![];
    if stable {
        let by_id: HashMap<String, String> = lost
            .iter()
            .map(|(path, r)| (r.uid.clone(), path.clone()))
            .collect();
        for f in fresh.iter() {
            if let Some(from) = by_id.get(&f.uid)
                && lost.remove(from).is_some()
            {
                moves.push((from.clone(), f.rel.clone()));
            }
        }
        return moves;
    }
    let mut gone: HashMap<(u64, i64), Vec<String>> = HashMap::new();
    for (path, r) in lost.iter() {
        gone.entry((r.size, r.mtime))
            .or_default()
            .push(path.clone());
    }
    let mut take = |f: &mut Found, from: String| {
        if let Some(r) = lost.remove(&from) {
            f.uid = r.uid;
            moves.push((from, f.rel.clone()));
        }
    };
    for f in fresh.iter_mut().filter(|f| f.uid.is_empty()) {
        if let Some(v) = gone.get_mut(&(f.size, f.mtime))
            && let Some(i) = v.iter().position(|p| file_name(p) == file_name(&f.rel))
        {
            take(f, v.swap_remove(i));
        }
    }
    let mut left: HashMap<(u64, i64), u32> = HashMap::new();
    for f in fresh.iter().filter(|f| f.uid.is_empty()) {
        *left.entry((f.size, f.mtime)).or_default() += 1;
    }
    for f in fresh.iter_mut().filter(|f| f.uid.is_empty()) {
        let key = (f.size, f.mtime);
        if left[&key] == 1
            && let Some(v) = gone.get_mut(&key)
            && v.len() == 1
        {
            take(f, v.remove(0));
        }
    }
    moves
}

/// How long a photo found gone may take to turn up at another place and still be the same one (a
/// scan of a big library may lie in between).
const LATELY: Duration = Duration::from_secs(600);
/// How long a path may stand empty while an editor saves the photo there anew.
const SAVING: Duration = Duration::from_secs(60);

/// A move is news twice, gone here and new there, and a look (or a scan) may come between the two.
/// Seen new first: adds the row at its old place to `lost`, if the file there is gone.
fn left_behind(
    app: &App,
    lib: &Library,
    fresh: &[Found],
    lost: &mut HashMap<String, Row>,
    stable: bool,
) -> Result<()> {
    let row = |r: &rusqlite::Row| -> rusqlite::Result<(String, Row)> {
        Ok((
            r.get(0)?,
            Row {
                uid: r.get(1)?,
                size: r.get::<_, i64>(2)? as u64,
                mtime: r.get(3)?,
            },
        ))
    };
    let mut like = vec![];
    app.cache.read_blocking(|c| {
        if stable {
            let mut st = c.prepare(
                "SELECT path, uid, size, mtime FROM items WHERE uid = ?1 AND library_id = ?2 AND path != ?3",
            )?;
            for f in fresh {
                like.extend(st.query_row(params![f.uid, lib.id, f.rel], row).optional()?);
            }
            return Ok(());
        }
        let new = fresh.iter().filter(|f| f.uid.is_empty());
        let new: HashSet<(u64, i64)> = new.map(|f| (f.size, f.mtime)).collect();
        if new.is_empty() {
            return Ok(());
        }
        let mut st = c.prepare("SELECT path, uid, size, mtime FROM items WHERE library_id = ?1")?;
        let mut rows = st.query([lib.id])?;
        while let Some(r) = rows.next()? {
            if new.contains(&(r.get::<_, i64>(2)? as u64, r.get(3)?)) {
                like.push(row(r)?);
            }
        }
        Ok(())
    })?;
    for (path, r) in like {
        let gone = |p: PathBuf| matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        if !lost.contains_key(&path) && gone(lib.path.join(&path)) {
            lost.insert(path, r);
        }
    }
    Ok(())
}

/// The other half of `left_behind`: photos new here that an earlier look found gone elsewhere get
/// their id back. Returns where each went from and to.
fn match_late(
    app: &App,
    lib_id: i64,
    fresh: &mut [Found],
    stable: bool,
) -> Result<Vec<(String, String)>> {
    let like: HashSet<(u64, i64)> = fresh.iter().map(|f| (f.size, f.mtime)).collect();
    let mut gone: HashMap<String, Row> = lock(&app.scanner.lately)
        .iter()
        .filter(|((lib, _), (at, r))| {
            *lib == lib_id && at.elapsed() < LATELY && like.contains(&(r.size, r.mtime))
        })
        .map(|((_, path), (_, r))| (path.clone(), r.clone()))
        .collect();
    if gone.is_empty() {
        return Ok(vec![]);
    }
    let back = app.cache.read_blocking(|c| {
        let mut back = HashSet::new();
        for r in gone.values() {
            if has_row(c, &r.uid)? {
                back.insert(r.uid.clone());
            }
        }
        Ok(back)
    })?;
    gone.retain(|_, r| !back.contains(&r.uid));
    Ok(match_moves(fresh, &mut gone, stable))
}

/// Remembers photos just found gone, for `match_late` and `just_left`.
fn remember(app: &App, lib_id: i64, gone: &[Gone]) {
    let mut lately = lock(&app.scanner.lately);
    for g in gone {
        let row = Row {
            uid: g.uid.clone(),
            size: g.size,
            mtime: g.mtime,
        };
        lately.insert((lib_id, g.path.clone()), (Instant::now(), row));
    }
}

fn forget_lately(app: &App) {
    let mut lately = lock(&app.scanner.lately);
    lately.retain(|_, (at, _)| at.elapsed() < LATELY);
    if lately.is_empty() {
        lately.shrink_to_fit();
    }
}

/// What settling some folders leaves to say in the state database.
struct Settled {
    /// Photos renamed or moved outside CloudForm: from where, to where.
    moves: Vec<(String, String)>,
    /// Whole folders among them.
    folders: Vec<(String, String)>,
    /// Ids and the paths to record them for (libraries tracked by path).
    named: Vec<(String, String)>,
    gone: Vec<Gone>,
    /// Photos an editor saved a new file over: the old file's id, the new one's.
    saved_over: Vec<(String, String)>,
}

/// Brings the gallery in line with what a look at some folders found. A photo renamed, moved or
/// saved over outside CloudForm stays the same photo: its albums, heart and links, who sent it and
/// what's known about it follow. Returns how many are gone.
async fn settle(app: &Arc<App>, lib: &Library, found: Diff, look: Look) -> Result<usize> {
    let meanwhile = look.end();
    if found.fresh.is_empty() && found.lost.is_empty() {
        return Ok(0);
    }
    let (app2, lib2) = (app.clone(), lib.clone());
    let s =
        tokio::task::spawn_blocking(move || settle_rows(&app2, &lib2, found, &meanwhile)).await??;
    let gone = s.gone.len();
    remap(app, lib.id, s.named).await?;
    forget(app, lib.id, s.gone).await?;
    follow(app, lib.id, s.moves, s.folders).await?;
    carry_ids(app, s.saved_over).await?;
    app.scanner.wake();
    Ok(gone)
}

fn settle_rows(
    app: &App,
    lib: &Library,
    found: Diff,
    meanwhile: &HashSet<String>,
) -> Result<Settled> {
    let Diff {
        mut fresh,
        mut lost,
        ..
    } = found;
    let stable = ids_stable(app, lib);
    // What got its row while this look went on is there: the look had passed it by.
    lost.retain(|path, _| !meanwhile.contains(path));
    left_behind(app, lib, &fresh, &mut lost, stable)?;
    if !lost.is_empty() && !lib.online() {
        anyhow::bail!("library became unavailable during the scan; nothing was removed");
    }
    let mut moves = match_moves(&mut fresh, &mut lost, stable);
    let mut late = match_late(app, lib.id, &mut fresh, stable)?;
    let moved: HashSet<&str> = moves.iter().map(|m| m.1.as_str()).collect();
    let came: HashSet<&str> = late.iter().map(|m| m.1.as_str()).collect();
    let left: HashSet<&str> = moves.iter().map(|m| m.0.as_str()).collect();
    let (mut named, mut saved_over) = (vec![], vec![]);
    // Those that moved first and together, their rows out of each other's way (two may have
    // swapped names); then the others, a batch at a time.
    fresh.sort_by_key(|f| {
        let rel = f.rel.as_str();
        (!moved.contains(rel), !came.contains(rel))
    });
    let (went, others) = fresh.split_at(moves.len());
    for chunk in std::iter::once(went).chain(others.chunks(500)) {
        app.cache.write_blocking(|c| {
            let tx = c.transaction()?;
            if !moves.is_empty() && std::ptr::eq(chunk, went) {
                reseat(&tx, "items", "path", lib.id, &aside(&moves))?;
            }
            for f in chunk {
                let rel = f.rel.as_str();
                let over = match &f.over {
                    Some(old) => (!left.contains(rel)).then(|| old.clone()),
                    None if stable => just_left(&tx, app, lib.id, rel)?,
                    None => None,
                };
                if let Some(old) = over
                    && old != f.uid
                    && !has_row(&tx, &f.uid)?
                {
                    saved_over.push((old, f.uid.clone()));
                }
                let origin = origin_of(&tx, lib.id, rel)?;
                let uid = upsert(&tx, app, lib.id, f, origin)?;
                let known = moved.contains(rel) || came.contains(rel);
                if !stable && (known || to_record(&tx, lib.id, &uid, rel)?) {
                    named.push((uid, f.rel.clone()));
                }
            }
            tx.commit()?;
            Ok(())
        })?;
    }
    let gone = app.cache.write_blocking(|c| {
        let tx = c.transaction()?;
        let mut gone = vec![];
        for (path, r) in lost {
            if delete_row(&tx, app, &r.uid, lib.id, &path)? {
                gone.push(Gone {
                    path,
                    uid: r.uid,
                    size: r.size,
                    mtime: r.mtime,
                });
            }
        }
        tx.commit()?;
        Ok(gone)
    })?;
    for (from, _) in &late {
        lock(&app.scanner.lately).remove(&(lib.id, from.clone()));
    }
    remember(app, lib.id, &gone);
    // What's kept by path at the place a photo left some time ago may be another one's by now.
    late.retain(|(from, _)| rows_at(app, lib.id, from).is_ok_and(|r| r.is_empty()));
    moves.extend(late);
    let folders = folder_moves(app, lib, &moves, &fresh)?;
    Ok(Settled {
        moves,
        folders,
        named,
        gone,
        saved_over,
    })
}

/// Moves to names no file can have, for rows about to be written at their new path.
fn aside(moves: &[(String, String)]) -> Vec<(String, String)> {
    let name = |(i, (from, _)): (usize, &(String, String))| (from.clone(), format!(":gone {i}"));
    moves.iter().enumerate().map(name).collect()
}

/// The whole folders among some moves: `a/x.jpg` → `b/x.jpg` with no `a` left on disk, and nothing
/// in `b` but what just came, is folder `a` renamed to `b`.
fn folder_moves(
    app: &App,
    lib: &Library,
    moves: &[(String, String)],
    fresh: &[Found],
) -> Result<Vec<(String, String)>> {
    let parent = |p: &str| p.rsplit_once('/').map(|(d, _)| d.to_string());
    let pairs: HashSet<(String, String)> = moves
        .iter()
        .filter(|(a, b)| file_name(a) == file_name(b))
        .filter_map(|(a, b)| Some((parent(a)?, parent(b)?)))
        .collect();
    let mut out: Vec<(String, String)> = vec![];
    for (a, b) in pairs {
        // The highest folder that went: `2026/Trip/Day 1` moved because `2026/Trip` did.
        let mut top = None;
        let (mut x, mut y) = (a, b);
        while x != y && there(&lib.path.join(&x), true).is_none() && lib.path.join(&y).is_dir() {
            top = Some((x.clone(), y.clone()));
            let same = file_name(&x) == file_name(&y);
            match (parent(&x), parent(&y)) {
                (Some(p), Some(q)) if same => (x, y) = (p, q),
                _ => break,
            }
        }
        let Some((a, b)) = top.filter(|t| !out.contains(t)) else {
            continue;
        };
        let below = format!("{b}/");
        let came = fresh.iter().filter(|f| f.rel.starts_with(&below)).count();
        if rows_in(app, lib.id, &b, true)?.len() == came {
            out.push((a, b));
        }
    }
    Ok(out)
}

/// What's kept by path follows files renamed or moved outside CloudForm: who sent or uploaded each,
/// its hash, links to it, and folders shown in Albums. All in one go, so files that swapped names
/// keep them apart; what was still kept at a new place was another file's, and goes.
async fn follow(
    app: &Arc<App>,
    lib_id: i64,
    moves: Vec<(String, String)>,
    folders: Vec<(String, String)>,
) -> Result<()> {
    if moves.is_empty() {
        return Ok(());
    }
    let (moves, folders) = (Arc::new(moves), Arc::new(folders));
    let (m, f) = (moves.clone(), folders);
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            for table in ["ledger", "file_owners"] {
                reseat(&tx, table, "rel_path", lib_id, &m)?;
            }
            for (from, to) in f.iter() {
                crate::albums::relink(&tx, lib_id, from, to)?;
            }
            crate::shares::retarget(&tx, lib_id, |p| {
                m.iter()
                    .find(|(from, _)| from == p)
                    .map(|(_, to)| to.clone())
                    .or_else(|| {
                        f.iter()
                            .find_map(|(from, to)| crate::shares::moved_path(p, from, to))
                    })
            })?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.cache
        .write(move |c| {
            let tx = c.transaction()?;
            reseat(&tx, "hashes", "path", lib_id, &moves)?;
            tx.commit()?;
            Ok(())
        })
        .await
}

/// Gives the rows kept at each `from` the path `to`.
fn reseat(
    c: &Connection,
    table: &str,
    col: &str,
    lib_id: i64,
    moves: &[(String, String)],
) -> Result<()> {
    let mut mv = c.prepare(&format!(
        "UPDATE {table} SET {col} = ?3 WHERE library_id = ?1 AND {col} = ?2"
    ))?;
    let mut clear = c.prepare(&format!(
        "DELETE FROM {table} WHERE library_id = ?1 AND {col} = ?2"
    ))?;
    // First all out of the way, under names no file can have.
    for (i, (from, _)) in moves.iter().enumerate() {
        mv.execute(params![lib_id, from, format!(":{i}")])?;
    }
    for (i, (_, to)) in moves.iter().enumerate() {
        clear.execute(params![lib_id, to])?;
        mv.execute(params![lib_id, format!(":{i}"), to])?;
    }
    Ok(())
}

/// Many editors save by writing a new file and putting it in the old one's place. On drives that
/// keep file ids that's a new id for the same photo: its albums, hearts, covers and links go on.
async fn carry_ids(app: &Arc<App>, pairs: Vec<(String, String)>) -> Result<()> {
    if pairs.is_empty() {
        return Ok(());
    }
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            for (old, new) in &pairs {
                for table in ["album_items", "favorites", "share_items"] {
                    tx.execute(
                        &format!("UPDATE OR REPLACE {table} SET uid = ?2 WHERE uid = ?1"),
                        [old, new],
                    )?;
                }
                tx.execute(
                    "UPDATE albums SET cover_uid = ?2 WHERE cover_uid = ?1",
                    [old, new],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

// ---------------------------------------------------------------------------
// Moves CloudForm makes
// ---------------------------------------------------------------------------

/// Rewrites the paths of rows at `from` (a file) or below it (a folder) to `to`, keeping uids,
/// and records the new places so they survive a cache rebuild.
async fn move_rows(app: &Arc<App>, lib_id: i64, from: &str, to: &str) -> Result<()> {
    repath(app, lib_id, from, to).await?;
    let (app2, from, to) = (app.clone(), from.to_string(), to.to_string());
    let moved = app
        .cache
        .write(move |c| {
            let rows: Vec<(String, String)> = {
                let mut st = c.prepare(&format!(
                    "SELECT uid, path FROM items WHERE library_id = ?1 AND {}",
                    cache::at_or_below("path", "?2")
                ))?;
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
                tx.execute(
                    "DELETE FROM items WHERE library_id = ?1 AND path = ?2 AND uid != ?3",
                    params![lib_id, new_path, uid],
                )?;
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
                "DELETE FROM {table} WHERE library_id = ?1 AND {}",
                cache::at_or_below("rel_path", "?2")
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
                         WHERE library_id = ?1 AND {}",
                        cache::at_or_below("rel_path", "?2")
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
    look_at(app, lib, to).await?;
    remove_prefix(app, lib.id, from).await?;
    app.scanner.wake();
    Ok(())
}

/// Re-indexes a folder or file CloudForm just restored or created.
pub async fn refresh(app: &Arc<App>, lib: &Library, rel: &str) -> Result<()> {
    if !lib.photos() {
        return Ok(());
    }
    look_at(app, lib, rel).await?;
    app.scanner.wake();
    Ok(())
}

/// Looks at one file, or a folder and everything below it, that CloudForm just put there.
async fn look_at(app: &Arc<App>, lib: &Library, rel: &str) -> Result<()> {
    let p = library::safe_join(&lib.path, rel).map_err(|e| anyhow::anyhow!("{e}"))?;
    if !p.is_dir() {
        return index_one(app, lib, rel, None).await;
    }
    let look = Look::begin(app, lib.id);
    let (app2, lib2, rel) = (app.clone(), lib.clone(), rel.to_string());
    let found = tokio::task::spawn_blocking(move || {
        let mut diff = Diff::default();
        compare(&app2, &lib2, &rel, true, &mut diff).map(|_| diff)
    })
    .await??;
    settle(app, lib, found, look).await?;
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
            replace(&app, &lib, &rel).await?;
            index_one(&app, &lib, &rel, origin).await
        }
        .await;
        if let Err(e) = r {
            tracing::warn!("index {rel}: {e:#}");
        }
        app.scanner.wake();
    });
}

/// A new file is at `rel`. The row that's still there is another photo's, which went away with
/// nobody noticing yet: its id isn't for the new one. (Where files have ids, that shows by itself.)
async fn replace(app: &Arc<App>, lib: &Library, rel: &str) -> Result<()> {
    let (app2, lib2, rel) = (app.clone(), lib.clone(), rel.to_string());
    let gone = tokio::task::spawn_blocking(move || -> Result<Vec<Gone>> {
        if ids_stable(&app2, &lib2) {
            return Ok(vec![]);
        }
        let path = library::safe_join(&lib2.path, &rel).map_err(|e| anyhow::anyhow!("{e}"))?;
        let md = std::fs::metadata(&path)?;
        let row = read_rows(&app2, "i.path = ?2", &[&lib2.id, &rel])?.remove(&rel);
        let Some(r) = row.filter(|r| r.size != md.len() || r.mtime != mtime_ms(&md)) else {
            return Ok(vec![]);
        };
        let was = |c: &mut Connection| delete_row(c, &app2, &r.uid, lib2.id, &rel);
        if !app2.cache.write_blocking(was)? {
            return Ok(vec![]);
        }
        let gone = vec![Gone {
            path: rel,
            uid: r.uid,
            size: r.size,
            mtime: r.mtime,
        }];
        remember(&app2, lib2.id, &gone);
        Ok(gone)
    })
    .await??;
    forget(app, lib.id, gone).await
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

/// The phone a file came from, if it came through backup: the one that sent it, before any that
/// only had the same one. (`st` is the state database, attached to the cache's connections.)
fn origin_of(c: &Connection, lib_id: i64, rel: &str) -> Result<Option<i64>> {
    Ok(c.prepare_cached(
        "SELECT device_id FROM st.ledger WHERE library_id = ?1 AND rel_path = ?2 ORDER BY added DESC LIMIT 1",
    )?
    .query_row(params![lib_id, rel], |r| r.get(0))
    .optional()?)
}

fn has_row(c: &Connection, uid: &str) -> Result<bool> {
    Ok(c.prepare_cached("SELECT 1 FROM items WHERE uid = ?1")?
        .exists([uid])?)
}

/// The id of a photo gone from `rel` moments ago, if it's nowhere else: its editor may just be
/// saving it anew.
fn just_left(c: &Connection, app: &App, lib_id: i64, rel: &str) -> Result<Option<String>> {
    let uid = lock(&app.scanner.lately)
        .get(&(lib_id, rel.to_string()))
        .filter(|(at, _)| at.elapsed() < SAVING)
        .map(|(_, r)| r.uid.clone());
    match uid {
        Some(uid) if !has_row(c, &uid)? => Ok(Some(uid)),
        _ => Ok(None),
    }
}

/// Must the state database hear where this photo is (`remap`)? When its id isn't the one its path
/// gives; and when it was gone, and is back.
fn to_record(c: &Connection, lib_id: i64, uid: &str, rel: &str) -> Result<bool> {
    Ok(uid != path_uid(lib_id, rel)
        || c.prepare_cached("SELECT 1 FROM st.path_ids WHERE uid = ?1 AND gone_at IS NOT NULL")?
            .exists([uid])?)
}

/// The id for a photo new to a library tracked by path.
fn pick_uid(c: &Connection, lib_id: i64, f: &Found) -> Result<String> {
    // Indexed since the look at its folder.
    let row: Option<String> = c
        .prepare_cached("SELECT uid FROM items WHERE library_id = ?1 AND path = ?2")?
        .query_row(params![lib_id, f.rel], |r| r.get(0))
        .optional()?;
    if let Some(uid) = row {
        return Ok(uid);
    }
    // The one recorded for its path, if this is that photo: the cache is new; or it's back from the
    // Trash (or with its disk), still the size and date it was; or an editor is just saving it anew.
    // One whose place another photo took is kept under its path and a line break (`make_way`).
    let since = match f.ours {
        true => i64::MAX,
        false => now_ms() - SAVING.as_millis() as i64,
    };
    let kept: Option<String> = c
        .prepare_cached(
            "SELECT uid FROM st.path_ids
             WHERE library_id = ?1 AND (path = ?2 OR (path > ?2 || char(10) AND path < ?2 || char(11)))
               AND ((path = ?2 AND (gone_at IS NULL OR gone_at > ?5)) OR (gone_size = ?3 AND gone_mtime = ?4))
             ORDER BY gone_at IS NULL DESC, gone_size = ?3 AND gone_mtime = ?4 DESC LIMIT 1",
        )?
        .query_row(
            params![lib_id, f.rel, f.size as i64, f.mtime, since],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(uid) = kept
        && !has_row(c, &uid)?
    {
        return Ok(uid);
    }
    // From its path; but a photo first seen at this path, and moved or deleted since, keeps the id
    // it has.
    let mut taken = c.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM items WHERE uid = ?1)
             OR EXISTS (SELECT 1 FROM st.path_ids WHERE uid = ?1)",
    )?;
    let mut uid = path_uid(lib_id, &f.rel);
    let mut n = 1;
    while taken.query_row([&uid], |r| r.get(0))? {
        n += 1;
        uid = path_uid(lib_id, &format!("{}\n{n}", f.rel)); // no name has a line break in it
    }
    Ok(uid)
}

/// Writes a file's row; returns its id.
fn upsert(
    c: &Connection,
    app: &App,
    lib_id: i64,
    f: &Found,
    origin: Option<i64>,
) -> Result<String> {
    app.scanner.note(lib_id, &f.rel);
    let uid = if f.uid.is_empty() {
        pick_uid(c, lib_id, f)?
    } else {
        f.uid.clone()
    };
    // A different file now has this path (replaced in Explorer): drop the old row first.
    let other: Option<String> = c
        .prepare_cached("SELECT uid FROM items WHERE library_id = ?1 AND path = ?2 AND uid != ?3")?
        .query_row(params![lib_id, f.rel, uid], |r| r.get(0))
        .optional()?;
    if let Some(old) = other {
        delete_row(c, app, &old, lib_id, &f.rel)?;
    }
    let (dir, name) = match f.rel.rsplit_once('/') {
        Some((d, n)) => (d, n),
        None => ("", f.rel.as_str()),
    };
    // Until the worker reads the real date: a date in the file name, else the modified time.
    let named = crate::ingest::name_date(name);
    let taken = named.unwrap_or(f.mtime);
    let tz = local_offset(taken);
    let seq = app.next_seq();
    c.prepare_cached(
        "INSERT INTO items(uid, library_id, path, dir, name, kind, size, mtime, taken_at, tz, month, mime, work, seq,
                           origin_device, date_source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?14, ?9, ?10, ?11, 1, ?12, ?13, ?15)
         ON CONFLICT(uid) DO UPDATE SET
           work = CASE WHEN items.size != excluded.size OR items.mtime != excluded.mtime THEN 1 ELSE items.work END,
           seq = CASE WHEN items.library_id != excluded.library_id OR items.path != excluded.path
                        OR items.size != excluded.size OR items.mtime != excluded.mtime THEN excluded.seq ELSE items.seq END,
           library_id = excluded.library_id, path = excluded.path, dir = excluded.dir, name = excluded.name,
           size = excluded.size, mtime = excluded.mtime, kind = excluded.kind, mime = excluded.mime,
           origin_device = COALESCE(excluded.origin_device, items.origin_device)",
    )?
    .execute(params![
        uid,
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
        origin,
        taken,
        if named.is_some() { "filename" } else { "file" }
    ])?;
    c.prepare_cached("DELETE FROM tombstones WHERE uid = ?1")?
        .execute([&uid])?;
    Ok(uid)
}

/// Takes a photo out of the gallery if it's still the one at `path`; phones hear of it.
fn delete_row(c: &Connection, app: &App, uid: &str, lib_id: i64, path: &str) -> Result<bool> {
    let n = c
        .prepare_cached("DELETE FROM items WHERE uid = ?1 AND library_id = ?2 AND path = ?3")?
        .execute(params![uid, lib_id, path])?;
    if n > 0 {
        c.prepare_cached(
            "INSERT INTO tombstones(uid, seq) VALUES (?1, ?2) ON CONFLICT(uid) DO UPDATE SET seq = excluded.seq",
        )?
        .execute(params![uid, app.next_seq()])?;
    }
    Ok(n > 0)
}

pub async fn index_one(
    app: &Arc<App>,
    lib: &Library,
    rel: &str,
    origin: Option<i64>,
) -> Result<()> {
    let path = library::safe_join(&lib.path, rel).map_err(|e| anyhow::anyhow!("{e}"))?;
    let (lib2, app2, rel2) = (lib.clone(), app.clone(), rel.to_string());
    let named = tokio::task::spawn_blocking(move || -> Result<Option<(String, String)>> {
        let stable = ids_stable(&app2, &lib2);
        let Some(mut f) = std::fs::metadata(&path)
            .ok()
            .and_then(|md| found(rel2, &path, &md, stable, None))
        else {
            return Ok(None);
        };
        f.ours = true;
        app2.cache.write_blocking(|c| {
            let origin = match origin {
                Some(o) => Some(o),
                None => origin_of(c, lib2.id, &f.rel)?,
            };
            let uid = upsert(c, &app2, lib2.id, &f, origin)?;
            let record = !stable && to_record(c, lib2.id, &uid, &f.rel)?;
            Ok(record.then_some((uid, f.rel)))
        })
    })
    .await??;
    remap(app, lib.id, named.into_iter().collect()).await
}

/// Removes the row for `rel`, or every row below it when `rel` was a folder.
pub async fn remove_prefix(app: &Arc<App>, lib_id: i64, rel: &str) -> Result<()> {
    let (app2, rel) = (app.clone(), rel.to_string());
    let gone = tokio::task::spawn_blocking(move || -> Result<Vec<Gone>> {
        let rows = rows_at(&app2, lib_id, &rel)?;
        app2.cache.write_blocking(|c| {
            let tx = c.transaction()?;
            let mut gone = vec![];
            for (path, r) in rows {
                if delete_row(&tx, &app2, &r.uid, lib_id, &path)? {
                    gone.push(Gone {
                        path,
                        uid: r.uid,
                        size: r.size,
                        mtime: r.mtime,
                    });
                }
            }
            tx.commit()?;
            Ok(gone)
        })
    })
    .await??;
    forget(app, lib_id, gone).await
}

/// Full scan of a library: index new/changed files, forget files that are gone.
/// Skipped entirely when the drive is missing, so an unplugged drive never empties the gallery.
/// One at a time per library; asked for while one runs, another follows it (the first may be past
/// what changed since).
pub async fn full_scan(app: &Arc<App>, lib: &Library) -> Result<()> {
    if !lib.photos() {
        return Ok(()); // never photos: music.rs indexes music, and Files libraries aren't indexed
    }
    if !lock(&app.scanner.queued).insert(lib.id) {
        return Ok(());
    }
    let turn = app.scanner.turn(lib.id);
    let running = turn.lock().await;
    lock(&app.scanner.queued).remove(&lib.id);
    lock(&app.scanner.scanning).insert(lib.id);
    let r = full_scan_inner(app, lib).await;
    lock(&app.scanner.scanning).remove(&lib.id);
    drop(running);
    app.scanner.wake();
    // Files copied into an encrypted group's folder (with Explorer, say) get encrypted too.
    crate::private::sweep_library(app, lib.id).await;
    r
}

async fn full_scan_inner(app: &Arc<App>, lib: &Library) -> Result<()> {
    let started = Instant::now();
    let look = Look::begin(app, lib.id);
    let (app2, lib2) = (app.clone(), lib.clone());
    let found = tokio::task::spawn_blocking(move || -> Result<Option<Diff>> {
        if !lib2.online() {
            return Ok(None);
        }
        let mut diff = Diff::default();
        compare(&app2, &lib2, "", true, &mut diff)?;
        Ok(Some(diff))
    })
    .await??;
    let Some(found) = found else {
        tracing::warn!("skipping scan of {}: drive not available", lib.name);
        return Ok(());
    };
    let (count, fresh) = (found.count, found.fresh.len());
    let gone = settle(app, lib, found, look).await?;
    tracing::info!(
        "scanned {}: {count} media files, {fresh} new or changed, {gone} removed, in {:.1}s",
        lib.name,
        started.elapsed().as_secs_f32()
    );
    Ok(())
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
        // Only photos on drives that are here: the others wait without holding anything up.
        let here = libraries_here(&app).await;
        let jobs: Vec<Job> = app
            .cache
            .read(move |c| {
                let mut st = c.prepare(&format!(
                    "SELECT uid, library_id, path, size, mtime FROM items WHERE work = 1 AND library_id IN ({here})
                     ORDER BY mtime DESC LIMIT 64"
                ))?;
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

/// Ids of the photo libraries whose drive is here now, for `IN (...)`. While no photo waits to be
/// processed that's none, without a look at any: the disks can go on sleeping.
async fn libraries_here(app: &Arc<App>) -> String {
    let waiting = app
        .cache
        .read(|c| {
            Ok(c.prepare_cached("SELECT 1 FROM items WHERE work = 1")?
                .exists([])?)
        })
        .await;
    if !waiting.unwrap_or(true) {
        return crate::db::id_list(&[]);
    }
    let libs = app.state.read(library::photos).await.unwrap_or_default();
    let ids = tokio::task::spawn_blocking(move || {
        libs.iter()
            .filter(|l| l.online())
            .map(|l| l.id)
            .collect::<Vec<_>>()
    });
    crate::db::id_list(&ids.await.unwrap_or_default())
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

/// Holds an item, unless it's being processed right now.
fn try_hold(app: &Arc<App>, uid: &str) -> Option<Hold> {
    let free = lock(&app.scanner.in_flight).insert(uid.to_string());
    free.then(|| Hold {
        app: app.clone(),
        uid: uid.to_string(),
    })
}

/// Holds an item, once a run already processing it has finished (waiting up to a minute).
pub async fn hold(app: &Arc<App>, uid: &str) -> Option<Hold> {
    for _ in 0..240 {
        if let Some(h) = try_hold(app, uid) {
            return Some(h);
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
    let settings = app.settings().thumbs;
    let out = app.media.thumb_path(uid, settings.format);
    let Some(held) = try_hold(app, uid) else {
        // The background pool is on it; give it a moment.
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if out.exists() {
                return Ok(Some(out));
            }
        }
        return Ok(None);
    };
    // `held` lets go of the photo however this ends: also when whoever asked goes away meanwhile.
    process_job(
        app,
        Job {
            uid: held.uid.clone(),
            library_id: lib_id,
            path: rel,
            size: size as u64,
            mtime,
        },
    )
    .await?;
    drop(held);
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

    /// A file new at `rel`, as a library tracked by path finds it.
    fn new_at(rel: &str, size: u64, mtime: i64) -> Found {
        Found {
            rel: rel.into(),
            uid: String::new(),
            size,
            mtime,
            kind: MediaKind::Image,
            mime: "image/jpeg",
            over: None,
            ours: false,
        }
    }

    #[test]
    fn rename_matching() {
        let gone = |rows: &[&str]| -> HashMap<String, Row> {
            let row = |p: &str| Row {
                uid: format!("uid-{p}"),
                size: 10,
                mtime: 1,
            };
            rows.iter().map(|p| (p.to_string(), row(p))).collect()
        };
        let matched = |lost: &[&str], new: &[Found]| {
            let mut lost = gone(lost);
            let mut fresh: Vec<Found> = new
                .iter()
                .map(|f| new_at(&f.rel, f.size, f.mtime))
                .collect();
            let mut moves = match_moves(&mut fresh, &mut lost, false);
            moves.sort();
            for (from, to) in &moves {
                let f = fresh.iter().find(|f| f.rel == *to).unwrap();
                assert_eq!(f.uid, format!("uid-{from}"));
                assert!(!lost.contains_key(from));
            }
            moves
        };
        let m = |a: &str, b: &str| (a.to_string(), b.to_string());
        // Only one gone and one new like it: a rename.
        assert_eq!(
            matched(&["a.jpg"], &[new_at("b.jpg", 10, 1)]),
            [m("a.jpg", "b.jpg")]
        );
        // The same name elsewhere is a move, whichever is looked at first.
        assert_eq!(
            matched(
                &["a.jpg"],
                &[new_at("x.jpg", 10, 1), new_at("d/a.jpg", 10, 1)]
            ),
            [m("a.jpg", "d/a.jpg")]
        );
        assert_eq!(
            matched(&["a.jpg", "b.jpg"], &[new_at("d/b.jpg", 10, 1)]),
            [m("b.jpg", "d/b.jpg")]
        );
        // Which one? No guessing. And another size or date is another photo.
        assert!(matched(&["a.jpg", "b.jpg"], &[new_at("x.jpg", 10, 1)]).is_empty());
        let two = [new_at("x.jpg", 10, 1), new_at("y.jpg", 10, 1)];
        assert!(matched(&["a.jpg"], &two).is_empty());
        assert!(matched(&["a.jpg"], &[new_at("a2.jpg", 11, 1)]).is_empty());
        assert!(matched(&["a.jpg"], &[new_at("a2.jpg", 10, 2)]).is_empty());
    }

    use crate::ingest::props::env;

    /// Paths of a library's photos in the gallery.
    fn listed(app: &App, lib_id: i64) -> Vec<String> {
        app.cache
            .read_blocking(|c| {
                let mut st =
                    c.prepare("SELECT path FROM items WHERE library_id = ?1 ORDER BY path")?;
                let rows = st.query_map([lib_id], |r| r.get(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .unwrap()
    }

    /// Waits (up to `secs`) for something that happens in the background.
    async fn until(secs: u64, what: impl Fn() -> bool) -> bool {
        for _ in 0..secs * 20 {
            if what() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        what()
    }

    /// A library on a drive that keeps file ids, and one tracked by path (a drive pool).
    async fn each_kind() -> Vec<crate::ingest::props::Env> {
        let mut out = vec![];
        for stable in [true, false] {
            let e = env().await;
            lock(&e.app.scanner.stable).insert(e.lib.id, stable);
            let mode = if stable { "file" } else { "path" };
            e.app
                .state
                .write(move |c| Ok(c.execute("UPDATE libraries SET id_mode = ?1", [mode])?))
                .await
                .unwrap();
            out.push(e);
        }
        out
    }

    fn write(lib: &Library, rel: &str, data: &[u8]) -> PathBuf {
        let p = lib.path.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }

    /// What the watcher says when Explorer renames or moves these (from, to).
    fn renames(lib: &Library, pairs: &[(&str, &str)]) -> HashMap<PathBuf, Seen> {
        let mut out = HashMap::new();
        for (from, to) in pairs {
            let (deep, left) = (true, true);
            out.insert(lib.path.join(from), Seen { deep, left });
            out.entry(lib.path.join(to))
                .or_insert(Seen { deep, left: false });
        }
        out
    }

    fn uid_at(app: &App, lib_id: i64, rel: &str) -> String {
        rows_at(app, lib_id, rel).unwrap().remove(rel).unwrap().uid
    }

    async fn sql(app: &App, q: &'static str) {
        let run = move |c: &mut Connection| Ok(c.execute_batch(q)?);
        app.state.write_blocking(run).unwrap();
    }

    fn text(app: &App, q: &str) -> String {
        app.state
            .read_blocking(|c| Ok(c.query_row(q, [], |r| r.get(0))?))
            .unwrap()
    }

    /// A photo that arrives while a scan runs, in a folder the scan is already past, stays in the
    /// gallery: a scan forgets only files that were there before it and are gone.
    #[tokio::test]
    async fn a_photo_that_arrives_during_a_scan_stays() {
        for e in each_kind().await {
            write(&e.lib, "a/old.jpg", b"old");
            write(&e.lib, "a/back.jpg", b"back");
            full_scan(&e.app, &e.lib).await.unwrap();
            // The scan looks while one is away (in the Trash, say); then a backup lands a new one,
            // and the other comes back.
            let back = e.lib.path.join("a/back.jpg");
            std::fs::remove_file(&back).unwrap();
            let look = Look::begin(&e.app, e.lib.id);
            let mut found = Diff::default();
            compare(&e.app, &e.lib, "", true, &mut found).unwrap();
            write(&e.lib, "a/new.jpg", b"new");
            write(&e.lib, "a/back.jpg", b"back");
            for rel in ["a/new.jpg", "a/back.jpg"] {
                index_one(&e.app, &e.lib, rel, None).await.unwrap();
            }
            let gone = settle(&e.app, &e.lib, found, look).await.unwrap();
            assert_eq!(gone, 0);
            assert_eq!(
                listed(&e.app, e.lib.id),
                ["a/back.jpg", "a/new.jpg", "a/old.jpg"]
            );
        }
    }

    /// Looking again at a folder where nothing happened writes nothing, and one new photo in a big
    /// folder is one row.
    #[tokio::test]
    async fn a_look_writes_only_what_changed() {
        for e in each_kind().await {
            for i in 0..50 {
                write(&e.lib, &format!("2026/{i}.jpg"), b"x");
            }
            full_scan(&e.app, &e.lib).await.unwrap();
            let before = e.app.seq.load(Ordering::SeqCst);
            full_scan(&e.app, &e.lib).await.unwrap();
            let folder =
                |left| HashMap::from([(e.lib.path.join("2026"), Seen { deep: false, left })]);
            apply_paths(&e.app, &e.lib, folder(false)).await.unwrap();
            assert_eq!(
                e.app.seq.load(Ordering::SeqCst),
                before,
                "a row was written"
            );
            write(&e.lib, "2026/new.jpg", b"new");
            std::fs::remove_file(e.lib.path.join("2026/7.jpg")).unwrap();
            // Only the folder was reported (Windows lost the rest): its listing says it all.
            apply_paths(&e.app, &e.lib, folder(false)).await.unwrap();
            assert_eq!(e.app.seq.load(Ordering::SeqCst), before + 2);
            let now = listed(&e.app, e.lib.id);
            assert!(now.contains(&"2026/new.jpg".to_string()) && now.len() == 50);
        }
    }

    /// Photos waiting for their thumbnails on a drive that's away don't hold up (or spin past)
    /// the ones on drives that are here.
    #[tokio::test(flavor = "multi_thread")]
    async fn photos_on_a_missing_drive_dont_hold_up_the_others() {
        let e = env().await;
        let gone = e.dir.path().join("unplugged").display().to_string();
        let away: i64 = e
            .app
            .state
            .write(move |c| {
                c.execute(
                    "INSERT INTO libraries(name, path, writable, marker_id, created_at) VALUES ('Away', ?1, 1, 'm', 0)",
                    [gone],
                )?;
                Ok(c.last_insert_rowid())
            })
            .await
            .unwrap();
        std::fs::write(e.lib.path.join("here.jpg"), b"x").unwrap();
        index_one(&e.app, &e.lib, "here.jpg", None).await.unwrap();
        let app = e.app.clone();
        e.app
            .cache
            .write(move |c| {
                for i in 0..200 {
                    // Newer: they come first.
                    let mut f = new_at(&format!("{i}.jpg"), 1, now_ms() + 1_000_000);
                    f.uid = format!("away{i}");
                    upsert(c, &app, away, &f, None)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        tokio::spawn(process_loop(e.app.clone()));
        let waiting = || -> i64 {
            e.app
                .cache
                .read_blocking(|c| {
                    Ok(c.query_row(
                        "SELECT COUNT(*) FROM items WHERE path = 'here.jpg' AND work = 1",
                        [],
                        |r| r.get(0),
                    )?)
                })
                .unwrap()
        };
        assert!(until(5, || waiting() == 0).await, "never got its turn");
        e.app.shutdown.cancel();
    }

    /// Someone scrolled past a photo while its thumbnail was being made: it's made the next time.
    #[tokio::test]
    async fn a_thumbnail_nobody_waited_for_is_made_later() {
        let e = env().await;
        write(&e.lib, "a.jpg", b"a");
        index_one(&e.app, &e.lib, "a.jpg", None).await.unwrap();
        let uid = uid_at(&e.app, e.lib.id, "a.jpg");
        let busy = || lock(&e.app.scanner.in_flight).contains(&uid);
        tokio::select! {
            biased;
            _ = async { while !busy() { tokio::task::yield_now().await } } => {}
            _ = thumb_now(&e.app, &uid) => panic!("done before anyone could leave"),
        }
        assert!(!busy(), "still counted as being made");
    }

    /// Many files deleted at once in Explorer leave the gallery even when Windows has more changes
    /// than it can report (it says only that it lost some).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_big_delete_in_explorer_is_noticed() {
        let e = env().await;
        let files: Vec<PathBuf> = (0..1200)
            .map(|i| {
                let rel = format!("d{}/a photo with quite a long name {i}.jpg", i % 8);
                e.lib.path.join(rel)
            })
            .collect();
        for d in 0..8 {
            std::fs::create_dir_all(e.lib.path.join(format!("d{d}"))).unwrap();
        }
        let all = |f: fn(&Path) -> std::io::Result<()>| {
            std::thread::scope(|s| {
                for part in files.chunks(150) {
                    s.spawn(move || part.iter().for_each(|p| f(p).unwrap()));
                }
            });
        };
        all(|p| std::fs::write(p, b"x"));
        full_scan(&e.app, &e.lib).await.unwrap();
        assert_eq!(listed(&e.app, e.lib.id).len(), files.len());
        watch(&e.app, &e.lib);
        all(|p| std::fs::remove_file(p));
        let empty = until(30, || listed(&e.app, e.lib.id).is_empty()).await;
        assert!(empty, "{} still listed", listed(&e.app, e.lib.id).len());
        unwatch(&e.app, e.lib.id);
    }

    /// A phone backing up (CloudForm writes to its own folder all the while) doesn't hold up what
    /// else happens in the library.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_long_upload_doesnt_hide_other_changes() {
        let e = env().await;
        std::fs::create_dir_all(e.lib.tmp_dir()).unwrap();
        watch(&e.app, &e.lib);
        let part = e.lib.tmp_dir().join("upload.part");
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d2 = done.clone();
        let upload = std::thread::spawn(move || {
            for i in 0u64.. {
                if d2.load(Ordering::Relaxed) {
                    return;
                }
                std::fs::write(&part, i.to_le_bytes()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        write(&e.lib, "copied.jpg", b"x");
        let seen = until(8, || !listed(&e.app, e.lib.id).is_empty()).await;
        done.store(true, Ordering::Relaxed);
        upload.join().unwrap();
        assert!(seen, "waited for the upload to end");
        unwatch(&e.app, e.lib.id);
    }

    /// Changes that never stop are looked at now and then, not only when they do.
    #[test]
    fn news_adds_up() {
        use notify::event::{CreateKind, DataChange, Flag, RemoveKind, RenameMode};
        use notify::{Event, EventKind as K};
        let ev = |k: K, p: &str| Ok(Event::new(k).add_path(p.into()));
        let mut n = News::default();
        n.add(ev(K::Modify(ModifyKind::Data(DataChange::Any)), "2026"));
        assert_eq!(n.seen[Path::new("2026")], Seen::default());
        n.add(ev(K::Create(CreateKind::Any), "2026"));
        n.add(ev(K::Remove(RemoveKind::Any), "a.jpg"));
        n.add(ev(K::Modify(ModifyKind::Name(RenameMode::To)), "a.jpg"));
        let (deep, left) = (true, true);
        assert_eq!(n.seen[Path::new("2026")], Seen { deep, left: false });
        assert_eq!(n.seen[Path::new("a.jpg")], Seen { deep, left });
        assert!(!n.all);
        // Windows lost some, or there are very many: one look at everything instead.
        n.add(Ok(Event::new(K::Other).set_flag(Flag::Rescan)));
        assert!(n.all && n.seen.is_empty());
        let mut n = News::default();
        for i in 0..=MANY {
            n.add(ev(K::Create(CreateKind::Any), &format!("{i}.jpg")));
        }
        assert!(n.all && n.seen.is_empty());
        let mut n = News::default();
        n.add(Err(notify::Error::generic("the drive went away")));
        assert!(n.all);
    }

    /// A drive that isn't ready when CloudForm starts, or that comes back, is watched and looked
    /// through then; its photos stay listed while it's away.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_drive_that_comes_back_is_looked_at() {
        let e = env().await;
        write(&e.lib, "a.jpg", b"a");
        let away = e.dir.path().join("away");
        std::fs::rename(&e.lib.path, &away).unwrap();
        check_drives(&e.app, false).await;
        assert!(listed(&e.app, e.lib.id).is_empty());
        std::fs::rename(&away, &e.lib.path).unwrap();
        check_drives(&e.app, false).await;
        assert_eq!(listed(&e.app, e.lib.id), ["a.jpg"]);
        // Watched, too.
        write(&e.lib, "b.jpg", b"b");
        assert!(until(8, || listed(&e.app, e.lib.id).len() == 2).await);
        // Nothing to do while it stays, not even a look at the disk.
        assert!(!may_differ(&e.app, &e.lib));
        let (app, lib) = (e.app.clone(), e.lib.clone());
        let back = move || came_back(&app, &lib);
        assert!(!tokio::task::spawn_blocking(back).await.unwrap());
        // Gone again (Windows lets go of a watched folder only once it isn't watched).
        unwatch(&e.app, e.lib.id);
        lock(&e.app.scanner.here).insert(e.lib.id);
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::rename(&e.lib.path, &away).unwrap();
        check_drives(&e.app, true).await;
        full_scan(&e.app, &e.lib).await.unwrap();
        assert_eq!(
            listed(&e.app, e.lib.id).len(),
            2,
            "an absent drive empties nothing"
        );
        std::fs::rename(&away, &e.lib.path).unwrap();
        write(&e.lib, "c.jpg", b"c");
        check_drives(&e.app, false).await;
        assert_eq!(listed(&e.app, e.lib.id).len(), 3);
        unwatch(&e.app, e.lib.id);
    }

    /// A photo a phone backed up, renamed or moved in Explorer: it stays the same photo, and the
    /// records of who sent it follow, so that phone can still free up its copy or delete it.
    #[tokio::test]
    async fn who_sent_a_photo_follows_it_through_explorer() {
        for e in each_kind().await {
            let from = write(&e.lib, "2026/a.jpg", b"photo");
            index_one(&e.app, &e.lib, "2026/a.jpg", None).await.unwrap();
            let uid = uid_at(&e.app, e.lib.id, "2026/a.jpg");
            let (dev, lib_id) = (e.caller.device_id.unwrap(), e.lib.id);
            e.app
                .state
                .write(move |c| {
                    c.execute(
                        "INSERT INTO ledger(device_id, hash, size, library_id, rel_path, received_at, added)
                         VALUES (?1, 'h', 5, ?2, '2026/a.jpg', 0, 1)",
                        params![dev, lib_id],
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
            let sent = |app: &App| text(app, "SELECT rel_path FROM ledger WHERE hash = 'h'");
            // Seen by the watcher.
            std::fs::create_dir_all(e.lib.path.join("2026/Trip")).unwrap();
            let to = e.lib.path.join("2026/Trip/a.jpg");
            std::fs::rename(&from, &to).unwrap();
            let seen = renames(&e.lib, &[("2026/a.jpg", "2026/Trip/a.jpg")]);
            apply_paths(&e.app, &e.lib, seen).await.unwrap();
            assert_eq!(listed(&e.app, e.lib.id), ["2026/Trip/a.jpg"]);
            assert_eq!(sent(&e.app), "2026/Trip/a.jpg");
            // Found by a scan (renamed while the server was down).
            std::fs::rename(&to, e.lib.path.join("2026/b.jpg")).unwrap();
            full_scan(&e.app, &e.lib).await.unwrap();
            assert_eq!(listed(&e.app, e.lib.id), ["2026/b.jpg"]);
            assert_eq!(sent(&e.app), "2026/b.jpg");
            assert_eq!(uid_at(&e.app, e.lib.id, "2026/b.jpg"), uid);
        }
    }

    /// Files that swapped names keep their own records.
    #[tokio::test]
    async fn swapped_names_keep_their_records_apart() {
        let e = env().await;
        let (a, b) = (
            write(&e.lib, "a.jpg", b"one"),
            write(&e.lib, "b.jpg", b"two!"),
        );
        full_scan(&e.app, &e.lib).await.unwrap();
        let (ua, ub) = (uid_at(&e.app, 1, "a.jpg"), uid_at(&e.app, 1, "b.jpg"));
        sql(
            &e.app,
            "INSERT INTO file_owners(library_id, rel_path, user_id) VALUES (1, 'a.jpg', 1);
             INSERT INTO users(id, username, display_name, password_hash, created_at) VALUES (9, 'u', 'U', 'x', 0);
             INSERT INTO file_owners(library_id, rel_path, user_id) VALUES (1, 'b.jpg', 9);",
        )
        .await;
        let c = e.lib.path.join("c.jpg");
        for (x, y) in [(&a, &c), (&b, &a), (&c, &b)] {
            std::fs::rename(x, y).unwrap();
        }
        full_scan(&e.app, &e.lib).await.unwrap();
        assert_eq!(uid_at(&e.app, 1, "a.jpg"), ub);
        assert_eq!(uid_at(&e.app, 1, "b.jpg"), ua);
        let whose = |p: &str| {
            let q = format!("SELECT CAST(user_id AS TEXT) FROM file_owners WHERE rel_path = '{p}'");
            text(&e.app, &q)
        };
        assert_eq!((whose("a.jpg"), whose("b.jpg")), ("9".into(), "1".into()));
    }

    /// A folder renamed in Explorer: links to it, a folder album's link and "Show in Albums" go
    /// with it. A folder merged into another one doesn't open that one to its links.
    #[tokio::test]
    async fn links_and_albums_follow_a_folder_renamed_in_explorer() {
        for e in each_kind().await {
            for i in 0..3 {
                write(&e.lib, &format!("2026/Trip/Day 1/{i}.jpg"), &[i; 9]);
            }
            write(&e.lib, "2026/Other/x.jpg", b"other");
            full_scan(&e.app, &e.lib).await.unwrap();
            sql(
                &e.app,
                r#"INSERT INTO linked_folders(library_id, dir, created_at) VALUES (1, '2026/Trip/Day 1', 0);
                   INSERT INTO shares(token, owner_id, target, title, created_at) VALUES
                     ('folder', 1, '{"type":"folder","library_id":1,"dir":"2026/Trip"}', '', 0),
                     ('album', 1, '{"type":"album","album_id":"f1:2026/Trip"}', '', 0);"#,
            )
            .await;
            let state = |app: &App| {
                (
                    text(app, "SELECT dir FROM linked_folders"),
                    text(app, "SELECT target FROM shares WHERE token = 'folder'"),
                    text(app, "SELECT target FROM shares WHERE token = 'album'"),
                )
            };
            let (from, to) = (e.lib.path.join("2026/Trip"), e.lib.path.join("2026/Norway"));
            std::fs::rename(&from, &to).unwrap();
            let seen = renames(&e.lib, &[("2026/Trip", "2026/Norway")]);
            apply_paths(&e.app, &e.lib, seen).await.unwrap();
            let (dir, folder, album) = state(&e.app);
            assert_eq!(dir, "2026/Norway/Day 1");
            assert!(folder.contains(r#""dir":"2026/Norway""#), "{folder}");
            assert!(album.contains("f1:2026/Norway"), "{album}");
            // Its photos moved into a folder that has others: that one isn't shared.
            for i in 0..3 {
                let name = format!("Day 1/{i}.jpg");
                let there = e.lib.path.join(format!("2026/Other/{i}.jpg"));
                std::fs::rename(to.join(name), there).unwrap();
            }
            std::fs::remove_dir_all(&to).unwrap();
            full_scan(&e.app, &e.lib).await.unwrap();
            assert_eq!(listed(&e.app, e.lib.id).len(), 4);
            assert!(state(&e.app).1.contains(r#""dir":"2026/Norway""#));
        }
    }

    /// Only the case of a name changed: Windows still finds the old one.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_name_changed_only_in_case_shows() {
        for e in each_kind().await {
            write(&e.lib, "trip/a.jpg", b"a");
            write(&e.lib, "trip/b.jpg", b"b2");
            full_scan(&e.app, &e.lib).await.unwrap();
            let uid = uid_at(&e.app, e.lib.id, "trip/a.jpg");
            let at = |p: &str| e.lib.path.join(p);
            std::fs::rename(at("trip"), at("Trip")).unwrap();
            let seen = renames(&e.lib, &[("trip", "Trip")]);
            apply_paths(&e.app, &e.lib, seen).await.unwrap();
            assert_eq!(listed(&e.app, e.lib.id), ["Trip/a.jpg", "Trip/b.jpg"]);
            std::fs::rename(at("Trip/a.jpg"), at("Trip/A.jpg")).unwrap();
            let seen = renames(&e.lib, &[("Trip/a.jpg", "Trip/A.jpg")]);
            apply_paths(&e.app, &e.lib, seen).await.unwrap();
            assert_eq!(listed(&e.app, e.lib.id), ["Trip/A.jpg", "Trip/b.jpg"]);
            assert_eq!(uid_at(&e.app, e.lib.id, "Trip/A.jpg"), uid);
        }
    }

    /// An editor saved a photo by putting a new file in its place: its albums and heart stay.
    #[tokio::test]
    async fn a_photo_saved_over_keeps_its_albums() {
        for e in each_kind().await {
            let p = write(&e.lib, "a.jpg", b"before");
            full_scan(&e.app, &e.lib).await.unwrap();
            let uid = uid_at(&e.app, e.lib.id, "a.jpg");
            e.app
                .state
                .write(move |c| {
                    c.execute("INSERT INTO favorites VALUES (1, ?1, 0)", [&uid])?;
                    c.execute("INSERT INTO albums(id, owner_id, name, cover_uid, created_at, updated_at) VALUES (1, 1, 'A', ?1, 0, 0)", [&uid])?;
                    c.execute("INSERT INTO album_items VALUES (1, ?1, 0)", [&uid])?;
                    Ok(())
                })
                .await
                .unwrap();
            let tmp = write(&e.lib, "a.tmp", b"after the edit");
            std::fs::rename(&tmp, &p).unwrap();
            let seen = renames(&e.lib, &[("a.tmp", "a.jpg")]);
            apply_paths(&e.app, &e.lib, seen).await.unwrap();
            let now = uid_at(&e.app, e.lib.id, "a.jpg");
            for q in [
                "SELECT uid FROM favorites",
                "SELECT uid FROM album_items",
                "SELECT cover_uid FROM albums",
            ] {
                assert_eq!(text(&e.app, q), now, "{q}");
            }
        }
    }

    /// Tracked by path: another photo that lands where one was first seen, before it was moved, is
    /// a photo of its own. Also once the cache is rebuilt.
    #[tokio::test]
    async fn a_new_photo_at_a_moved_ones_old_place_is_another_photo() {
        let e = each_kind().await.pop().unwrap();
        write(&e.lib, "2026/IMG_1.jpg", b"first");
        full_scan(&e.app, &e.lib).await.unwrap();
        let first = uid_at(&e.app, e.lib.id, "2026/IMG_1.jpg");
        let at = |p: &str| e.lib.path.join(p);
        std::fs::create_dir_all(at("2026/Trip")).unwrap();
        std::fs::rename(at("2026/IMG_1.jpg"), at("2026/Trip/IMG_1.jpg")).unwrap();
        moved(&e.app, &e.lib, "2026/IMG_1.jpg", "2026/Trip/IMG_1.jpg")
            .await
            .unwrap();
        write(&e.lib, "2026/IMG_1.jpg", b"second one");
        index_one(&e.app, &e.lib, "2026/IMG_1.jpg", None)
            .await
            .unwrap();
        let second = uid_at(&e.app, e.lib.id, "2026/IMG_1.jpg");
        assert_eq!(uid_at(&e.app, e.lib.id, "2026/Trip/IMG_1.jpg"), first);
        assert_ne!(second, first);
        e.app
            .cache
            .write(|c| Ok(c.execute("DELETE FROM items", [])?))
            .await
            .unwrap();
        full_scan(&e.app, &e.lib).await.unwrap();
        assert_eq!(uid_at(&e.app, e.lib.id, "2026/Trip/IMG_1.jpg"), first);
        assert_eq!(uid_at(&e.app, e.lib.id, "2026/IMG_1.jpg"), second);
    }

    /// Tracked by path: a photo that was moved, then deleted and put back (Undo), is itself again.
    /// Another photo that turns up at its path later isn't it.
    #[tokio::test]
    async fn a_moved_photo_put_back_is_itself() {
        let e = each_kind().await.pop().unwrap();
        write(&e.lib, "2026/a.jpg", b"photo");
        full_scan(&e.app, &e.lib).await.unwrap();
        let uid = uid_at(&e.app, e.lib.id, "2026/a.jpg");
        let (from, to) = (e.lib.path.join("2026/a.jpg"), e.lib.path.join("b.jpg"));
        std::fs::rename(&from, &to).unwrap();
        moved(&e.app, &e.lib, "2026/a.jpg", "b.jpg").await.unwrap();
        let bin = e.dir.path().join("bin");
        std::fs::rename(&to, &bin).unwrap();
        remove_prefix(&e.app, e.lib.id, "b.jpg").await.unwrap();
        assert!(listed(&e.app, e.lib.id).is_empty());
        std::fs::rename(&bin, &to).unwrap();
        refresh(&e.app, &e.lib, "b.jpg").await.unwrap();
        assert_eq!(uid_at(&e.app, e.lib.id, "b.jpg"), uid);
        std::fs::remove_file(&to).unwrap();
        full_scan(&e.app, &e.lib).await.unwrap();
        sql(&e.app, "UPDATE path_ids SET gone_at = gone_at - 120000").await;
        write(&e.lib, "b.jpg", b"something else");
        full_scan(&e.app, &e.lib).await.unwrap();
        assert_ne!(uid_at(&e.app, e.lib.id, "b.jpg"), uid);
    }

    /// The watcher's news of one path: something of its name went away, or came.
    fn news(lib: &Library, rel: &str, left: bool) -> HashMap<PathBuf, Seen> {
        HashMap::from([(lib.path.join(rel), Seen { deep: true, left })])
    }

    /// A long move can be looked at when only half of its news is in: gone here, not yet new there,
    /// or the other way round. It's still the same photo, and what's kept by path goes with it.
    #[tokio::test]
    async fn a_move_seen_in_two_halves_is_one_move() {
        for e in each_kind().await {
            let (app, lib) = (&e.app, &e.lib);
            let pairs = [
                ("a/moved.jpg", "b/moved.jpg"),
                ("a/named.jpg", "a/other name.jpg"),
            ];
            for came_first in [false, true] {
                for (from, to) in pairs {
                    write(lib, from, format!("{from} {came_first}").as_bytes());
                    std::fs::create_dir_all(lib.path.join("b")).unwrap();
                    full_scan(app, lib).await.unwrap();
                    let uid = uid_at(app, lib.id, from);
                    let (lib_id, at) = (lib.id, from.to_string());
                    app.state
                        .write(move |c| {
                            c.execute("DELETE FROM file_owners", [])?;
                            Ok(c.execute(
                                "INSERT INTO file_owners(library_id, rel_path, user_id) VALUES (?1, ?2, 1)",
                                params![lib_id, at],
                            )?)
                        })
                        .await
                        .unwrap();
                    std::fs::rename(lib.path.join(from), lib.path.join(to)).unwrap();
                    let mut halves = [news(lib, from, true), news(lib, to, false)];
                    if came_first {
                        halves.reverse();
                    }
                    for half in halves {
                        apply_paths(app, lib, half).await.unwrap();
                    }
                    assert_eq!(listed(app, lib.id), [to]);
                    assert_eq!(uid_at(app, lib.id, to), uid, "{to} is another photo now");
                    assert_eq!(text(app, "SELECT rel_path FROM file_owners"), to);
                    std::fs::remove_file(lib.path.join(to)).unwrap();
                    full_scan(app, lib).await.unwrap();
                }
            }
        }
    }

    /// An editor that takes the old file away and then writes the new one: looked at in between,
    /// it's still the same photo.
    #[tokio::test]
    async fn a_photo_saved_over_in_two_halves_keeps_its_albums() {
        for e in each_kind().await {
            let (app, lib) = (&e.app, &e.lib);
            // Moved once, so its id isn't the one its path gives.
            write(lib, "a.jpg", b"before");
            full_scan(app, lib).await.unwrap();
            std::fs::rename(lib.path.join("a.jpg"), lib.path.join("b.jpg")).unwrap();
            apply_paths(app, lib, renames(lib, &[("a.jpg", "b.jpg")]))
                .await
                .unwrap();
            let uid = uid_at(app, lib.id, "b.jpg");
            app.state
                .write(move |c| Ok(c.execute("INSERT INTO favorites VALUES (1, ?1, 0)", [&uid])?))
                .await
                .unwrap();
            std::fs::remove_file(lib.path.join("b.jpg")).unwrap();
            apply_paths(app, lib, news(lib, "b.jpg", true))
                .await
                .unwrap();
            assert!(listed(app, lib.id).is_empty());
            write(lib, "b.jpg", b"after the edit");
            apply_paths(app, lib, news(lib, "b.jpg", false))
                .await
                .unwrap();
            let now = uid_at(app, lib.id, "b.jpg");
            assert_eq!(text(app, "SELECT uid FROM favorites"), now);
        }
    }

    /// Tracked by path: another photo that arrives where a deleted one was is a photo of its own.
    /// It mustn't turn up in the albums (and shared links) the deleted one was in.
    #[tokio::test]
    async fn a_new_photo_at_a_deleted_ones_place_is_another_photo() {
        let e = each_kind().await.pop().unwrap();
        let (app, lib) = (&e.app, &e.lib);
        let rel = "2026/IMG-20260101-WA0001.jpg";
        let p = write(lib, rel, b"first");
        full_scan(app, lib).await.unwrap();
        let first = uid_at(app, lib.id, rel);
        let heart = first.clone();
        app.state
            .write(move |c| Ok(c.execute("INSERT INTO favorites VALUES (1, ?1, 0)", [&heart])?))
            .await
            .unwrap();
        // Into the Trash; then another phone's backup lands one of the same name.
        let bin = e.dir.path().join("bin");
        std::fs::rename(&p, &bin).unwrap();
        remove_prefix(app, lib.id, rel).await.unwrap();
        write(lib, rel, b"the second one");
        index_new(app, lib.id, rel, None);
        // It's in the gallery first and its id on record a moment later: the cache may go only then.
        let recorded = "SELECT ifnull(max(uid), '') FROM path_ids WHERE gone_at IS NULL";
        let settled = || !listed(app, lib.id).is_empty() && !text(app, recorded).is_empty();
        assert!(until(10, settled).await);
        let second = uid_at(app, lib.id, rel);
        assert_ne!(second, first);
        assert_eq!(text(app, recorded), second);
        // A rebuilt cache tells them apart as well.
        let rebuild = |app: &Arc<App>| {
            let app = app.clone();
            async move {
                app.cache
                    .write(|c| Ok(c.execute("DELETE FROM items", [])?))
                    .await
                    .unwrap();
            }
        };
        rebuild(app).await;
        full_scan(app, lib).await.unwrap();
        assert_eq!(uid_at(app, lib.id, rel), second);
        // That one goes too, and the first comes back from the Trash: it's itself again.
        std::fs::remove_file(&p).unwrap();
        full_scan(app, lib).await.unwrap();
        std::fs::rename(&bin, &p).unwrap();
        refresh(app, lib, rel).await.unwrap();
        assert_eq!(uid_at(app, lib.id, rel), first);
        // Edited later, with the cache rebuilt since: still the same photo.
        std::fs::write(&p, b"first, turned").unwrap();
        full_scan(app, lib).await.unwrap();
        rebuild(app).await;
        full_scan(app, lib).await.unwrap();
        assert_eq!(uid_at(app, lib.id, rel), first);
    }

    /// The same when nobody had noticed yet that the old one was gone.
    #[tokio::test]
    async fn an_upload_over_a_photo_just_deleted_is_another_photo() {
        let e = each_kind().await.pop().unwrap();
        let (app, lib) = (&e.app, &e.lib);
        let p = write(lib, "a.jpg", b"first");
        full_scan(app, lib).await.unwrap();
        let first = uid_at(app, lib.id, "a.jpg");
        let heart = first.clone();
        app.state
            .write(move |c| Ok(c.execute("INSERT INTO favorites VALUES (1, ?1, 0)", [&heart])?))
            .await
            .unwrap();
        std::fs::remove_file(&p).unwrap();
        write(lib, "a.jpg", b"the second one");
        index_new(app, lib.id, "a.jpg", None);
        let other = || {
            let row = rows_at(app, lib.id, "a.jpg").unwrap().remove("a.jpg");
            row.is_some_and(|r| r.uid != first)
        };
        assert!(until(10, other).await, "it took the deleted one's id");
    }

    /// What happens in folders that are never indexed (a recycle bin, Syncthing's old versions)
    /// adds nothing, and neither do files that only look like photos.
    #[tokio::test]
    async fn events_in_skipped_folders_add_nothing() {
        for e in each_kind().await {
            write(&e.lib, "a.jpg", b"a");
            full_scan(&e.app, &e.lib).await.unwrap();
            let bin = "$RECYCLE.BIN/S-1-5/$R1.jpg";
            write(&e.lib, ".stversions/2026/old.jpg", b"old");
            write(&e.lib, "._a.jpg", b"mac");
            write(&e.lib, ".trashed-1-b.jpg", b"b");
            std::fs::create_dir_all(e.lib.path.join("$RECYCLE.BIN/S-1-5")).unwrap();
            std::fs::rename(e.lib.path.join("a.jpg"), e.lib.path.join(bin)).unwrap();
            let mut seen = renames(&e.lib, &[("a.jpg", bin)]);
            for p in [
                "$RECYCLE.BIN",
                ".stversions",
                ".stversions/2026",
                ".stversions/2026/old.jpg",
                "._a.jpg",
                ".trashed-1-b.jpg",
            ] {
                let (deep, left) = (true, false);
                seen.insert(e.lib.path.join(p), Seen { deep, left });
            }
            apply_paths(&e.app, &e.lib, seen).await.unwrap();
            assert!(listed(&e.app, e.lib.id).is_empty());
            full_scan(&e.app, &e.lib).await.unwrap();
            assert!(listed(&e.app, e.lib.id).is_empty());
        }
    }

    #[test]
    fn skip_rules() {
        assert!(skip_dir(".cloudform") && skip_dir(".stversions") && skip_dir("$RECYCLE.BIN"));
        assert!(!skip_dir("2026") && !skip_dir("Beach trip"));
        assert!(skip_file("._IMG_1.jpg") && skip_file(".trashed-17-IMG_1.jpg"));
        assert!(!skip_file("IMG_1.jpg") && !skip_file(".odd name.jpg"));
        assert!(in_skipped(".stversions/a.jpg") && in_skipped("2026/@eaDir/a/b.jpg"));
        assert!(!in_skipped("2026/a.jpg") && !in_skipped("a.jpg"));
    }
}
