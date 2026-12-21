//! Gallery routes: listing sync, timeline, folders, items, search, favorites, media bytes, backup.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use cf_proto::*;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use crate::app::App;
use crate::auth::{Caller, Device};
use crate::cache::{self, Filter};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library;
use crate::{albums, ingest, media, scanner};

type S = State<Arc<App>>;
/// Per library: item count, newest item uid, its thumbnail version, newest date.
type LibStat = (u64, Option<String>, Option<u32>, Option<i64>);

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/library/changes", get(changes))
        .route("/timeline/buckets", get(buckets))
        .route("/timeline/bucket/{key}", get(bucket))
        .route("/folders", get(folders))
        .route("/items/{uid}", get(item_detail))
        .route("/search", get(search))
        .route("/favorites", get(favorites))
        .route("/favorites/{uid}", put(favorite_on).delete(favorite_off))
        .route("/media/{uid}/thumb", get(thumb))
        .route("/media/{uid}/preview", get(preview))
        .route("/media/{uid}/original", get(original))
        .route("/backup/check", post(backup_check))
        .route("/backup/uploads", post(backup_start))
        .route("/backup/uploads/{id}", put(backup_chunk))
        .route("/backup/uploads/{id}/commit", post(backup_commit))
        .route("/backup/verify", post(backup_verify))
        .merge(albums::routes())
        .merge(crate::edit::routes())
}

// ---------------------------------------------------------------------------
// Listing sync for phones
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ChangesQ {
    #[serde(default)]
    cache_id: String,
    #[serde(default)]
    since: i64,
    limit: Option<u32>,
}

async fn changes(
    State(app): S,
    caller: Caller,
    Query(q): Query<ChangesQ>,
) -> ApiResult<Json<ChangesResponse>> {
    let limit = q.limit.unwrap_or(2000).clamp(1, 5000) as i64;
    // A phone's copy holds what its account sees. When that changes (a library given or taken
    // away, a group joined or left, someone made an admin) the id changes with it, and the phone
    // starts over with what it sees now: nothing older than its cursor would reach it otherwise,
    // and nothing it may no longer see would leave it.
    let mut seen: Vec<i64> = app
        .state
        .read(library::photos)
        .await?
        .into_iter()
        .map(|l| l.id)
        .filter(|id| caller.can_see(*id))
        .collect();
    seen.sort_unstable();
    let seen = seen
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    // ".2": phones were once told positions past what the PC had saved, and skipped what came
    // next; the new id has each start over once.
    let cache_id = format!(
        "{}.{}.2",
        app.cache_id,
        &blake3::hash(seen.as_bytes()).to_hex()[..12]
    );
    let reset = q.cache_id != cache_id;
    let since = if reset { 0 } else { q.since };
    let (uid, libs) = (caller.user.id, caller.lib_sql());
    let resp = app
        .cache
        .read(move |c| {
            // The phone's next position is the newest change saved, never the counter in memory:
            // that one also counts re-reads that changed nothing, starts again from what is saved
            // after a restart, and a phone told a number past it would skip whatever gets it next.
            // Read first, so a change saved meanwhile waits for the next sync instead of being skipped.
            let top: i64 = c.query_row(
                "SELECT MAX(COALESCE((SELECT MAX(seq) FROM items), 0), COALESCE((SELECT MAX(seq) FROM tombstones), 0))",
                [],
                |r| r.get(0),
            )?;
            let mut st = c.prepare(&format!(
                "SELECT seq, uid, 0 FROM items WHERE seq > ?1 AND seq <= ?4 AND library_id IN ({libs})
                 UNION ALL SELECT seq, uid, 1 FROM tombstones WHERE seq > ?1 AND seq <= ?4 AND ?3 = 0
                 ORDER BY 1 LIMIT ?2"
            ))?;
            let page: Vec<(i64, String, bool)> = st
                .query_map(params![since, limit, reset as i64, top], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<Result<_, _>>()?;
            let more = page.len() as i64 == limit;
            // A phone already past `top` comes back to it, so nothing new goes by it again.
            let next = if more {
                page.last().map(|p| p.0).unwrap_or(since)
            } else {
                top
            };
            let (dels, adds): (Vec<_>, Vec<_>) = page.into_iter().partition(|p| p.2);
            let uids: Vec<String> = adds.into_iter().map(|p| p.1).collect();
            let items = cache::items_by_uids(c, uid, &libs, &uids)?;
            Ok(ChangesResponse {
                cache_id,
                reset,
                items,
                deleted: dels.into_iter().map(|d| d.1).collect(),
                next,
                more,
            })
        })
        .await?;
    Ok(Json(resp))
}

// ---------------------------------------------------------------------------
// Timeline
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct TimelineQ {
    device: Option<i64>,
    kind: Option<String>,
}

impl TimelineQ {
    fn filter(&self) -> Filter {
        Filter {
            kind: match self.kind.as_deref() {
                Some("image") => Some(MediaKind::Image),
                Some("video") => Some(MediaKind::Video),
                _ => None,
            },
            device: self.device,
        }
    }
}

async fn buckets(
    State(app): S,
    caller: Caller,
    Query(q): Query<TimelineQ>,
) -> ApiResult<Json<Buckets>> {
    let (libs, f) = (caller.lib_sql(), q.filter().sql());
    let buckets = app
        .cache
        .read(move |c| {
            let mut st = c.prepare(&format!(
                "SELECT i.month, COUNT(*), MAX(i.seq) FROM items i WHERE i.library_id IN ({libs}){f} GROUP BY i.month ORDER BY i.month DESC"
            ))?;
            let rows = st.query_map([], |r| Ok(Bucket { key: r.get(0)?, count: r.get::<_, i64>(1)? as u64, v: r.get(2)? }))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    Ok(Json(Buckets { buckets }))
}

async fn bucket(
    State(app): S,
    caller: Caller,
    Path(key): Path<String>,
    Query(q): Query<TimelineQ>,
) -> ApiResult<Json<ItemList>> {
    if key.len() != 7 || !key.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return Err(AppError::bad("Bucket keys look like 2026-11."));
    }
    let (uid, libs, f) = (caller.user.id, caller.lib_sql(), q.filter().sql());
    let items = app
        .cache
        .read(move |c| {
            cache::query(
                c,
                uid,
                &format!("i.month = ?2 AND i.library_id IN ({libs}){f}"),
                &[&key],
                "ORDER BY i.taken_at DESC, i.uid",
            )
        })
        .await?;
    Ok(Json(ItemList { items }))
}

// ---------------------------------------------------------------------------
// Folders
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct FoldersQ {
    library_id: Option<i64>,
    #[serde(default)]
    dir: String,
}

async fn folders(
    State(app): S,
    caller: Caller,
    Query(q): Query<FoldersQ>,
) -> ApiResult<Json<FolderListing>> {
    let Some(lib_id) = q.library_id else {
        // Top level: one folder per library.
        let libs: Vec<library::Library> = app.state.read(library::all).await?;
        let libs_sql = caller.lib_sql();
        let stats: HashMap<i64, LibStat> = app
            .cache
            .read(move |c| {
                let mut st = c.prepare(&format!(
                    "SELECT library_id, COUNT(*), uid, thumb_v, MAX(taken_at) FROM items WHERE library_id IN ({libs_sql}) GROUP BY library_id"
                ))?;
                let rows = st.query_map([], |r| {
                    Ok((r.get::<_, i64>(0)?, (r.get::<_, i64>(1)? as u64, r.get(2)?, r.get::<_, Option<i64>>(3)?.map(|v| v as u32), r.get(4)?)))
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await?;
        let dirs = libs
            .iter()
            .filter(|l| caller.can_see(l.id))
            .map(|l| {
                let s = stats.get(&l.id).cloned().unwrap_or((0, None, None, None));
                DirSummary {
                    name: l.name.clone(),
                    dir: format!("#{}", l.id),
                    count: s.0,
                    cover: s.1,
                    cover_thumb_v: s.2,
                    latest: s.3,
                }
            })
            .collect();
        return Ok(Json(FolderListing {
            library_id: None,
            dir: String::new(),
            crumbs: vec![],
            dirs,
            items: vec![],
        }));
    };
    caller.check_lib(lib_id)?;
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .ok_or_else(|| AppError::not_found("No such library."))?;
    let dir = library::norm_rel(&q.dir);
    library::safe_join(&lib.path, &dir)?;
    let uid = caller.user.id;
    let d2 = dir.clone();
    let (dirs, items) = app
        .cache
        .read(move |c| {
            // Newest item and count per folder below `dir`, rolled up to the direct children.
            let mut st = c.prepare(&format!(
                "SELECT i.dir, COUNT(*), i.uid, i.thumb_v, MAX(i.taken_at) FROM items i
                 WHERE i.library_id = ?1 AND {} GROUP BY i.dir",
                cache::under(&d2, "?2")
            ))?;
            let rows: Vec<(String, u64, String, u32, i64)> = st
                .query_map(params![lib_id, d2], |r| {
                    Ok((
                        r.get(0)?,
                        r.get::<_, i64>(1)? as u64,
                        r.get(2)?,
                        r.get::<_, i64>(3)? as u32,
                        r.get(4)?,
                    ))
                })?
                .collect::<Result<_, _>>()?;
            let prefix = if d2.is_empty() {
                String::new()
            } else {
                format!("{d2}/")
            };
            let mut children: HashMap<String, DirSummary> = HashMap::new();
            for (d, n, cover, v, latest) in rows {
                if d == d2 {
                    continue;
                }
                let Some(rest) = d.strip_prefix(&prefix) else {
                    continue;
                };
                let child = rest.split('/').next().unwrap_or(rest).to_string();
                let e = children.entry(child.clone()).or_insert_with(|| DirSummary {
                    name: child.clone(),
                    dir: format!("{prefix}{child}"),
                    count: 0,
                    cover: None,
                    cover_thumb_v: None,
                    latest: None,
                });
                e.count += n;
                if e.latest.is_none_or(|l| latest > l) {
                    e.latest = Some(latest);
                    e.cover = Some(cover);
                    e.cover_thumb_v = Some(v);
                }
            }
            let mut dirs: Vec<DirSummary> = children.into_values().collect();
            dirs.sort_by_key(|d| d.name.to_lowercase());
            let items = cache::query(
                c,
                uid,
                "i.library_id = ?2 AND i.dir = ?3",
                &[&lib_id, &d2],
                "ORDER BY i.taken_at DESC, i.uid",
            )?;
            Ok((dirs, items))
        })
        .await?;
    let mut crumbs = vec![Crumb {
        name: lib.name.clone(),
        dir: String::new(),
    }];
    let mut acc = String::new();
    for seg in dir.split('/').filter(|s| !s.is_empty()) {
        acc = if acc.is_empty() {
            seg.to_string()
        } else {
            format!("{acc}/{seg}")
        };
        crumbs.push(Crumb {
            name: seg.to_string(),
            dir: acc.clone(),
        });
    }
    Ok(Json(FolderListing {
        library_id: Some(lib_id),
        dir,
        crumbs,
        dirs,
        items,
    }))
}

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

async fn item_detail(
    State(app): S,
    caller: Caller,
    Path(uid): Path<String>,
) -> ApiResult<Json<ItemDetail>> {
    let (user, libs) = (caller.user.id, caller.lib_sql());
    let u2 = uid.clone();
    let row = app
        .cache
        .read(move |c| {
            let Some(item) = cache::item(c, user, &libs, &u2)? else {
                return Ok(None);
            };
            let extra: (
                String,
                i64,
                String,
                Option<String>,
                Option<f64>,
                Option<f64>,
            ) = c.query_row(
                "SELECT name, mtime, date_source, camera, lat, lon FROM items WHERE uid = ?1",
                [&u2],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )?;
            let mut st = c.prepare("SELECT album_id FROM st.album_items WHERE uid = ?1")?;
            let albums: Vec<String> = st
                .query_map([&u2], |r| r.get::<_, i64>(0))?
                .map(|r| r.map(|i| format!("c{i}")))
                .collect::<Result<_, _>>()?;
            Ok(Some((item, extra, albums)))
        })
        .await?;
    let Some((item, (name, mtime, date_source, camera, lat, lon), mut album_ids)) = row else {
        return Err(AppError::not_found("That photo isn't there anymore."));
    };
    let (lib_id, origin) = (item.library_id, item.origin_device);
    let (library_name, origin_device_name) = app
        .state
        .read(move |c| {
            let l: Option<String> = c
                .query_row("SELECT name FROM libraries WHERE id = ?1", [lib_id], |r| {
                    r.get(0)
                })
                .optional()?;
            let d: Option<String> = match origin {
                Some(d) => c
                    .query_row("SELECT name FROM devices WHERE id = ?1", [d], |r| r.get(0))
                    .optional()?,
                None => None,
            };
            Ok((l.unwrap_or_default(), d))
        })
        .await?;
    if let Some(fa) = albums::folder_album_id(item.library_id, &item.path) {
        album_ids.push(fa);
    }
    Ok(Json(ItemDetail {
        item,
        name,
        library_name,
        modified_at: mtime,
        date_source,
        camera,
        lat,
        lon,
        origin_device_name,
        album_ids,
    }))
}

#[derive(Deserialize)]
struct SearchQ {
    #[serde(default)]
    q: String,
    from: Option<i64>,
    to: Option<i64>,
    kind: Option<String>,
    limit: Option<u32>,
}

async fn search(
    State(app): S,
    caller: Caller,
    Query(q): Query<SearchQ>,
) -> ApiResult<Json<SearchResults>> {
    let term = q.q.trim().to_string();
    let limit = q.limit.unwrap_or(500).min(2000) as i64;
    let (uid, libs) = (caller.user.id, caller.lib_sql());
    let kind = match q.kind.as_deref() {
        Some("image") => " AND i.kind = 1",
        Some("video") => " AND i.kind = 2",
        _ => "",
    };
    let (from, to) = (q.from.unwrap_or(i64::MIN), q.to.unwrap_or(i64::MAX));
    let res = app
        .cache
        .read(move |c| {
            let like = format!("%{}%", term.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            // The names are looked through in the index of paths, which is a fraction of the table.
            let named = if term.is_empty() {
                format!("i.library_id IN ({libs}) AND ?2 = '%%'")
            } else {
                format!("i.rowid IN (SELECT rowid FROM items WHERE library_id IN ({libs}) AND path LIKE ?2 ESCAPE '\\')")
            };
            let items = cache::query(
                c,
                uid,
                &format!("{named} AND i.taken_at >= ?3 AND i.taken_at <= ?4{kind}"),
                &[&like, &from, &to],
                &format!("ORDER BY i.taken_at DESC LIMIT {limit}"),
            )?;
            let mut st = c.prepare(&format!(
                "SELECT library_id, dir, COUNT(*) FROM items WHERE library_id IN ({libs}) AND ?1 != '%%' AND dir LIKE ?1 ESCAPE '\\'
                 GROUP BY library_id, dir ORDER BY COUNT(*) DESC LIMIT 50"
            ))?;
            let dirs = st
                .query_map([&like], |r| Ok(SearchDir { library_id: r.get(0)?, dir: r.get(1)?, count: r.get::<_, i64>(2)? as u64 }))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(SearchResults { items, dirs })
        })
        .await?;
    Ok(Json(res))
}

async fn favorites(State(app): S, caller: Caller) -> ApiResult<Json<ItemList>> {
    let (uid, libs) = (caller.user.id, caller.lib_sql());
    let items = app
        .cache
        .read(move |c| {
            cache::query(
                c,
                uid,
                &format!("f.uid IS NOT NULL AND i.library_id IN ({libs})"),
                &[],
                "ORDER BY i.taken_at DESC",
            )
        })
        .await?;
    Ok(Json(ItemList { items }))
}

async fn set_fav(app: &Arc<App>, caller: &Caller, uid: String, on: bool) -> ApiResult<StatusCode> {
    let (user, libs) = (caller.user.id, caller.lib_sql());
    let u2 = uid.clone();
    if app
        .cache
        .read(move |c| cache::item(c, user, &libs, &u2))
        .await?
        .is_none()
    {
        return Err(AppError::not_found("That photo isn't there anymore."));
    }
    let u3 = uid.clone();
    app.state
        .write(move |c| {
            if on {
                c.execute(
                    "INSERT OR IGNORE INTO favorites(user_id, uid, created_at) VALUES (?1, ?2, ?3)",
                    params![user, u3, now_ms()],
                )?;
            } else {
                c.execute(
                    "DELETE FROM favorites WHERE user_id = ?1 AND uid = ?2",
                    params![user, u3],
                )?;
            }
            Ok(())
        })
        .await?;
    // Bump the item so phones pick up the new heart on their next sync.
    let app2 = app.clone();
    app.cache
        .write(move |c| {
            Ok(c.execute(
                "UPDATE items SET seq = ?2 WHERE uid = ?1",
                params![uid, app2.next_seq()],
            )?)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn favorite_on(
    State(app): S,
    caller: Caller,
    Path(uid): Path<String>,
) -> ApiResult<StatusCode> {
    set_fav(&app, &caller, uid, true).await
}

async fn favorite_off(
    State(app): S,
    caller: Caller,
    Path(uid): Path<String>,
) -> ApiResult<StatusCode> {
    set_fav(&app, &caller, uid, false).await
}

// ---------------------------------------------------------------------------
// Media bytes
// ---------------------------------------------------------------------------

/// Looks up an item the caller may see.
pub async fn visible_file(
    app: &Arc<App>,
    caller: &Caller,
    uid: &str,
) -> ApiResult<cache::ItemFile> {
    let u2 = uid.to_string();
    let f = app
        .cache
        .read(move |c| cache::item_file(c, &u2))
        .await?
        .ok_or_else(|| AppError::not_found("That photo isn't there anymore."))?;
    caller.check_lib(f.library_id)?;
    Ok(f)
}

/// Looks up an item the caller may see, plus its library.
pub async fn visible_item(
    app: &Arc<App>,
    caller: &Caller,
    uid: &str,
) -> ApiResult<(cache::ItemFile, library::Library)> {
    let f = visible_file(app, caller, uid).await?;
    let lib = library_of(app, &f).await?;
    Ok((f, lib))
}

pub async fn library_of(app: &Arc<App>, f: &cache::ItemFile) -> ApiResult<library::Library> {
    let lib_id = f.library_id;
    app.state
        .read(move |c| library::load(c, lib_id))
        .await?
        .ok_or_else(|| AppError::not_found("Library gone."))
}

/// Grid thumbnail for an item (shared by the API and share pages).
pub async fn thumb_response(app: &Arc<App>, f: &cache::ItemFile) -> ApiResult<Response> {
    let fmt = app.settings().thumbs.format;
    let path = app.media.thumb_path(&f.uid, fmt);
    if f.work == 0
        && let Some(r) = media::cached(&path, fmt).await
    {
        return Ok(r);
    }
    match scanner::thumb_now(app, &f.uid).await {
        Ok(Some(p)) => Ok(media::serve_cached(&p, fmt).await),
        Ok(None) => Err(AppError::not_found("No thumbnail for that file.")),
        Err(e) if crate::crypto::is_locked_any(&e) => Ok(media::locked_image()),
        Err(e) => Err(e.into()),
    }
}

/// Viewer preview at a standard size, made on first request and kept under the cache cap.
pub async fn preview_response(
    app: &Arc<App>,
    f: &cache::ItemFile,
    lib: &library::Library,
    want: u32,
) -> ApiResult<Response> {
    let size = media::preview_size(want);
    let fmt = app.settings().thumbs.format;
    let out = app.media.preview_path(&f.uid, size, f.thumb_v, fmt);
    let r = match media::cached(&out, fmt).await {
        Some(r) => r,
        None => {
            if !lib.online() {
                return Err(AppError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    codes::LIBRARY_OFFLINE,
                    "That drive isn't connected.",
                ));
            }
            let src = library::safe_join(&lib.path, &f.path)?;
            if let Err(e) = app.media.render(&src, media::spec(app, size), &out).await {
                if crate::crypto::is_locked_any(&e) {
                    return Ok(media::locked_image());
                }
                tracing::info!("preview {}: {e:#}", f.uid);
                return Err(AppError::not_found("That file can't be previewed."));
            }
            media::serve_cached(&out, fmt).await
        }
    };
    // Noted on the side, to the hour: showing a picture doesn't wait for whatever is writing.
    let (app, uid) = (app.clone(), f.uid.clone());
    tokio::spawn(async move {
        let bytes = tokio::fs::metadata(&out).await.map_or(0, |m| m.len()) as i64;
        app.cache
            .write(move |c| {
                Ok(c.execute(
                    "INSERT INTO previews(uid, size, bytes, last_access) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(uid, size) DO UPDATE SET bytes = excluded.bytes, last_access = excluded.last_access
                       WHERE bytes != excluded.bytes OR last_access < excluded.last_access - 3600000",
                    params![uid, size, bytes, now_ms()],
                )?)
            })
            .await
    });
    Ok(r)
}

async fn thumb(State(app): S, caller: Caller, Path(uid): Path<String>) -> ApiResult<Response> {
    let f = visible_file(&app, &caller, &uid).await?;
    thumb_response(&app, &f).await
}

#[derive(Deserialize)]
struct PreviewQ {
    size: Option<u32>,
}

async fn preview(
    State(app): S,
    caller: Caller,
    Path(uid): Path<String>,
    Query(q): Query<PreviewQ>,
) -> ApiResult<Response> {
    let (f, lib) = visible_item(&app, &caller, &uid).await?;
    preview_response(&app, &f, &lib, q.size.unwrap_or(1600)).await
}

#[derive(Deserialize)]
struct OriginalQ {
    download: Option<u8>,
}

async fn original(
    State(app): S,
    caller: Caller,
    Path(uid): Path<String>,
    Query(q): Query<OriginalQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (f, lib) = visible_item(&app, &caller, &uid).await?;
    if !lib.online() {
        return Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            codes::LIBRARY_OFFLINE,
            "That drive isn't connected.",
        ));
    }
    let path = library::safe_join(&lib.path, &f.path)?;
    Ok(media::serve_original(&path, &headers, q.download == Some(1), &f.name).await)
}

// ---------------------------------------------------------------------------
// Backup (device token)
// ---------------------------------------------------------------------------

async fn backup_check(
    State(app): S,
    Device(caller): Device,
    Json(req): Json<CheckRequest>,
) -> ApiResult<Json<CheckResponse>> {
    Ok(Json(ingest::check(&app, &caller, req).await?))
}

async fn backup_start(
    State(app): S,
    Device(caller): Device,
    Json(req): Json<UploadStart>,
) -> ApiResult<Json<UploadState>> {
    Ok(Json(ingest::start_backup(&app, &caller, req).await?))
}

#[derive(Deserialize)]
pub struct OffsetQ {
    pub offset: u64,
}

async fn backup_chunk(
    State(app): S,
    Device(caller): Device,
    Path(id): Path<String>,
    Query(q): Query<OffsetQ>,
    body: bytes::Bytes,
) -> ApiResult<Json<UploadState>> {
    Ok(Json(
        ingest::chunk(&app, &caller, &id, "backup", q.offset, body).await?,
    ))
}

async fn backup_commit(
    State(app): S,
    Device(caller): Device,
    Path(id): Path<String>,
) -> ApiResult<Json<CommitResult>> {
    ingest::to_the_end(&id.clone(), async move {
        ingest::commit_backup(&app, &caller, &id).await.map(Json)
    })
    .await
}

async fn backup_verify(
    State(app): S,
    Device(caller): Device,
    Json(req): Json<VerifyRequest>,
) -> ApiResult<Json<VerifyResponse>> {
    Ok(Json(ingest::verify(&app, &caller, req).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppConfig;

    async fn sync(app: &Arc<App>, caller: &Caller, cache_id: &str, since: i64) -> ChangesResponse {
        let q = ChangesQ {
            cache_id: cache_id.into(),
            since,
            limit: None,
        };
        changes(State(app.clone()), caller.clone(), Query(q))
            .await
            .unwrap()
            .0
    }

    /// Searching finds names and folders in the libraries the caller sees, and `%` and `_` as they are.
    #[tokio::test]
    async fn search_finds_names_folders_and_dates() {
        let e = crate::ingest::props::env().await;
        for f in [
            "2024/Lake trip/IMG_20240601_120000.jpg",
            "2025/IMG_20250601_120000.jpg",
            "2025/100%.jpg",
        ] {
            let p = e.lib.path.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, f).unwrap();
            scanner::index_one(&e.app, &e.lib, f, None).await.unwrap();
        }
        let find = async |caller: &Caller, q: &str, from: Option<i64>| -> Vec<String> {
            let q = SearchQ {
                q: q.into(),
                from,
                to: None,
                kind: None,
                limit: None,
            };
            let r = search(State(e.app.clone()), caller.clone(), Query(q)).await;
            let mut found: Vec<_> = r.unwrap().0.items.into_iter().map(|i| i.path).collect();
            found.sort();
            found
        };
        let me = &e.caller;
        assert_eq!(find(me, "lake", None).await.len(), 1);
        assert_eq!(
            find(me, "img_2025", None).await,
            ["2025/IMG_20250601_120000.jpg"]
        );
        assert_eq!(find(me, "0%", None).await, ["2025/100%.jpg"]);
        assert_eq!(find(me, "", None).await.len(), 3);
        let y2025 = Some(1_735_689_600_000);
        assert_eq!(
            find(me, "img", y2025).await,
            ["2025/IMG_20250601_120000.jpg"]
        );
        let stranger = Caller {
            libs: vec![],
            ..e.caller.clone()
        };
        assert!(find(&stranger, "img", None).await.is_empty());
    }

    /// A file seen again unchanged uses up numbers but saves none, and a restart counts on from
    /// what is saved: a phone told a position past that would skip the next photo for good.
    #[tokio::test]
    async fn a_restart_never_hides_new_photos_from_a_phone() {
        let e = crate::ingest::props::env().await;
        std::fs::write(e.lib.path.join("a.jpg"), b"a").unwrap();
        scanner::index_one(&e.app, &e.lib, "a.jpg", None)
            .await
            .unwrap();
        let first = sync(&e.app, &e.caller, "", 0).await;
        assert_eq!(first.items.len(), 1);
        // A folder event re-reads every file in it.
        for _ in 0..3 {
            scanner::index_one(&e.app, &e.lib, "a.jpg", None)
                .await
                .unwrap();
        }
        let second = sync(&e.app, &e.caller, &first.cache_id, first.next).await;
        assert!(!second.reset && second.items.is_empty());

        let app = App::open(AppConfig {
            data_dir: e.dir.path().join("data"),
            cache_dir: None,
            install_dir: None,
            supervised: false,
            listen: "127.0.0.1:0".parse().unwrap(),
            worker_program: e.dir.path().join("no-worker.exe"),
        })
        .await
        .unwrap();
        std::fs::write(e.lib.path.join("b.jpg"), b"b").unwrap();
        scanner::index_one(&app, &e.lib, "b.jpg", None)
            .await
            .unwrap();
        let third = sync(&app, &e.caller, &second.cache_id, second.next).await;
        let got: Vec<&str> = third.items.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(got, ["b.jpg"]);

        // A phone already past what is saved comes back to it.
        let ahead = sync(&app, &e.caller, &third.cache_id, third.next + 1000).await;
        assert_eq!(ahead.next, third.next);
    }
}
