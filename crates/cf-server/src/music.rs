//! Music sync for Trueform phones: an optional part of the service (Settings → Music sync).
//!
//! Music libraries are ordinary folders on the PC, kept apart from photos: the photo scanner never
//! reads them, they are never a backup destination and never in a group. Their audio files and
//! artwork (images in a folder that holds audio) are indexed here with SHA-256; phones follow the
//! index through a change feed and download with Range. Phone-side changes reach the PC only after
//! their owner confirmed them on the phone: uploads never overwrite (a replaced copy goes to the
//! Trash first), and deletes go to the Trash, by admins' phones for any file and by other accounts'
//! phones only for files their phones sent. Design: docs/plan/12-sync.md in the Trueform repository.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use axum::extract::{FromRequestParts, Path as UrlPath, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use cf_proto::*;
use notify::{RecursiveMode, Watcher};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::app::{App, random_hex};
use crate::auth::{Admin, Caller};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, Library, human_bytes, norm_rel, safe_join, sanitize_name};

type S = State<Arc<App>>;

/// The audio files Trueform plays (its scanner's list, docs/plan/03-library-scanner.md T3).
const AUDIO: &[&str] = &[
    "mp3", "flac", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wma", "wav", "aif", "aiff", "ape",
    "wv", "mpc", "tta", "dsf", "dff", "mka", "ac3", "dts", "amr", "mp2", "caf", "w64",
];
/// Artwork: these images, when they sit in a folder that holds audio.
const ART: &[&str] = &["jpg", "jpeg", "png", "webp"];
const MAX_CHUNK: u64 = 8 * 1024 * 1024;
const MAX_DELETE: usize = 200;
const MAX_CHANGES: i64 = 5000;
/// Uploads a phone abandoned are cleared after this long.
const UPLOAD_TTL_MS: i64 = 7 * 24 * 3600 * 1000;

pub struct Music {
    /// Change counter of the music index (separate from the photo listing's).
    seq: AtomicI64,
    watchers: Mutex<HashMap<i64, notify::RecommendedWatcher>>,
    /// One index walk at a time.
    walking: tokio::sync::Mutex<()>,
    hash_wake: tokio::sync::Notify,
}

impl Music {
    pub fn new(seq: i64) -> Self {
        Self {
            seq: AtomicI64::new(seq),
            watchers: Mutex::new(HashMap::new()),
            walking: tokio::sync::Mutex::new(()),
            hash_wake: tokio::sync::Notify::new(),
        }
    }

    fn next_seq(&self) -> i64 {
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }
}

fn ext(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_audio(name: &str) -> bool {
    AUDIO.contains(&ext(name).as_str())
}

pub fn is_art(name: &str) -> bool {
    ART.contains(&ext(name).as_str())
}

fn parent_of(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// Never synced: Cloudform's own folder, hidden files and folders, recycle bins.
fn skip(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
}

struct Found {
    size: u64,
    mtime: i64,
}

/// A library's syncable files by relative path: audio, and artwork in folders that hold audio.
fn walk(root: &Path) -> HashMap<String, Found> {
    let mut audio_dirs = HashSet::new();
    let mut art = vec![];
    let mut out = HashMap::new();
    let entries = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !skip(&e.file_name().to_string_lossy()));
    for e in entries.filter_map(|e| e.ok()) {
        if !e.file_type().is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy();
        let (audio, image) = (is_audio(&name), is_art(&name));
        if !audio && !image {
            continue;
        }
        let (Some(rel), Ok(md)) = (library::rel_of(root, e.path()), e.metadata()) else {
            continue;
        };
        let f = Found {
            size: md.len(),
            mtime: crate::fsutil::mtime_ms(&md),
        };
        let dir = parent_of(&rel).to_string();
        if audio {
            audio_dirs.insert(dir);
            out.insert(rel, f);
        } else {
            art.push((dir, rel, f));
        }
    }
    for (dir, rel, f) in art {
        if audio_dirs.contains(&dir) {
            out.insert(rel, f);
        }
    }
    out
}

fn sha256_file(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// A file's SHA-256 with the size and date it had while read; None when it changed meanwhile.
fn hash_stable(p: &Path) -> std::io::Result<Option<(String, u64, i64)>> {
    let before = std::fs::metadata(p)?;
    let sha = sha256_file(p)?;
    let after = std::fs::metadata(p)?;
    let (size, mtime) = (after.len(), crate::fsutil::mtime_ms(&after));
    if size != before.len() || mtime != crate::fsutil::mtime_ms(&before) {
        return Ok(None);
    }
    Ok(Some((sha, size, mtime)))
}

/// A file left a library: phones that had it learn so (a row they saw stays as a tombstone).
fn forget(c: &Connection, app: &App, lib_id: i64, rel: &str) -> Result<()> {
    c.execute(
        "UPDATE music SET deleted = 1, seq = ?3 WHERE library_id = ?1 AND path = ?2 AND seq > 0 AND deleted = 0",
        params![lib_id, rel, app.music.next_seq()],
    )?;
    c.execute(
        "DELETE FROM music WHERE library_id = ?1 AND path = ?2 AND seq = 0",
        params![lib_id, rel],
    )?;
    Ok(())
}

/// A file Cloudform itself just placed, with its checksum known: published at once.
fn publish(
    c: &Connection,
    app: &App,
    lib_id: i64,
    rel: &str,
    size: u64,
    mtime: i64,
    sha: &str,
) -> Result<()> {
    c.execute(
        "INSERT INTO music(library_id, path, size, mtime, sha256, seq, deleted, hash_error) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0)
         ON CONFLICT(library_id, path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime,
           sha256 = excluded.sha256, seq = excluded.seq, deleted = 0, hash_error = 0",
        params![lib_id, rel, size as i64, mtime, sha, app.music.next_seq()],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Indexing
// ---------------------------------------------------------------------------

/// At startup: the checksum worker (idle while sync is off), and while sync is on, a watcher and a
/// first walk for every music library.
pub fn start(app: &Arc<App>) {
    tokio::spawn(hash_loop(app.clone()));
    if app.settings().music_sync {
        switched(app, true);
    }
}

/// Settings → Music sync was turned on or off.
pub fn switched(app: &Arc<App>, on: bool) {
    let app = app.clone();
    tokio::spawn(async move {
        let Ok(libs) = app.state.read(library::music).await else {
            return;
        };
        for lib in libs {
            if on {
                watch(&app, &lib);
                if let Err(e) = index(&app, &lib).await {
                    tracing::warn!("music: indexing {} failed: {e:#}", lib.name);
                }
            } else {
                unwatch(&app, lib.id);
            }
        }
    });
}

/// Watches a music library and walks it again a few seconds after it changes.
pub fn watch(app: &Arc<App>, lib: &Library) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let mut w = match notify::recommended_watcher(move |_: notify::Result<notify::Event>| {
        let _ = tx.send(());
    }) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!("music: can't watch {}: {e}", lib.path.display());
            return;
        }
    };
    if let Err(e) = w.watch(&lib.path, RecursiveMode::Recursive) {
        tracing::warn!(
            "music: can't watch {} ({e}); the nightly rescan picks changes up",
            lib.path.display()
        );
        return;
    }
    app.music
        .watchers
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(lib.id, w);
    let (app, lib_id) = (app.clone(), lib.id);
    tokio::spawn(async move {
        while rx.recv().await.is_some() {
            // A copied album arrives as many events: wait for a quiet moment.
            loop {
                match tokio::time::timeout(Duration::from_secs(3), rx.recv()).await {
                    Ok(Some(())) => continue,
                    Ok(None) => return,
                    Err(_) => break,
                }
            }
            let Ok(Some(lib)) = app.state.read(move |c| library::load(c, lib_id)).await else {
                return;
            };
            if let Err(e) = index(&app, &lib).await {
                tracing::warn!("music: indexing {} failed: {e:#}", lib.name);
            }
        }
    });
}

pub fn unwatch(app: &App, lib_id: i64) {
    app.music
        .watchers
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&lib_id);
}

/// Brings a library's index in line with its folder. Skipped while the drive is missing, so an
/// unplugged drive never empties the phones.
pub async fn index(app: &Arc<App>, lib: &Library) -> Result<()> {
    if !lib.music() || !app.settings().music_sync {
        return Ok(());
    }
    let _one = app.music.walking.lock().await;
    if !lib.online() {
        tracing::warn!("music: skipping {}: drive not available", lib.name);
        return Ok(());
    }
    let root = lib.path.clone();
    let found = tokio::task::spawn_blocking(move || walk(&root)).await?;
    let (lib_id, app2) = (lib.id, app.clone());
    let changed = app
        .cache
        .write(move |c| {
            // size, mtime, published, deleted
            let known: HashMap<String, (u64, i64, bool, bool)> = {
                let mut st = c.prepare(
                    "SELECT path, size, mtime, seq > 0, deleted FROM music WHERE library_id = ?1",
                )?;
                let rows = st.query_map([lib_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        (r.get::<_, i64>(1)? as u64, r.get(2)?, r.get(3)?, r.get(4)?),
                    ))
                })?;
                rows.collect::<Result<_, _>>()?
            };
            let tx = c.transaction()?;
            // Files that couldn't be read last time get another chance.
            tx.execute(
                "UPDATE music SET hash_error = 0 WHERE library_id = ?1 AND hash_error = 1",
                [lib_id],
            )?;
            let mut n = 0u64;
            for (path, f) in &found {
                match known.get(path) {
                    Some(&(size, mtime, _, false)) if size == f.size && mtime == f.mtime => {}
                    Some(_) => {
                        tx.execute(
                            "UPDATE music SET size = ?3, mtime = ?4, sha256 = NULL, deleted = 0 WHERE library_id = ?1 AND path = ?2",
                            params![lib_id, path, f.size as i64, f.mtime],
                        )?;
                        n += 1;
                    }
                    None => {
                        tx.execute(
                            "INSERT INTO music(library_id, path, size, mtime) VALUES (?1, ?2, ?3, ?4)",
                            params![lib_id, path, f.size as i64, f.mtime],
                        )?;
                        n += 1;
                    }
                }
            }
            for (path, &(_, _, _, deleted)) in &known {
                if !deleted && !found.contains_key(path) {
                    forget(&tx, &app2, lib_id, path)?;
                    n += 1;
                }
            }
            tx.commit()?;
            Ok(n)
        })
        .await?;
    if changed > 0 {
        tracing::info!("music: {} changed in {}", changed, lib.name);
        app.music.hash_wake.notify_one();
    }
    Ok(())
}

/// Reads the checksum of every new or changed file; each one joins the change feed when done.
async fn hash_loop(app: Arc<App>) {
    loop {
        let work: Vec<(i64, String)> = if app.settings().music_sync {
            app.cache
                .read(|c| {
                    let mut st = c.prepare(
                        "SELECT library_id, path FROM music WHERE sha256 IS NULL AND deleted = 0 AND hash_error = 0 LIMIT 200",
                    )?;
                    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                    Ok(rows.collect::<Result<Vec<_>, _>>()?)
                })
                .await
                .unwrap_or_default()
        } else {
            vec![]
        };
        if work.is_empty() {
            tokio::select! {
                _ = app.music.hash_wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(600)) => {}
                _ = app.shutdown.cancelled() => return,
            }
            continue;
        }
        let libs: HashMap<i64, Library> = app
            .state
            .read(library::music)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|l| (l.id, l))
            .collect();
        for (lib_id, rel) in work {
            if app.shutdown.is_cancelled() {
                return;
            }
            let path = libs
                .get(&lib_id)
                .and_then(|l| safe_join(&l.path, &rel).ok());
            let r = match path {
                Some(p) => tokio::task::spawn_blocking(move || hash_stable(&p))
                    .await
                    .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string()))),
                None => Err(std::io::Error::other("library gone")),
            };
            let app2 = app.clone();
            let _ = app
                .cache
                .write(move |c| {
                    match r {
                        Ok(Some((sha, size, mtime))) => {
                            c.execute(
                                "UPDATE music SET sha256 = ?3, size = ?4, mtime = ?5, seq = ?6
                                 WHERE library_id = ?1 AND path = ?2 AND sha256 IS NULL AND deleted = 0",
                                params![lib_id, rel, sha, size as i64, mtime, app2.music.next_seq()],
                            )?;
                        }
                        // Changed while being read: read again on the next round.
                        Ok(None) => {}
                        // Unreadable or gone: left alone until the next walk.
                        Err(e) => {
                            tracing::info!("music: can't read {rel}: {e}");
                            c.execute(
                                "UPDATE music SET hash_error = 1 WHERE library_id = ?1 AND path = ?2",
                                params![lib_id, rel],
                            )?;
                        }
                    }
                    Ok(())
                })
                .await;
        }
    }
}

/// A file put back from the Trash (a phone's Undo, say): published at once, so the phone gets it on its very next run
/// instead of after the watcher's walk and the checksum worker.
pub async fn restored(app: &Arc<App>, lib: &Library, rel: &str) {
    if !lib.music() || !app.settings().music_sync {
        return;
    }
    let Ok(p) = safe_join(&lib.path, rel) else {
        return;
    };
    if p.is_dir() {
        if let Err(e) = index(app, lib).await {
            tracing::warn!("music: indexing {} failed: {e:#}", lib.name);
        }
        return;
    }
    let name = rel.rsplit('/').next().unwrap_or_default();
    if !is_audio(name) && !is_art(name) {
        return;
    }
    let Ok(Ok(Some((sha, size, mtime)))) =
        tokio::task::spawn_blocking(move || hash_stable(&p)).await
    else {
        return;
    };
    let (app2, lib_id, rel) = (app.clone(), lib.id, rel.to_string());
    if let Err(e) = app
        .cache
        .write(move |c| publish(c, &app2, lib_id, &rel, size, mtime, &sha))
        .await
    {
        tracing::warn!("music: publishing a restored file failed: {e:#}");
    }
}

/// Hourly: uploads a phone abandoned a week ago, and their partial files.
pub async fn gc(app: &Arc<App>) -> Result<()> {
    let cutoff = now_ms() - UPLOAD_TTL_MS;
    let stale: Vec<(String, i64)> = app
        .state
        .write(move |c| {
            let rows: Vec<(String, i64)> = {
                let mut st =
                    c.prepare("SELECT id, library_id FROM music_uploads WHERE created_at < ?1")?;
                let rows = st.query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            c.execute("DELETE FROM music_uploads WHERE created_at < ?1", [cutoff])?;
            Ok(rows)
        })
        .await?;
    if stale.is_empty() {
        return Ok(());
    }
    let libs = app.state.read(library::music).await?;
    for (id, lib_id) in stale {
        if let Some(l) = libs.iter().find(|l| l.id == lib_id) {
            let _ = std::fs::remove_file(tmp_path(l, &id));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/music/libraries", get(libraries))
        .route("/music/folders", get(folders))
        .route("/music/changes", get(changes))
        .route("/music/file", get(file))
        .route("/music/uploads", post(upload_start))
        .route("/music/uploads/{id}", put(upload_chunk))
        .route("/music/uploads/{id}/commit", post(upload_commit))
        .route("/music/delete", post(delete))
        .route("/music/status", put(status))
        .route("/admin/music", get(admin))
        .route("/admin/music/libraries/{id}/accounts", put(set_accounts))
}

fn off() -> AppError {
    AppError::new(
        StatusCode::NOT_FOUND,
        codes::MUSIC_SYNC_OFF,
        "Music sync is turned off on the PC. Turn it on in Cloudform: Settings → Music sync.",
    )
}

/// A Trueform phone, while music sync is on.
pub struct Phone(pub Caller);

impl FromRequestParts<Arc<App>> for Phone {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, AppError> {
        let c = Caller::from_request_parts(parts, app).await?;
        if !c.trueform {
            return Err(AppError::forbidden("Only Trueform phones sync music."));
        }
        if !app.settings().music_sync {
            return Err(off());
        }
        Ok(Phone(c))
    }
}

async fn music_lib(app: &Arc<App>, caller: &Caller, id: i64) -> ApiResult<Library> {
    match app.state.read(move |c| library::load(c, id)).await? {
        Some(l) if l.music() && caller.can_see(l.id) => Ok(l),
        _ => Err(AppError::not_found("No such music library.")),
    }
}

fn offline(lib: &Library) -> AppError {
    AppError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        codes::LIBRARY_OFFLINE,
        format!("The drive for \"{}\" isn't connected to the PC.", lib.name),
    )
}

/// The library can take `need` more bytes now: writable, online, above the free-space floor.
fn check_room(app: &App, lib: &Library, need: u64) -> ApiResult<()> {
    if !lib.writable {
        return Err(AppError::read_only());
    }
    if !lib.online() {
        return Err(offline(lib));
    }
    let floor = app.settings().backup.free_space_floor_gb as u64 * 1_000_000_000;
    if let Some(free) = library::free_space(&lib.path)
        && free < floor.saturating_add(need)
    {
        return Err(AppError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            codes::DISK_FULL,
            format!(
                "The drive for \"{}\" is nearly full ({} free). Free some space on the PC.",
                lib.name,
                human_bytes(free)
            ),
        ));
    }
    Ok(())
}

/// A path a phone sends: relative, every name valid on Windows, a kind of file sync carries.
fn phone_rel(rel: &str) -> ApiResult<String> {
    let rel = norm_rel(rel);
    if rel.is_empty() {
        return Err(AppError::bad("Give the file's path."));
    }
    for seg in rel.split('/') {
        if seg == ".." || seg.starts_with('.') || sanitize_name(seg) != seg {
            return Err(AppError::new(
                StatusCode::BAD_REQUEST,
                codes::BAD_NAME,
                format!("\"{seg}\" can't be a name on Windows. Rename it on the phone."),
            ));
        }
    }
    let name = rel.rsplit('/').next().unwrap_or_default();
    if !is_audio(name) && !is_art(name) {
        return Err(AppError::bad("Only music files and artwork sync."));
    }
    Ok(rel)
}

/// Checksums are 64 lowercase hex digits.
fn sha_arg(s: &str) -> ApiResult<String> {
    let s = s.trim().to_ascii_lowercase();
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::bad("That isn't a SHA-256 checksum."));
    }
    Ok(s)
}

/// Whether this account may delete or replace a file on the PC: an admin any file, another account
/// what its phones sent (Cloudform's rule for photos).
async fn may_delete(app: &Arc<App>, caller: &Caller, lib_id: i64, rel: &str) -> ApiResult<bool> {
    Ok(caller.user.is_admin
        || crate::files::added_by(app, lib_id, caller.user.id, rel)
            .await?
            .contains(rel))
}

fn not_yours() -> AppError {
    AppError::forbidden(
        "Another account added this file, so only an admin can replace it on the PC.",
    )
}

/// The SHA-256 of a library file as it is now: from the index while its size and date still match,
/// else read again.
async fn current_sha(app: &Arc<App>, lib: &Library, rel: &str) -> ApiResult<String> {
    let p = safe_join(&lib.path, rel)?;
    let md = std::fs::metadata(&p)?;
    let (size, mtime) = (md.len() as i64, crate::fsutil::mtime_ms(&md));
    let (lib_id, rel2) = (lib.id, rel.to_string());
    let known: Option<String> = app
        .cache
        .read(move |c| {
            Ok(c.query_row(
                "SELECT sha256 FROM music WHERE library_id = ?1 AND path = ?2 AND size = ?3 AND mtime = ?4
                   AND deleted = 0 AND sha256 IS NOT NULL",
                params![lib_id, rel2, size, mtime],
                |r| r.get(0),
            )
            .optional()?)
        })
        .await?;
    if let Some(h) = known {
        return Ok(h);
    }
    let read = tokio::task::spawn_blocking(move || hash_stable(&p))
        .await
        .map_err(|e| AppError::internal(e.to_string()))??;
    read.map(|(h, _, _)| h).ok_or_else(|| {
        AppError::conflict("That file is changing on the PC right now. Try again in a moment.")
    })
}

/// Files with their checksum known, their size, and files still being read, per library.
async fn stats(app: &Arc<App>) -> ApiResult<HashMap<i64, (u64, u64, u64)>> {
    Ok(app
        .cache
        .read(|c| {
            let mut st = c.prepare(
                "SELECT library_id, SUM(sha256 IS NOT NULL), SUM(CASE WHEN sha256 IS NOT NULL THEN size ELSE 0 END),
                        SUM(sha256 IS NULL) FROM music WHERE deleted = 0 GROUP BY library_id",
            )?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    (
                        r.get::<_, i64>(1)? as u64,
                        r.get::<_, i64>(2)? as u64,
                        r.get::<_, i64>(3)? as u64,
                    ),
                ))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?)
}

async fn libraries(State(app): S, Phone(caller): Phone) -> ApiResult<Json<MusicLibraries>> {
    let libs: Vec<Library> = app
        .state
        .read(library::music)
        .await?
        .into_iter()
        .filter(|l| caller.can_see(l.id))
        .collect();
    let stats = stats(&app).await?;
    Ok(Json(MusicLibraries {
        server_name: app.settings().server_name,
        cache_id: app.cache_id.clone(),
        alt_urls: crate::net::alt_urls(&app),
        libraries: libs
            .iter()
            .map(|l| {
                let (files, bytes, indexing) = stats.get(&l.id).copied().unwrap_or_default();
                MusicLibrary {
                    id: l.id,
                    name: l.name.clone(),
                    online: l.online(),
                    writable: l.writable,
                    files,
                    bytes,
                    indexing,
                }
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
struct LibQ {
    library: i64,
}

async fn folders(
    State(app): S,
    Phone(caller): Phone,
    Query(q): Query<LibQ>,
) -> ApiResult<Json<Vec<MusicFolder>>> {
    let lib = music_lib(&app, &caller, q.library).await?;
    let lib_id = lib.id;
    let rows: Vec<(String, u64)> = app
        .cache
        .read(move |c| {
            let mut st = c.prepare(
                "SELECT path, size FROM music WHERE library_id = ?1 AND deleted = 0 AND sha256 IS NOT NULL",
            )?;
            let rows = st.query_map([lib_id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut dirs: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
    for (path, size) in rows {
        let d = dirs.entry(parent_of(&path).to_string()).or_default();
        d.0 += 1;
        d.1 += size;
    }
    Ok(Json(
        dirs.into_iter()
            .map(|(dir, (files, bytes))| MusicFolder { dir, files, bytes })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct ChangesQ {
    library: i64,
    #[serde(default)]
    cache_id: String,
    #[serde(default)]
    since: i64,
    limit: Option<i64>,
}

async fn changes(
    State(app): S,
    Phone(caller): Phone,
    Query(q): Query<ChangesQ>,
) -> ApiResult<Json<MusicChanges>> {
    let lib = music_lib(&app, &caller, q.library).await?;
    let reset = q.cache_id != app.cache_id;
    let since = if reset { 0 } else { q.since.max(0) };
    let limit = q.limit.unwrap_or(MAX_CHANGES).clamp(1, MAX_CHANGES);
    let lib_id = lib.id;
    let mut rows: Vec<(MusicEntry, i64)> = app
        .cache
        .read(move |c| {
            // From scratch, files already gone don't matter.
            let mut st = c.prepare(
                "SELECT path, size, mtime, COALESCE(sha256, ''), deleted, seq FROM music
                 WHERE library_id = ?1 AND seq > ?2 AND (sha256 IS NOT NULL OR deleted = 1) AND (deleted = 0 OR ?2 > 0)
                 ORDER BY seq LIMIT ?3",
            )?;
            let rows = st.query_map(params![lib_id, since, limit + 1], |r| {
                Ok((
                    MusicEntry {
                        path: r.get(0)?,
                        size: r.get::<_, i64>(1)? as u64,
                        mtime: r.get(2)?,
                        sha256: r.get(3)?,
                        deleted: r.get(4)?,
                        deletable: false,
                    },
                    r.get(5)?,
                ))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    // What this account may delete or replace there: everything for an admin, else what its phones
    // sent (music libraries hold no photo backups, so `file_owners` alone is `files::added_by`).
    let owned: Option<HashSet<String>> = if caller.user.is_admin {
        None
    } else {
        let user = caller.user.id;
        Some(
            app.state
                .read(move |c| {
                    let mut st = c.prepare(
                        "SELECT rel_path FROM file_owners WHERE library_id = ?1 AND user_id = ?2",
                    )?;
                    let rows = st.query_map(params![lib_id, user], |r| r.get::<_, String>(0))?;
                    Ok(rows.collect::<Result<_, _>>()?)
                })
                .await?,
        )
    };
    for (e, _) in rows.iter_mut() {
        e.deletable = !e.deleted && owned.as_ref().is_none_or(|o| o.contains(&e.path));
    }
    Ok(Json(MusicChanges {
        cache_id: app.cache_id.clone(),
        reset,
        cursor: rows.last().map(|r| r.1).unwrap_or(since),
        more,
        entries: rows.into_iter().map(|r| r.0).collect(),
    }))
}

#[derive(Deserialize)]
struct FileQ {
    library: i64,
    path: String,
}

async fn file(
    State(app): S,
    Phone(caller): Phone,
    Query(q): Query<FileQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let lib = music_lib(&app, &caller, q.library).await?;
    if !lib.online() {
        return Err(offline(&lib));
    }
    // Only what the index lists: nothing else in the folder is reachable.
    let (rel, lib_id) = (norm_rel(&q.path), lib.id);
    let r2 = rel.clone();
    let listed: bool = app
        .cache
        .read(move |c| {
            Ok(c.query_row(
                "SELECT 1 FROM music WHERE library_id = ?1 AND path = ?2 AND deleted = 0",
                params![lib_id, r2],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
        })
        .await?;
    let p = safe_join(&lib.path, &rel)?;
    if !listed || !p.is_file() {
        return Err(AppError::not_found(
            "That file isn't in the library any more.",
        ));
    }
    let name = rel.rsplit('/').next().unwrap_or("file").to_string();
    Ok(crate::media::serve_original(&p, &headers, true, &name).await)
}

struct Upload {
    id: String,
    library: i64,
    path: String,
    size: u64,
    sha256: String,
    replaces: Option<String>,
}

fn tmp_path(lib: &Library, id: &str) -> PathBuf {
    lib.tmp_dir().join(format!("music-{id}.part"))
}

async fn own_upload(app: &Arc<App>, caller: &Caller, id: &str) -> ApiResult<Upload> {
    let (id, device) = (id.to_string(), caller.device_id.unwrap_or_default());
    app.state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT id, library_id, path, size, sha256, replaces FROM music_uploads WHERE id = ?1 AND device_id = ?2",
                params![id, device],
                |r| {
                    Ok(Upload {
                        id: r.get(0)?,
                        library: r.get(1)?,
                        path: r.get(2)?,
                        size: r.get::<_, i64>(3)? as u64,
                        sha256: r.get(4)?,
                        replaces: r.get(5)?,
                    })
                },
            )
            .optional()?)
        })
        .await?
        .ok_or_else(|| AppError::not_found("Unknown upload. Start again."))
}

fn exists(sha: &str) -> AppError {
    AppError::new(
        StatusCode::CONFLICT,
        codes::EXISTS,
        "A different file is already at that place on the PC.",
    )
    .with_detail(serde_json::json!({ "sha256": sha }))
}

async fn upload_start(
    State(app): S,
    Phone(caller): Phone,
    Json(r): Json<MusicUploadStart>,
) -> ApiResult<Json<UploadState>> {
    let lib = music_lib(&app, &caller, r.library).await?;
    let rel = phone_rel(&r.path)?;
    let sha = sha_arg(&r.sha256)?;
    let replaces = r.replaces.as_deref().map(sha_arg).transpose()?;
    check_room(&app, &lib, r.size)?;
    if safe_join(&lib.path, &rel)?.exists() {
        let have = current_sha(&app, &lib, &rel).await?;
        // The same file already there (409 with its own checksum: nothing to send), or another one
        // that this upload doesn't name as the one it replaces.
        if have == sha || replaces.as_deref() != Some(have.as_str()) {
            return Err(exists(&have));
        }
        // Replacing sends the PC's copy to the Trash: the delete rule applies.
        if !may_delete(&app, &caller, lib.id, &rel).await? {
            return Err(not_yours());
        }
    }
    let device = caller.device_id.unwrap_or_default();
    let user = caller.user.id;
    let (lib_id, rel2, sha2, size) = (lib.id, rel.clone(), sha.clone(), r.size);
    let id: String = app
        .state
        .write(move |c| {
            // Sending the same file again resumes where it stopped.
            let have: Option<String> = c
                .query_row(
                    "SELECT id FROM music_uploads WHERE device_id = ?1 AND library_id = ?2 AND path = ?3 AND sha256 = ?4 AND size = ?5",
                    params![device, lib_id, rel2, sha2, size as i64],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = have {
                c.execute(
                    "UPDATE music_uploads SET replaces = ?2 WHERE id = ?1",
                    params![id, replaces],
                )?;
                return Ok(id);
            }
            let id = random_hex(16);
            c.execute(
                "INSERT INTO music_uploads(id, device_id, user_id, library_id, path, size, sha256, replaces, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, device, user, lib_id, rel2, size as i64, sha2, replaces, now_ms()],
            )?;
            Ok(id)
        })
        .await?;
    let offset = std::fs::metadata(tmp_path(&lib, &id))
        .map(|m| m.len())
        .unwrap_or(0)
        .min(r.size);
    Ok(Json(UploadState {
        upload_id: id,
        offset,
        chunk_size: MAX_CHUNK,
    }))
}

#[derive(Deserialize)]
struct OffsetQ {
    offset: u64,
}

async fn upload_chunk(
    State(app): S,
    Phone(caller): Phone,
    UrlPath(id): UrlPath<String>,
    Query(q): Query<OffsetQ>,
    body: bytes::Bytes,
) -> ApiResult<Json<UploadState>> {
    let u = own_upload(&app, &caller, &id).await?;
    if body.len() as u64 > MAX_CHUNK {
        return Err(AppError::bad("Chunks can be at most 8 MiB."));
    }
    let lib = music_lib(&app, &caller, u.library).await?;
    check_room(&app, &lib, body.len() as u64)?;
    let (path, size, offset) = (tmp_path(&lib, &u.id), u.size, q.offset);
    let end = tokio::task::spawn_blocking(move || -> ApiResult<u64> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let len = f.metadata()?.len();
        if offset > len {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                codes::OFFSET_MISMATCH,
                "Resume from the server's offset.",
            )
            .with_detail(serde_json::json!({ "offset": len })));
        }
        if offset + body.len() as u64 > size {
            return Err(AppError::bad("More data than the file size."));
        }
        if offset < len {
            // A chunk sent again after a lost reply: rewrite from there.
            f.set_len(offset)?;
        }
        f.seek(SeekFrom::Start(offset))?;
        f.write_all(&body)?;
        Ok(offset + body.len() as u64)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    Ok(Json(UploadState {
        upload_id: u.id,
        offset: end,
        chunk_size: MAX_CHUNK,
    }))
}

async fn drop_upload(app: &Arc<App>, lib: &Library, id: &str) -> ApiResult<()> {
    let _ = std::fs::remove_file(tmp_path(lib, id));
    let id = id.to_string();
    app.state
        .write(move |c| Ok(c.execute("DELETE FROM music_uploads WHERE id = ?1", [id])?))
        .await?;
    Ok(())
}

async fn upload_commit(
    State(app): S,
    Phone(caller): Phone,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<MusicCommitResult>> {
    let u = own_upload(&app, &caller, &id).await?;
    let lib = music_lib(&app, &caller, u.library).await?;
    check_room(&app, &lib, 0)?;
    let (tmp, size) = (tmp_path(&lib, &u.id), u.size);
    let got = tokio::task::spawn_blocking(move || -> std::io::Result<Option<String>> {
        if std::fs::metadata(&tmp)?.len() != size {
            return Ok(None);
        }
        sha256_file(&tmp).map(Some)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    match got {
        Ok(Some(h)) if h == u.sha256 => {}
        Ok(Some(_)) => {
            drop_upload(&app, &lib, &u.id).await?;
            return Err(AppError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                codes::HASH_MISMATCH,
                "The file arrived damaged. Send it again from the start.",
            ));
        }
        _ => return Err(AppError::bad("The file hasn't fully arrived yet.")),
    }
    let target = safe_join(&lib.path, &u.path)?;
    let mut replaced_trash_id = None;
    if target.exists() {
        let have = current_sha(&app, &lib, &u.path).await?;
        if have == u.sha256 {
            drop_upload(&app, &lib, &u.id).await?;
            return Ok(Json(MusicCommitResult {
                library: lib.id,
                path: u.path,
                sha256: have,
                replaced_trash_id: None,
            }));
        }
        if u.replaces.as_deref() != Some(have.as_str()) {
            return Err(exists(&have));
        }
        if !may_delete(&app, &caller, lib.id, &u.path).await? {
            return Err(not_yours());
        }
        replaced_trash_id = crate::files::trash_one(&app, &lib, &u.path, caller.user.id).await?;
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::fsutil::rename_no_replace(&tmp_path(&lib, &u.id), &target)
        .map_err(|e| AppError::internal(format!("place {}: {e}", target.display())))?;
    let md = std::fs::metadata(&target)?;
    let (app2, lib_id, user, rel, sha) = (
        app.clone(),
        lib.id,
        caller.user.id,
        u.path.clone(),
        u.sha256.clone(),
    );
    let (fsize, mtime) = (md.len(), crate::fsutil::mtime_ms(&md));
    let id2 = u.id.clone();
    app.state
        .write(move |c| {
            // Theirs from now on: an account may delete what its phones sent.
            c.execute(
                "INSERT OR REPLACE INTO file_owners(library_id, rel_path, user_id) VALUES (?1, ?2, ?3)",
                params![lib_id, rel, user],
            )?;
            c.execute("DELETE FROM music_uploads WHERE id = ?1", [id2])?;
            Ok(())
        })
        .await?;
    let rel = u.path.clone();
    app.cache
        .write(move |c| publish(c, &app2, lib_id, &rel, fsize, mtime, &sha))
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "music_upload",
        format!("{}: {}", lib.name, u.path),
    )
    .await;
    Ok(Json(MusicCommitResult {
        library: lib.id,
        path: u.path,
        sha256: u.sha256,
        replaced_trash_id,
    }))
}

fn refused(out: &mut MusicDeleteResult, path: &str, reason: &str) {
    out.refused.push(MusicRefused {
        path: path.to_string(),
        reason: reason.into(),
    });
}

async fn delete(
    State(app): S,
    Phone(caller): Phone,
    Json(r): Json<MusicDeleteRequest>,
) -> ApiResult<Json<MusicDeleteResult>> {
    let lib = music_lib(&app, &caller, r.library).await?;
    if r.items.is_empty() || r.items.len() > MAX_DELETE {
        return Err(AppError::bad(format!(
            "Send between 1 and {MAX_DELETE} files."
        )));
    }
    if !r.dry_run {
        check_room(&app, &lib, 0)?;
    } else if !lib.online() {
        return Err(offline(&lib));
    }
    let mut out = MusicDeleteResult::default();
    for it in &r.items {
        let rel = norm_rel(&it.path);
        let p = safe_join(&lib.path, &rel)?;
        if rel.is_empty() || !p.is_file() {
            refused(&mut out, &rel, "gone");
            continue;
        }
        if !may_delete(&app, &caller, lib.id, &rel).await? {
            refused(&mut out, &rel, "not_yours");
            continue;
        }
        if !current_sha(&app, &lib, &rel)
            .await?
            .eq_ignore_ascii_case(it.sha256.trim())
        {
            refused(&mut out, &rel, "changed");
            continue;
        }
        if r.dry_run {
            out.trashed.push(MusicTrashed {
                path: rel,
                trash_id: 0,
            });
            continue;
        }
        if let Some(id) = crate::files::trash_one(&app, &lib, &rel, caller.user.id).await? {
            let (app2, lib_id, r2) = (app.clone(), lib.id, rel.clone());
            app.cache
                .write(move |c| forget(c, &app2, lib_id, &r2))
                .await?;
            out.trashed.push(MusicTrashed {
                path: rel,
                trash_id: id,
            });
        }
    }
    if !r.dry_run && !out.trashed.is_empty() {
        let device = caller.device_id.unwrap_or_default();
        let phone: String = app
            .state
            .read(move |c| {
                Ok(
                    c.query_row("SELECT name FROM devices WHERE id = ?1", [device], |r| {
                        r.get(0)
                    })
                    .optional()?
                    .unwrap_or_else(|| "A phone".to_string()),
                )
            })
            .await?;
        let mut dirs: Vec<&str> = out.trashed.iter().map(|t| parent_of(&t.path)).collect();
        dirs.dedup();
        let shown = dirs
            .iter()
            .take(3)
            .map(|d| if d.is_empty() { lib.name.as_str() } else { d })
            .collect::<Vec<_>>()
            .join(", ");
        let more = if dirs.len() > 3 {
            format!(" and {} more folders", dirs.len() - 3)
        } else {
            String::new()
        };
        let n = out.trashed.len();
        app.raise_alert(
            &format!("music-delete:{}", random_hex(6)),
            None,
            Level::Warn,
            "Music moved to the Trash",
            &format!(
                "{phone} moved {n} file{} from {} to the Trash: {shown}{more}. Restore them under Trash within {} days.",
                if n == 1 { "" } else { "s" },
                lib.name,
                app.settings().trash_retention_days
            ),
        )
        .await;
        app.audit(
            Some(caller.user.id),
            caller.client.ip,
            "music_delete",
            format!("{}: {n} file(s)", lib.name),
        )
        .await;
    }
    Ok(Json(out))
}

async fn status(
    State(app): S,
    Phone(caller): Phone,
    Json(mut s): Json<MusicStatus>,
) -> ApiResult<StatusCode> {
    s.reported_at = now_ms();
    let json = serde_json::to_string(&s).map_err(|e| AppError::internal(e.to_string()))?;
    let id = caller.device_id.unwrap_or_default();
    app.state
        .write(move |c| {
            Ok(c.execute(
                "UPDATE devices SET music_status = ?2 WHERE id = ?1",
                params![id, json],
            )?)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn admin(State(app): S, Admin(_c): Admin) -> ApiResult<Json<MusicAdmin>> {
    let libs = app.state.read(library::music).await?;
    let stats = stats(&app).await?;
    let (grants, phones, accounts) = app
        .state
        .read(|c| {
            let grants: Vec<(i64, i64)> = {
                let mut st = c.prepare(
                    "SELECT g.library_id, g.user_id FROM library_grants g JOIN users u ON u.id = g.user_id WHERE u.is_admin = 0",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            let phones: Vec<MusicPhone> = {
                let mut st = c.prepare(
                    "SELECT d.id, d.name, u.display_name, d.last_seen_at, d.revoked_at, d.music_status
                     FROM devices d JOIN users u ON u.id = d.user_id WHERE d.app = 'trueform'
                     ORDER BY d.revoked_at IS NOT NULL, d.last_seen_at DESC",
                )?;
                let rows = st.query_map([], |r| {
                    Ok(MusicPhone {
                        device_id: r.get(0)?,
                        name: r.get(1)?,
                        owner: r.get(2)?,
                        last_seen_at: r.get(3)?,
                        revoked: r.get::<_, Option<i64>>(4)?.is_some(),
                        status: r
                            .get::<_, Option<String>>(5)?
                            .and_then(|s| serde_json::from_str(&s).ok()),
                    })
                })?;
                rows.collect::<Result<_, _>>()?
            };
            let accounts: Vec<MusicAccount> = {
                let mut st = c.prepare(
                    "SELECT id, display_name FROM users WHERE is_admin = 0 AND disabled = 0 ORDER BY display_name",
                )?;
                let rows = st.query_map([], |r| {
                    Ok(MusicAccount {
                        id: r.get(0)?,
                        name: r.get(1)?,
                    })
                })?;
                rows.collect::<Result<_, _>>()?
            };
            Ok((grants, phones, accounts))
        })
        .await?;
    Ok(Json(MusicAdmin {
        enabled: app.settings().music_sync,
        libraries: libs
            .iter()
            .map(|l| {
                let (files, bytes, indexing) = stats.get(&l.id).copied().unwrap_or_default();
                MusicLibraryAdmin {
                    id: l.id,
                    name: l.name.clone(),
                    path: l.path.display().to_string(),
                    writable: l.writable,
                    online: l.online(),
                    files,
                    bytes,
                    indexing,
                    account_ids: grants.iter().filter(|g| g.0 == l.id).map(|g| g.1).collect(),
                }
            })
            .collect(),
        phones,
        accounts,
    }))
}

async fn set_accounts(
    State(app): S,
    Admin(caller): Admin,
    UrlPath(id): UrlPath<i64>,
    Json(a): Json<MusicAccounts>,
) -> ApiResult<StatusCode> {
    match app.state.read(move |c| library::load(c, id)).await? {
        Some(l) if l.music() => {}
        _ => return Err(AppError::not_found("No such music library.")),
    }
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM library_grants WHERE library_id = ?1 AND user_id IN (SELECT id FROM users WHERE is_admin = 0)",
                [id],
            )?;
            for u in &a.account_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO library_grants(user_id, library_id) SELECT id, ?2 FROM users WHERE id = ?1 AND is_admin = 0",
                    params![u, id],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "music_accounts",
        id.to_string(),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_keeps_music_and_its_artwork_only() {
        let d = tempfile::tempdir().unwrap();
        let w = |rel: &str| {
            let p = d.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        w("Rock/Album/01 Song.flac");
        w("Rock/Album/cover.jpg");
        w("Rock/Album/Scans/booklet.png");
        w("Rock/Album/notes.txt");
        w("Rock/Album/._01 Song.flac");
        w("Rock/Album/lyrics.lrc");
        w("Loose.MP3");
        w(".stfolder/x.flac");
        w("Art only/poster.webp");
        let mut got: Vec<String> = walk(d.path()).into_keys().collect();
        got.sort();
        assert_eq!(
            got,
            [
                "Loose.MP3",
                "Rock/Album/01 Song.flac",
                "Rock/Album/cover.jpg"
            ]
        );
    }

    #[test]
    fn phone_paths_must_suit_windows_and_sync() {
        assert_eq!(
            phone_rel("Rock\\Album/01.flac").unwrap(),
            "Rock/Album/01.flac"
        );
        assert!(phone_rel("Rock/../x.flac").is_err());
        assert!(phone_rel("Rock/a:b.flac").is_err());
        assert!(phone_rel("Rock/what?.flac").is_err());
        assert!(phone_rel("Rock/.hidden.flac").is_err());
        assert!(phone_rel("Rock/notes.txt").is_err());
        assert!(phone_rel("Rock/trailing. /a.flac").is_err());
        assert!(phone_rel("Rock/cover.PNG").is_ok());
        assert!(sha_arg(&"A".repeat(64)).is_ok());
        assert!(sha_arg("abc").is_err());
    }
}
