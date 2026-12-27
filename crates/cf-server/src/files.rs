//! Files: any file in a library, from a browser or a paired phone, and the per-drive trash.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use cf_proto::*;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use crate::app::{App, random_hex};
use crate::auth::{Caller, Device, Web};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, INTERNAL, Library, free_name, norm_rel, safe_join, sanitize_name};
use crate::{albums, cache, fsutil, ingest, media, scanner};

type S = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/files", get(list))
        .route("/files/download", get(download))
        .route("/files/thumb", get(thumb))
        .route("/files/zip", get(zip))
        .route("/files/mkdir", post(mkdir))
        .route("/files/rename", post(rename))
        .route("/files/move", post(move_files))
        .route("/files/delete", post(delete_files))
        .route("/backup/trash", post(phone_trash))
        .route("/files/uploads", post(upload_start))
        .route("/files/uploads/{id}", put(upload_chunk))
        .route("/files/uploads/{id}/commit", post(upload_commit))
        .route("/trash", get(trash))
        .route("/trash/{id}/restore", post(restore))
        .route("/trash/{id}/preview", get(trash_preview))
        .route("/trash/{id}/original", get(trash_original))
        .route("/trash/{id}", delete(purge_one))
}

/// A library the caller sees, whose drive is here.
pub(crate) async fn lib_for(
    app: &Arc<App>,
    caller: &crate::auth::Caller,
    id: i64,
) -> ApiResult<Library> {
    caller.check_lib(id)?;
    let lib = app
        .state
        .read(move |c| library::load(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("No such library."))?;
    if !lib.online() {
        return Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            codes::LIBRARY_OFFLINE,
            format!("The drive for \"{}\" isn't connected.", lib.name),
        ));
    }
    Ok(lib)
}

#[derive(Deserialize)]
struct ListQ {
    library_id: i64,
    #[serde(default)]
    path: String,
    /// Downloads: `1` shows it in the tab when that's safe (pictures, video, audio, PDF, text).
    inline: Option<u8>,
}

async fn list(
    State(app): S,
    caller: Caller,
    Query(q): Query<ListQ>,
) -> ApiResult<Json<FileListing>> {
    let lib = lib_for(&app, &caller, q.library_id).await?;
    let rel = norm_rel(&q.path);
    let dir = safe_join(&lib.path, &rel)?;
    // The disk is read on a blocking thread: a slow drive mustn't hold up other requests.
    let top = rel.is_empty();
    let mut entries = tokio::task::spawn_blocking(move || -> Option<Vec<FileEntry>> {
        let rd = std::fs::read_dir(&dir).ok()?;
        let mut entries = vec![];
        let mut counted = 0;
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if top && name.eq_ignore_ascii_case(INTERNAL) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            // What's in each subfolder, for "12 items" under its name. Bounded, so a folder of
            // folders full of files still lists quickly.
            // ponytail: one read_dir per subfolder (first 200, up to 10,000 each); cache counts if lists get slow.
            let items = if md.is_dir() && counted < 200 {
                counted += 1;
                std::fs::read_dir(e.path())
                    .ok()
                    .map(|r| r.take(10_000).count() as u32)
            } else {
                None
            };
            entries.push(FileEntry {
                name,
                is_dir: md.is_dir(),
                size: if md.is_dir() { 0 } else { md.len() },
                modified_at: fsutil::mtime_ms(&md),
                uid: None,
                thumb_v: None,
                items,
            });
        }
        Some(entries)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .ok_or_else(|| AppError::not_found("That folder doesn't exist."))?;
    // Attach gallery ids so photos show thumbnails.
    let (lib_id, r2) = (lib.id, rel.clone());
    let known: std::collections::HashMap<String, (String, u32)> = app
        .cache
        .read(move |c| {
            let mut st = c.prepare(
                "SELECT name, uid, thumb_v FROM items WHERE library_id = ?1 AND dir = ?2",
            )?;
            let rows = st.query_map(params![lib_id, r2], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get(1)?, r.get::<_, i64>(2)? as u32),
                ))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?;
    for e in &mut entries {
        if let Some((u, v)) = known.get(&e.name) {
            e.uid = Some(u.clone());
            e.thumb_v = Some(*v);
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(Json(FileListing {
        library_id: lib.id,
        path: rel,
        writable: lib.writable,
        entries,
    }))
}

async fn download(
    State(app): S,
    caller: Caller,
    Query(q): Query<ListQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let lib = lib_for(&app, &caller, q.library_id).await?;
    let p = safe_join(&lib.path, &q.path)?;
    if !p.is_file() {
        return Err(AppError::not_found("That file doesn't exist."));
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    Ok(media::serve_original(&p, &headers, q.inline != Some(1), &name).await)
}

#[derive(Deserialize)]
struct ThumbQ {
    library_id: i64,
    path: String,
    size: Option<u32>,
}

/// A picture of a photo or video anywhere in a library: Files libraries aren't scanned, so their
/// photos have no gallery thumbnails.
async fn thumb(State(app): S, caller: Caller, Query(q): Query<ThumbQ>) -> ApiResult<Response> {
    let lib = lib_for(&app, &caller, q.library_id).await?;
    file_picture(&app, &lib, &norm_rel(&q.path), q.size.unwrap_or(360)).await
}

/// Small for lists, viewer-sized when opened. Made the first time it's asked for and kept in the
/// cache's `files` folder under a name from the file's path, size and time, so an edited file gets
/// a new picture (the nightly trim drops the oldest).
pub(crate) async fn file_picture(
    app: &Arc<App>,
    lib: &Library,
    rel: &str,
    want: u32,
) -> ApiResult<Response> {
    let src = safe_join(&lib.path, rel)?;
    let s2 = src.clone();
    let md = tokio::task::spawn_blocking(move || std::fs::metadata(&s2))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .map_err(|_| AppError::not_found("That file doesn't exist."))?;
    if !md.is_file() || cf_media::kind_for(&src).is_none() {
        return Err(AppError::not_found("That file has no picture."));
    }
    let size = if want <= 400 {
        360
    } else {
        media::preview_size(want)
    };
    let fmt = app.settings().thumbs.format;
    let key = blake3::hash(
        format!("{}\0{rel}\0{}\0{}", lib.id, md.len(), fsutil::mtime_ms(&md)).as_bytes(),
    )
    .to_hex();
    let out = file_pictures(app).join(&key[..2]).join(format!(
        "{}-{size}.{}",
        &key[..32],
        media::ext(fmt)
    ));
    if !out.exists() {
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d)?;
        }
        if let Err(e) = app.media.render(&src, media::spec(app, size), &out).await
            && !out.exists()
        {
            if crate::crypto::is_locked_any(&e) {
                return Ok(media::locked_image());
            }
            return Err(AppError::not_found("That file has no picture."));
        }
    }
    Ok(media::serve_cached(&out, fmt).await)
}

pub(crate) fn file_pictures(app: &App) -> std::path::PathBuf {
    app.paths.cache.join("files")
}

#[derive(Deserialize)]
struct ZipQ {
    library_id: i64,
    /// The folder.
    #[serde(default)]
    path: String,
    /// Names in it, one a line; none for the whole folder.
    #[serde(default)]
    names: String,
}

/// A folder, or some of what's in it, as one zip (subfolders included).
async fn zip(State(app): S, caller: Caller, Query(q): Query<ZipQ>) -> ApiResult<Response> {
    let lib = lib_for(&app, &caller, q.library_id).await?;
    // Its files can't be read now: the zip would come out without them, and not say so.
    let locked = app.state.read(crate::private::locked_libraries).await?;
    if locked.contains(&lib.id) {
        return Err(AppError::locked());
    }
    let dir = norm_rel(&q.path);
    let names: Vec<String> = q
        .names
        .split('\n')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    let title = match names.as_slice() {
        [one] => library::split_ext(one).0.to_string(),
        _ => dir
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&lib.name)
            .to_string(),
    };
    let (root, d2) = (lib.path.clone(), dir.clone());
    let files = tokio::task::spawn_blocking(move || zip_list(&root, &d2, &names))
        .await
        .map_err(|e| AppError::internal(e.to_string()))??;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "download",
        format!("{}: {} file(s) from /{dir} as a zip", lib.name, files.len()),
    )
    .await;
    crate::shares::zip_response(files, false, &title)
}

/// Every file at or below `names` in folder `dir` (everything in it when `names` is empty), with
/// its name in the zip relative to `dir`. CloudForm's own folder is left out.
pub(crate) fn zip_list(
    root: &std::path::Path,
    dir: &str,
    names: &[String],
) -> ApiResult<Vec<(std::path::PathBuf, String)>> {
    let base = safe_join(root, dir)?;
    if !base.is_dir() {
        return Err(AppError::not_found("That folder doesn't exist."));
    }
    let tops: Vec<String> = if names.is_empty() {
        std::fs::read_dir(&base)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !(dir.is_empty() && n.eq_ignore_ascii_case(INTERNAL)))
            .collect()
    } else {
        names.to_vec()
    };
    let mut out = vec![];
    for n in tops {
        if n.contains(['/', '\\']) {
            return Err(AppError::bad("Pick names in this folder."));
        }
        let p = safe_join(
            root,
            &if dir.is_empty() {
                n.clone()
            } else {
                format!("{dir}/{n}")
            },
        )?;
        // A link or junction could lead anywhere on the PC: zips take only what's really here.
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        if p.is_file() {
            out.push((p, n));
        } else if p.is_dir() {
            for e in walkdir::WalkDir::new(&p)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file())
            {
                if let Some(rel) = library::rel_of(&base, e.path()) {
                    out.push((e.into_path(), rel));
                }
            }
        }
    }
    Ok(out)
}

async fn writable(app: &Arc<App>, caller: &crate::auth::Caller, id: i64) -> ApiResult<Library> {
    let lib = lib_for(app, caller, id).await?;
    if !lib.writable {
        return Err(AppError::read_only());
    }
    Ok(lib)
}

async fn mkdir(
    State(app): S,
    caller: Caller,
    Json(r): Json<MkdirRequest>,
) -> ApiResult<StatusCode> {
    let lib = writable(&app, &caller, r.library_id).await?;
    let parent = safe_join(&lib.path, &r.path)?;
    let name = sanitize_name(&r.name);
    let p = parent.join(&name);
    if p.exists() {
        return Err(AppError::conflict(
            "Something with that name is already there.",
        ));
    }
    std::fs::create_dir_all(&p)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rename(
    State(app): S,
    caller: Caller,
    Json(r): Json<RenameRequest>,
) -> ApiResult<StatusCode> {
    let lib = writable(&app, &caller, r.library_id).await?;
    let rel = norm_rel(&r.path);
    if rel.is_empty() {
        return Err(AppError::bad("Pick a file or folder."));
    }
    phone_owns(&app, &caller, &lib, std::slice::from_ref(&rel), "rename").await?;
    let from = safe_join(&lib.path, &rel)?;
    let parent_rel = rel
        .rsplit_once('/')
        .map(|(p, _)| p.to_string())
        .unwrap_or_default();
    let name = sanitize_name(&r.new_name);
    let to_rel = if parent_rel.is_empty() {
        name.clone()
    } else {
        format!("{parent_rel}/{name}")
    };
    let to = safe_join(&lib.path, &to_rel)?;
    library::move_no_replace(&from, &to)?;
    albums::fix_paths(&app, lib.id, &rel, &to_rel).await?;
    crate::shares::fix_paths(&app, lib.id, &rel, &to_rel).await?;
    scanner::moved(&app, &lib, &rel, &to_rel).await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "rename",
        format!("{}: {rel} -> {to_rel}", lib.name),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn move_files(
    State(app): S,
    caller: Caller,
    Json(r): Json<MoveRequest>,
) -> ApiResult<StatusCode> {
    let lib = writable(&app, &caller, r.library_id).await?;
    let dest_rel = norm_rel(&r.dest);
    let dest = safe_join(&lib.path, &dest_rel)?;
    if !dest.is_dir() {
        return Err(AppError::bad("Pick a folder to move into."));
    }
    let rels: Vec<String> = r.paths.iter().map(|p| norm_rel(p)).collect();
    phone_owns(&app, &caller, &lib, &rels, "move").await?;
    for p in &r.paths {
        let rel = norm_rel(p);
        if rel.is_empty() || dest_rel == rel || dest_rel.starts_with(&format!("{rel}/")) {
            return Err(AppError::bad("A folder can't move into itself."));
        }
        let from = safe_join(&lib.path, &rel)?;
        let name = from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| AppError::bad("Bad path."))?;
        let target = free_name(&dest, &name, None);
        library::move_no_replace(&from, &target)?;
        let to_rel = library::rel_of(&lib.path, &target).unwrap_or_default();
        albums::fix_paths(&app, lib.id, &rel, &to_rel).await?;
        crate::shares::fix_paths(&app, lib.id, &rel, &to_rel).await?;
        scanner::moved(&app, &lib, &rel, &to_rel).await?;
    }
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "move",
        format!("{} item(s) -> {}/{dest_rel}", r.paths.len(), lib.name),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

fn tree_size(p: &std::path::Path) -> u64 {
    if p.is_file() {
        return std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    }
    walkdir::WalkDir::new(p)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// Moves one file or folder to the Trash folder on its own drive. Returns the Trash entry, or
/// None when it was already gone. The entry is written first, so a crash can leave a row with no
/// file (dropped later), never a file no row knows ([`reconcile_trash`] would still find it).
pub(crate) async fn trash_one(
    app: &Arc<App>,
    lib: &Library,
    rel: &str,
    user_id: i64,
) -> ApiResult<Option<i64>> {
    let from = safe_join(&lib.path, rel)?;
    if !from.exists() {
        return Ok(None);
    }
    let name = from
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".into());
    let slot = random_hex(8);
    let trash_rel = format!("{INTERNAL}/trash/{slot}/{name}");
    let to = lib
        .path
        .join(INTERNAL)
        .join("trash")
        .join(&slot)
        .join(&name);
    let f2 = from.clone();
    let (is_dir, size) = tokio::task::spawn_blocking(move || (f2.is_dir(), tree_size(&f2)))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    let (lib_id, rel2) = (lib.id, rel.to_string());
    let id = app.state
        .write(move |c| {
            c.execute(
                "INSERT INTO trash(library_id, original_path, trash_path, is_dir, size, deleted_at, deleted_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![lib_id, rel2, trash_rel, is_dir, size as i64, now_ms(), user_id],
            )?;
            Ok(c.last_insert_rowid())
        })
        .await?;
    if let Err(e) = library::move_no_replace(&from, &to) {
        let _ = app
            .state
            .write(move |c| Ok(c.execute("DELETE FROM trash WHERE id = ?1", [id])?))
            .await;
        return Err(e.into());
    }
    // Who added it goes into the Trash with it (and back out on restore): a file put at its old
    // path later isn't theirs.
    // Its links go too, where they open nothing (back out on restore): a new file or folder at the
    // old path isn't what was shared.
    let trash_rel = format!("{INTERNAL}/trash/{slot}/{name}");
    if let Err(e) = scanner::repath(app, lib.id, rel, &trash_rel).await {
        tracing::warn!("trash: who added {rel} stays at its old path: {e:#}");
    }
    if let Err(e) = crate::shares::fix_paths(app, lib.id, rel, &trash_rel).await {
        tracing::warn!("trash: links to {rel} stay at its old path: {e:#}");
    }
    scanner::remove_prefix(app, lib.id, rel).await?;
    Ok(Some(id))
}

async fn delete_files(
    State(app): S,
    caller: Caller,
    Json(r): Json<DeleteRequest>,
) -> ApiResult<Json<DeleteResult>> {
    let lib = writable(&app, &caller, r.library_id).await?;
    let rels: Vec<String> = r.paths.iter().map(|p| norm_rel(p)).collect();
    if rels.iter().any(|r| r.is_empty()) {
        return Err(AppError::bad("The library root can't be deleted."));
    }
    let refused = not_theirs(&app, &caller, &lib, &rels).await?;
    if r.dry_run {
        return Ok(Json(DeleteResult {
            trash_ids: vec![],
            refused,
        }));
    }
    if !refused.is_empty() {
        return Err(AppError::forbidden(if caller.is_device() {
            "From a phone you can delete only what you added. Delete the others in CloudForm in a browser."
        } else {
            "You can delete only photos and files you added. An admin can delete the others."
        }));
    }
    let mut trash_ids = vec![];
    for (done, rel) in rels.iter().enumerate() {
        // One can't go (it's open in another program, say): those before it are in the Trash by now.
        // The app says so, and can put them back.
        let stopped = |e: AppError| {
            e.with_detail(serde_json::json!({ "trash_ids": trash_ids, "done": done }))
        };
        let moved = trash_one(&app, &lib, rel, caller.user.id).await;
        if let Some(id) = moved.map_err(stopped)? {
            trash_ids.push(id);
            app.audit(
                Some(caller.user.id),
                caller.client.ip,
                "delete",
                format!("{}: {rel}", lib.name),
            )
            .await;
        }
    }
    Ok(Json(DeleteResult {
        trash_ids,
        refused: vec![],
    }))
}

/// A phone renames and moves only what its account added (admins' phones too), like it deletes:
/// a lost phone can't rearrange shared folders. Browsers can do it all.
async fn phone_owns(
    app: &Arc<App>,
    caller: &crate::auth::Caller,
    lib: &Library,
    rels: &[String],
    what: &str,
) -> ApiResult<()> {
    if !caller.is_device() || not_theirs(app, caller, lib, rels).await?.is_empty() {
        return Ok(());
    }
    Err(AppError::forbidden(format!(
        "From a phone you can {what} only what you added. Do the others in CloudForm in a browser."
    )))
}

/// Which of `rels` this caller may not delete. Admins may delete anything; everyone else only
/// what they added: backed up from one of their phones (not just matched to a file the PC already
/// had) or uploaded from their browser. A folder is theirs when every file in it is.
async fn not_theirs(
    app: &Arc<App>,
    caller: &crate::auth::Caller,
    lib: &Library,
    rels: &[String],
) -> ApiResult<Vec<String>> {
    // A lost phone mustn't be able to empty a shared folder: on a phone, admins too delete only
    // what their account added; everything else waits for a browser.
    if caller.user.is_admin && !caller.is_device() {
        return Ok(vec![]);
    }
    let mut refused = vec![];
    for rel in rels {
        let p = safe_join(&lib.path, rel)?;
        let (root, r2) = (lib.path.clone(), rel.clone());
        // A folder's files, walked on a blocking thread; None when it's gone already.
        let files = tokio::task::spawn_blocking(move || -> Option<Vec<String>> {
            if !p.exists() {
                return None;
            }
            Some(if p.is_dir() {
                walkdir::WalkDir::new(&p)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_file())
                    .filter_map(|e| library::rel_of(&root, e.path()))
                    .collect()
            } else {
                vec![r2]
            })
        })
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        let Some(files) = files else { continue };
        let owned = added_by(app, lib.id, caller.user.id, rel).await?;
        if !files.iter().all(|f| owned.contains(f)) {
            refused.push(rel.clone());
        }
    }
    Ok(refused)
}

/// Paths at or below `rel` that `user` added: uploads committed by one of their phones, or
/// browser uploads of theirs.
pub(crate) async fn added_by(
    app: &Arc<App>,
    lib_id: i64,
    user: i64,
    rel: &str,
) -> ApiResult<std::collections::HashSet<String>> {
    let rel = rel.to_string();
    Ok(app
        .state
        .read(move |c| {
            let mut st = c.prepare_cached(&format!(
                "SELECT l.rel_path FROM ledger l JOIN devices d ON d.id = l.device_id
                   WHERE l.library_id = ?1 AND d.user_id = ?3 AND l.added = 1 AND {}
                 UNION
                 SELECT rel_path FROM file_owners
                   WHERE library_id = ?1 AND user_id = ?3 AND {}",
                cache::at_or_below("l.rel_path", "?2"),
                cache::at_or_below("rel_path", "?2")
            ))?;
            let rows = st.query_map(params![lib_id, rel, user], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?)
}

/// How far back a phone may delete what it backed up itself (a mistaken picture). A lost phone
/// can't empty the library: older photos are deleted from a browser, and everything waits in the
/// Trash first.
const PHONE_TRASH_DAYS: i64 = 30;

async fn phone_trash(
    State(app): S,
    Device(caller): Device,
    Json(r): Json<PhoneTrash>,
) -> ApiResult<Json<PhoneTrashResult>> {
    let device = caller.device_id.unwrap_or_default();
    if r.uids.is_empty() || r.uids.len() > 100 {
        return Err(AppError::bad("Send between 1 and 100 photos."));
    }
    let since = now_ms() - PHONE_TRASH_DAYS * 24 * 3600 * 1000;
    // Check them all first: one that isn't allowed leaves the others untouched too (a dry run
    // only reports which ones those are).
    let mut todo = vec![];
    let mut refused: Vec<(String, AppError)> = vec![];
    for uid in &r.uids {
        let (u, libs) = (uid.clone(), caller.lib_sql());
        let found: Option<(i64, String)> = app
            .cache
            .read(move |c| {
                Ok(c.query_row(
                    &format!("SELECT library_id, path FROM items WHERE uid = ?1 AND library_id IN ({libs})"),
                    [u],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
            })
            .await?;
        let Some((lib_id, rel)) = found else {
            refused.push((
                uid.clone(),
                AppError::not_found("That photo isn't in Cloud anymore."),
            ));
            continue;
        };
        let rel2 = rel.clone();
        let local_id: Option<Option<String>> = app
            .state
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT local_id FROM ledger WHERE device_id = ?1 AND library_id = ?2 AND rel_path = ?3 AND received_at >= ?4 AND added = 1",
                    params![device, lib_id, rel2, since],
                    |r| r.get(0),
                )
                .optional()?)
            })
            .await?;
        let Some(local_id) = local_id else {
            refused.push((uid.clone(), AppError::forbidden(format!(
                "Only photos this phone backed up in the last {PHONE_TRASH_DAYS} days can be deleted from it. Delete the others in CloudForm's web app."
            ))));
            continue;
        };
        match writable(&app, &caller, lib_id).await {
            Ok(lib) => todo.push((uid.clone(), lib, rel, local_id)),
            Err(e) => refused.push((uid.clone(), e)),
        }
    }
    if r.dry_run {
        return Ok(Json(PhoneTrashResult {
            trashed: todo
                .into_iter()
                .map(|(uid, _, _, local_id)| PhoneTrashed { uid, local_id })
                .collect(),
            refused: refused.into_iter().map(|(uid, _)| uid).collect(),
        }));
    }
    if let Some((_, e)) = refused.into_iter().next() {
        return Err(e);
    }
    let phone: String = app
        .state
        .read(move |c| {
            Ok(
                c.query_row("SELECT name FROM devices WHERE id = ?1", [device], |r| {
                    r.get(0)
                })
                .optional()?
                .unwrap_or_else(|| "a phone".to_string()),
            )
        })
        .await?;
    let mut trashed = vec![];
    for (uid, lib, rel, local_id) in todo {
        if trash_one(&app, &lib, &rel, caller.user.id).await?.is_some() {
            app.audit(
                Some(caller.user.id),
                caller.client.ip,
                "delete",
                format!("{}: {rel} (from {phone})", lib.name),
            )
            .await;
        }
        trashed.push(PhoneTrashed { uid, local_id });
    }
    Ok(Json(PhoneTrashResult {
        trashed,
        refused: vec![],
    }))
}

async fn upload_start(
    State(app): S,
    caller: Caller,
    Json(r): Json<FileUploadStart>,
) -> ApiResult<Json<UploadState>> {
    Ok(Json(ingest::start_file(&app, &caller, r).await?))
}

async fn upload_chunk(
    State(app): S,
    caller: Caller,
    Path(id): Path<String>,
    Query(q): Query<crate::library_api::OffsetQ>,
    body: bytes::Bytes,
) -> ApiResult<Json<UploadState>> {
    Ok(Json(
        ingest::chunk(&app, &caller, &id, "file", q.offset, body).await?,
    ))
}

async fn upload_commit(
    State(app): S,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<FileUploadDone>> {
    ingest::to_the_end(&id.clone(), async move {
        ingest::commit_file(&app, &caller, &id).await.map(Json)
    })
    .await
}

/// The Trash: admins (in a browser) see everything in it; everyone else, and every phone, what
/// they deleted themselves.
async fn trash(State(app): S, caller: Caller) -> ApiResult<Json<Vec<TrashEntry>>> {
    let libs = caller.lib_sql();
    let mine = if sees_all_trash(&caller) {
        String::new()
    } else {
        format!(" AND deleted_by = {}", caller.user.id)
    };
    let keep = app.settings().trash_retention_days as i64 * 24 * 3600 * 1000;
    Ok(Json(
        app.state
            .read(move |c| {
                let mut st = c.prepare(&format!(
                    "SELECT id, library_id, original_path, is_dir, size, deleted_at FROM trash WHERE library_id IN ({libs}){mine} ORDER BY deleted_at DESC"
                ))?;
                let rows = st.query_map([], |r| {
                    let deleted_at: i64 = r.get(5)?;
                    Ok(TrashEntry {
                        id: r.get(0)?,
                        library_id: r.get(1)?,
                        original_path: r.get(2)?,
                        is_dir: r.get(3)?,
                        size: r.get::<_, i64>(4)? as u64,
                        deleted_at,
                        purge_at: deleted_at + keep,
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?,
    ))
}

fn sees_all_trash(caller: &Caller) -> bool {
    caller.user.is_admin && !caller.is_device()
}

/// A Trash entry as (library, original path, trash path). Not admins: only what they deleted.
async fn trash_row(
    app: &Arc<App>,
    caller: &crate::auth::Caller,
    id: i64,
) -> ApiResult<(i64, String, String)> {
    let (lib_id, original, trash_path, deleted_by): (i64, String, String, Option<i64>) = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT library_id, original_path, trash_path, deleted_by FROM trash WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?)
        })
        .await?
        .ok_or_else(|| AppError::not_found("That item isn't in the trash."))?;
    if !sees_all_trash(caller) && deleted_by != Some(caller.user.id) {
        return Err(AppError::not_found("That item isn't in the trash."));
    }
    Ok((lib_id, original, trash_path))
}

/// A Trash entry's file on disk, for its picture: only ever a file under `.cloudform/trash`.
async fn trash_file(
    app: &Arc<App>,
    caller: &Caller,
    id: i64,
) -> ApiResult<(std::path::PathBuf, String)> {
    let (lib_id, original, trash_path) = trash_row(app, caller, id).await?;
    let lib = lib_for(app, caller, lib_id).await?;
    // `..` as a part of the path, not inside a name ("IMG..jpg" is a fine name).
    if !trash_path.starts_with(&format!("{INTERNAL}/trash/"))
        || trash_path.split('/').any(|p| p == "..")
    {
        return Err(AppError::not_found("That item isn't in the trash."));
    }
    let p = lib
        .path
        .join(trash_path.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !p.is_file() {
        return Err(AppError::not_found("That item has no picture."));
    }
    let name = original.rsplit('/').next().unwrap_or("file").to_string();
    Ok((p, name))
}

#[derive(Deserialize)]
struct TrashPreviewQ {
    size: Option<u32>,
}

/// A picture of a deleted photo or video: small for lists, viewer-sized when opened. Made on
/// first request and kept until the entry is restored or purged.
async fn trash_preview(
    State(app): S,
    caller: Caller,
    Path(id): Path<i64>,
    Query(q): Query<TrashPreviewQ>,
) -> ApiResult<Response> {
    let (src, _) = trash_file(&app, &caller, id).await?;
    let want = q.size.unwrap_or(360);
    let size = if want <= 400 {
        360
    } else {
        media::preview_size(want)
    };
    let fmt = app.settings().thumbs.format;
    let out = trash_previews(&app).join(format!("{id}-{size}.{}", media::ext(fmt)));
    if !out.exists()
        && let Err(e) = app.media.render(&src, media::spec(&app, size), &out).await
    {
        if crate::crypto::is_locked_any(&e) {
            return Ok(media::locked_image());
        }
        return Err(AppError::not_found("That file has no picture."));
    }
    Ok(media::serve_cached(&out, fmt).await)
}

/// A deleted file as it is (videos stream, with seeking).
async fn trash_original(
    State(app): S,
    caller: Caller,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (src, name) = trash_file(&app, &caller, id).await?;
    Ok(media::serve_original(&src, &headers, false, &name).await)
}

fn trash_previews(app: &App) -> std::path::PathBuf {
    app.paths.cache.join("trash")
}

/// Drops the pictures made for a Trash entry that's gone (restored or purged).
fn forget_previews(app: &App, id: i64) {
    let prefix = format!("{id}-");
    if let Ok(entries) = std::fs::read_dir(trash_previews(app)) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

async fn restore(State(app): S, caller: Caller, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let (lib_id, original, trash_path) = trash_row(&app, &caller, id).await?;
    let lib = writable(&app, &caller, lib_id).await?;
    let from = lib
        .path
        .join(trash_path.replace('/', std::path::MAIN_SEPARATOR_STR));
    let orig = safe_join(&lib.path, &original)?;
    let parent = orig
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| lib.path.clone());
    let name = orig
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "restored".into());
    if !from.exists() {
        // Gone from the Trash folder (by hand, or a crash): say so, and stop listing it.
        app.state
            .write(move |c| Ok(c.execute("DELETE FROM trash WHERE id = ?1", [id])?))
            .await?;
        forget_previews(&app, id);
        return Err(AppError::not_found("That item is no longer in the Trash."));
    }
    std::fs::create_dir_all(&parent)?;
    let target = free_name(&parent, &name, None);
    library::move_no_replace(&from, &target)?;
    if let Some(slot) = from.parent() {
        let _ = std::fs::remove_dir(slot);
    }
    app.state
        .write(move |c| Ok(c.execute("DELETE FROM trash WHERE id = ?1", [id])?))
        .await?;
    forget_previews(&app, id);
    let rel = library::rel_of(&lib.path, &target).unwrap_or(original);
    // Whoever added it gets it back, and so do its links, wherever it was put back to.
    albums::fix_paths(&app, lib.id, &trash_path, &rel).await?;
    scanner::repath(&app, lib.id, &trash_path, &rel).await?;
    crate::shares::fix_paths(&app, lib.id, &trash_path, &rel).await?;
    scanner::refresh(&app, &lib, &rel).await?;
    crate::music::restored(&app, &lib, &rel).await;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "restore",
        format!("{}: {rel}", lib.name),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn purge_one(State(app): S, Web(caller): Web, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    if !caller.user.is_admin {
        return Err(AppError::forbidden(
            "Only the server owner can empty the trash early.",
        ));
    }
    let (lib_id, _, trash_path) = trash_row(&app, &caller, id).await?;
    let lib = writable(&app, &caller, lib_id).await?;
    purge_path(&lib, &trash_path)?;
    app.state
        .write(move |c| {
            c.execute("DELETE FROM trash WHERE id = ?1", [id])?;
            forget_trashed_owners(c, lib_id, &trash_path)
        })
        .await?;
    forget_previews(&app, id);
    Ok(StatusCode::NO_CONTENT)
}

/// After a Trash entry is gone for good: browser uploads' owners there go too. Backups keep their
/// ledger rows (in the Trash folder, where no client can reach), so phones don't send the
/// deleted photos again.
fn forget_trashed_owners(
    c: &rusqlite::Connection,
    lib_id: i64,
    trash_path: &str,
) -> anyhow::Result<()> {
    c.execute(
        "DELETE FROM file_owners
         WHERE library_id = ?1 AND (rel_path = ?2 OR substr(rel_path, 1, length(?2) + 1) = ?2 || '/')",
        params![lib_id, trash_path],
    )?;
    Ok(())
}

/// Deletes a trash slot for good. Only ever touches paths under `.cloudform/trash`.
fn purge_path(lib: &Library, trash_path: &str) -> anyhow::Result<()> {
    let prefix = format!("{INTERNAL}/trash/");
    let Some(rest) = trash_path.strip_prefix(&prefix) else {
        anyhow::bail!("not a trash path")
    };
    let slot = rest.split('/').next().unwrap_or("");
    if slot.is_empty() || slot.contains("..") {
        anyhow::bail!("bad trash slot");
    }
    let dir = lib.trash_dir().join(slot);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// How long a Trash slot or row must be left alone before reconciling touches it: a delete or a
/// restore in progress is never mistaken for a leftover.
const SETTLE_MS: i64 = 10 * 60_000;

/// A Trash slot folder on disk: its name, what's in it (name, a folder?), when it last changed.
#[derive(Debug, Clone)]
struct Slot {
    name: String,
    entry: Option<(String, bool)>,
    modified: i64,
}

/// A Trash row of one library: its id, its slot, when it was deleted, whether its file is there.
#[derive(Debug, Clone)]
struct Row {
    id: i64,
    slot: String,
    deleted_at: i64,
    present: bool,
}

/// What reconciling one library's Trash does: slots no row knows are listed again (slot, name, a
/// folder?), rows whose file is gone are dropped. Both only once settled.
#[derive(Debug, Default, PartialEq)]
struct TrashPlan {
    adopt: Vec<(String, String, bool)>,
    drop: Vec<i64>,
}

fn plan_trash(slots: &[Slot], rows: &[Row], now: i64) -> TrashPlan {
    let known: std::collections::HashSet<&str> = rows.iter().map(|r| r.slot.as_str()).collect();
    TrashPlan {
        adopt: slots
            .iter()
            .filter(|s| !known.contains(s.name.as_str()) && now - s.modified > SETTLE_MS)
            .filter_map(|s| s.entry.clone().map(|(n, d)| (s.name.clone(), n, d)))
            .collect(),
        drop: rows
            .iter()
            .filter(|r| !r.present && now - r.deleted_at > SETTLE_MS)
            .map(|r| r.id)
            .collect(),
    }
}

/// The slot of a trash path (`.cloudform/trash/<slot>/<name>`).
fn slot_of(trash_path: &str) -> String {
    trash_path
        .strip_prefix(&format!("{INTERNAL}/trash/"))
        .and_then(|r| r.split('/').next())
        .unwrap_or("")
        .to_string()
}

/// One library's Trash as the disk has it: its slot folders, and for each known row (id, trash
/// path, when deleted) whether its file is there. None when the library isn't there any more once
/// the reading is done (its drive was unplugged meanwhile): every file would look gone, and that
/// says nothing about the Trash.
fn scan_trash(lib: &Library, known: Vec<(i64, String, i64)>) -> Option<(Vec<Slot>, Vec<Row>)> {
    let mut slots = vec![];
    if let Ok(dir) = std::fs::read_dir(lib.trash_dir()) {
        for e in dir.flatten().filter(|e| e.path().is_dir()) {
            let modified = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let entry = std::fs::read_dir(e.path())
                .ok()
                .and_then(|mut d| d.next())
                .and_then(|x| x.ok())
                .map(|x| {
                    (
                        x.file_name().to_string_lossy().into_owned(),
                        x.path().is_dir(),
                    )
                });
            slots.push(Slot {
                name: e.file_name().to_string_lossy().into_owned(),
                entry,
                modified,
            });
        }
    }
    let rows: Vec<Row> = known
        .into_iter()
        .map(|(id, tp, deleted_at)| Row {
            id,
            slot: slot_of(&tp),
            deleted_at,
            present: lib
                .path
                .join(tp.replace('/', std::path::MAIN_SEPARATOR_STR))
                .exists(),
        })
        .collect();
    lib.online().then_some((slots, rows))
}

/// At start and daily: the Trash can't hide a file. A slot no row knows (a crash between moving
/// and recording, or an older server) is listed again: it restores to the library's top folder,
/// admins see it, and it's kept the full time from now. A row whose file is gone is dropped.
pub async fn reconcile_trash(app: &Arc<App>) -> anyhow::Result<()> {
    let libs = app.state.read(library::all).await?;
    for lib in libs.into_iter().filter(|l| l.online()) {
        let lib_id = lib.id;
        let known: Vec<(i64, String, i64)> = app
            .state
            .read(move |c| {
                let mut st = c.prepare(
                    "SELECT id, trash_path, deleted_at FROM trash WHERE library_id = ?1",
                )?;
                let rows = st.query_map([lib_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?;
        let disk = lib.clone();
        let scanned = tokio::task::spawn_blocking(move || scan_trash(&disk, known)).await?;
        let Some((slots, rows)) = scanned else {
            tracing::info!(
                "trash: {}: its drive went away while its Trash was read; left as it is",
                lib.name
            );
            continue;
        };
        let plan = plan_trash(&slots, &rows, now_ms());
        for (slot, name, is_dir) in plan.adopt {
            let p = lib.trash_dir().join(&slot).join(&name);
            let size = tokio::task::spawn_blocking(move || tree_size(&p)).await? as i64;
            let (n2, tp) = (name.clone(), format!("{INTERNAL}/trash/{slot}/{name}"));
            app.state
                .write(move |c| {
                    Ok(c.execute(
                        "INSERT INTO trash(library_id, original_path, trash_path, is_dir, size, deleted_at, deleted_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
                        params![lib_id, n2, tp, is_dir, size, now_ms()],
                    )?)
                })
                .await?;
            tracing::warn!(
                "trash: {}: \"{name}\" was in the Trash folder with no record; it's listed again (it restores to the library's top folder)",
                lib.name
            );
        }
        for id in plan.drop {
            app.state
                .write(move |c| Ok(c.execute("DELETE FROM trash WHERE id = ?1", [id])?))
                .await?;
            forget_previews(app, id);
            tracing::info!("trash: {}: entry {id} had no file left; dropped", lib.name);
        }
    }
    Ok(())
}

/// Daily: purge trash older than the retention setting (default 30 days).
pub async fn purge_expired(app: &Arc<App>) -> anyhow::Result<u64> {
    let cutoff = now_ms() - app.settings().trash_retention_days as i64 * 24 * 3600 * 1000;
    let rows: Vec<(i64, i64, String)> = app
        .state
        .read(move |c| {
            let mut st =
                c.prepare("SELECT id, library_id, trash_path FROM trash WHERE deleted_at < ?1")?;
            let rows = st.query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let libs = app.state.read(library::all).await?;
    let mut n = 0;
    for (id, lib_id, path) in rows {
        let Some(lib) = libs.iter().find(|l| l.id == lib_id) else {
            continue;
        };
        if !lib.online() {
            continue;
        }
        if purge_path(lib, &path).is_ok() {
            app.state
                .write(move |c| {
                    c.execute("DELETE FROM trash WHERE id = ?1", [id])?;
                    forget_trashed_owners(c, lib_id, &path)
                })
                .await?;
            forget_previews(app, id);
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::{Row, SETTLE_MS, Slot, TrashPlan, plan_trash, scan_trash, slot_of};
    use crate::library::{Kind, Library};

    fn slot(name: &str, entry: Option<&str>, age: i64) -> Slot {
        Slot {
            name: name.into(),
            entry: entry.map(|e| (e.to_string(), false)),
            modified: 1_000_000_000 - age,
        }
    }
    fn row(id: i64, slot: &str, present: bool, age: i64) -> Row {
        Row {
            id,
            slot: slot.into(),
            deleted_at: 1_000_000_000 - age,
            present,
        }
    }

    #[test]
    fn the_trash_lists_again_what_no_row_knows_and_drops_rows_with_no_file() {
        let old = SETTLE_MS + 1;
        let plan = plan_trash(
            &[
                slot("aa", Some("lost.jpg"), old), // a file no row knows: listed again
                slot("bb", Some("known.jpg"), old), // its row is there
                slot("cc", Some("moving.jpg"), 1_000), // just made: a delete in progress
                slot("dd", None, old),             // empty: nothing to list
            ],
            &[
                row(1, "bb", true, old),
                row(2, "ee", false, old),   // its file is gone: dropped
                row(3, "ff", false, 1_000), // just written: the move is still coming
            ],
            1_000_000_000,
        );
        assert_eq!(
            plan,
            TrashPlan {
                adopt: vec![("aa".into(), "lost.jpg".into(), false)],
                drop: vec![2]
            }
        );
    }

    /// The files of an encrypted group can't be read while it's locked. A zip of its folder says so,
    /// instead of coming out empty.
    #[tokio::test]
    async fn a_locked_folder_gives_no_zip() {
        use super::*;
        use crate::crypto;
        let e = crate::ingest::props::env().await;
        std::fs::create_dir_all(e.lib.path.join("Trip")).unwrap();
        std::fs::write(e.lib.path.join("Trip/a.txt"), b"a").unwrap();
        let g = 850_003; // no other test's group
        crate::private::tests::encrypted_group(&e.app, g, e.lib.id).await;
        let ask = || {
            let q = ZipQ {
                library_id: e.lib.id,
                path: "Trip".into(),
                names: String::new(),
            };
            super::zip(State(e.app.clone()), e.caller.clone(), Query(q))
        };
        let r = ask().await.unwrap_err();
        assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(r.message, crypto::Locked.to_string());
        crypto::insert(g, crypto::random());
        let open = ask().await;
        crypto::forget(g);
        assert!(open.is_ok());
    }

    /// While another program has a file open, Windows lets nobody move it. Deleting or renaming it says
    /// so in words that help, and when several were to go, which of them did.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_file_open_in_another_program_stays_and_is_named() {
        use super::*;
        use std::os::windows::fs::OpenOptionsExt;
        let e = crate::ingest::props::env().await;
        let me = Caller {
            device_id: None,
            ..e.caller.clone()
        };
        let at = |rel: &str| e.lib.path.join(rel);
        std::fs::create_dir_all(at("Trip")).unwrap();
        for f in ["a.txt", "b.txt", "c.txt", "Trip/d.txt"] {
            std::fs::write(at(f), f).unwrap();
        }
        // Like most programs open a file: others may read it, and no more.
        let open = |rel: &str| {
            let mut how = std::fs::OpenOptions::new();
            how.read(true).share_mode(1).open(at(rel)).unwrap()
        };
        let delete = async |paths: &[&str]| {
            let r = DeleteRequest {
                library_id: e.lib.id,
                paths: paths.iter().map(|p| p.to_string()).collect(),
                dry_run: false,
            };
            let r = delete_files(State(e.app.clone()), me.clone(), Json(r)).await;
            r.map(|r| r.0.trash_ids)
        };
        let rename_to = async |path: &str, new_name: &str| {
            let r = RenameRequest {
                library_id: e.lib.id,
                path: path.into(),
                new_name: new_name.into(),
            };
            rename(State(e.app.clone()), me.clone(), Json(r)).await
        };
        let trash = || {
            let ids = |c: &rusqlite::Connection| {
                let mut st = c.prepare("SELECT id FROM trash")?;
                let ids = st.query_map([], |r| r.get(0))?;
                Ok(ids.collect::<Result<Vec<i64>, _>>()?)
            };
            e.app.state.read_blocking(ids).unwrap()
        };
        const OPEN: &str = "“b.txt” is open in another program. Close it there, then try again.";

        let held = open("b.txt");
        let r = delete(&["a.txt", "b.txt", "c.txt"]).await.unwrap_err();
        assert_eq!((r.status, r.message.as_str()), (StatusCode::CONFLICT, OPEN));
        let went = serde_json::json!({ "trash_ids": trash(), "done": 1 });
        assert_eq!(r.detail, Some(went));
        assert_eq!(trash().len(), 1, "a record of a file that didn't go");
        assert!(!at("a.txt").exists() && at("b.txt").exists() && at("c.txt").exists());
        assert_eq!(rename_to("b.txt", "x.txt").await.unwrap_err().message, OPEN);
        drop(held);
        // A folder can't move while something in it is open.
        let held = open("Trip/d.txt");
        let r = rename_to("Trip", "Trip 2").await.unwrap_err();
        assert_eq!(r.status, StatusCode::CONFLICT);
        assert!(r.message.starts_with("“Trip” can't be moved now."), "{r}");
        drop(held);

        rename_to("Trip", "Trip 2").await.unwrap();
        assert_eq!(delete(&["b.txt", "c.txt"]).await.unwrap().len(), 2);

        // A virus scanner reading a file that just came in is nothing anyone can close. That's an
        // error like any other, after which phones try again by themselves; then it goes through.
        let up = FileUploadStart {
            library_id: e.lib.id,
            dir: "".into(),
            name: "new.txt".into(),
            size: 3,
            modified_at: None,
        };
        let up = ingest::start_file(&e.app, &me, up).await.unwrap().upload_id;
        let abc = bytes::Bytes::from_static(b"abc");
        ingest::chunk(&e.app, &me, &up, "file", 0, abc)
            .await
            .unwrap();
        let mut came = std::fs::read_dir(at(&format!("{INTERNAL}/tmp"))).unwrap();
        let came = came.next().unwrap().unwrap().file_name();
        let held = open(&format!("{INTERNAL}/tmp/{}", came.to_string_lossy()));
        let r = ingest::commit_file(&e.app, &me, &up).await.unwrap_err();
        assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR, "{r}");
        drop(held);
        ingest::commit_file(&e.app, &me, &up).await.unwrap();
        assert_eq!(std::fs::read(at("new.txt")).unwrap(), b"abc");
    }

    #[test]
    fn a_trash_path_names_its_slot() {
        assert_eq!(slot_of(".cloudform/trash/0a1b/IMG..jpg"), "0a1b");
        assert_eq!(slot_of("elsewhere/x"), "");
    }

    fn library_at(path: &std::path::Path) -> Library {
        Library {
            id: 1,
            name: "Media".into(),
            path: path.to_path_buf(),
            writable: false,
            marker_id: String::new(),
            kind: Kind::Photos,
        }
    }

    #[test]
    fn a_trash_scan_says_which_files_are_there() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".cloudform/trash/aa")).unwrap();
        std::fs::write(d.path().join(".cloudform/trash/aa/kept.jpg"), b"x").unwrap();
        let known = vec![
            (1, ".cloudform/trash/aa/kept.jpg".to_string(), 5),
            (2, ".cloudform/trash/bb/gone.jpg".to_string(), 5),
        ];
        let (slots, rows) = scan_trash(&library_at(d.path()), known).unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].name, "aa");
        assert_eq!(slots[0].entry, Some(("kept.jpg".to_string(), false)));
        let there: Vec<(i64, bool)> = rows.iter().map(|r| (r.id, r.present)).collect();
        assert_eq!(there, vec![(1, true), (2, false)]);
    }

    #[test]
    fn a_library_that_went_away_says_nothing_about_its_trash() {
        // Its drive was unplugged: every file looks gone, and no row may be dropped for that.
        let d = tempfile::tempdir().unwrap();
        let gone = library_at(&d.path().join("unplugged"));
        let known = vec![(1, ".cloudform/trash/aa/kept.jpg".to_string(), 5)];
        assert!(scan_trash(&gone, known).is_none());
    }

    #[test]
    fn zip_takes_a_folder_or_a_pick_and_never_cloudforms_own_files() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join(".cloudform/trash")).unwrap();
        std::fs::write(root.join(".cloudform/library.json"), b"{}").unwrap();
        std::fs::create_dir_all(root.join("Trip/Day 1")).unwrap();
        std::fs::write(root.join("Trip/Day 1/a.jpg"), b"a").unwrap();
        std::fs::write(root.join("Trip/notes.txt"), b"n").unwrap();
        std::fs::write(root.join("top.pdf"), b"p").unwrap();
        let names = |v: Vec<(std::path::PathBuf, String)>| {
            let mut n: Vec<String> = v.into_iter().map(|x| x.1).collect();
            n.sort();
            n
        };
        // The whole library: its own folder left out.
        assert_eq!(
            names(super::zip_list(root, "", &[]).unwrap()),
            ["Trip/Day 1/a.jpg", "Trip/notes.txt", "top.pdf"]
        );
        // A folder: names inside it.
        assert_eq!(
            names(super::zip_list(root, "Trip", &[]).unwrap()),
            ["Day 1/a.jpg", "notes.txt"]
        );
        // A pick in a folder.
        assert_eq!(
            names(super::zip_list(root, "Trip", &["Day 1".into()]).unwrap()),
            ["Day 1/a.jpg"]
        );
        // Names can't climb out or reach CloudForm's folder.
        assert!(super::zip_list(root, "Trip", &["../top.pdf".into()]).is_err());
        assert!(super::zip_list(root, "", &[".cloudform".into()]).is_err());
        assert!(super::zip_list(root, "missing", &[]).is_err());
    }
}
