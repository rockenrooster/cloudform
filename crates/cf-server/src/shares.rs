//! Share links: anyone with the link opens it in a browser, no account or app.

use std::io::Write;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use base64::Engine;
use cf_proto::*;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use crate::app::{App, random_token};
use crate::auth::{Caller, ClientInfo, hash_password};
use crate::cache::{self, ItemFile};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, safe_join};
use crate::{albums, ingest, library_api, media, net, templates};

type S = State<Arc<App>>;

pub fn api_routes() -> Router<Arc<App>> {
    Router::new()
        .route("/shares", get(list).post(create))
        .route("/shares/{id}", patch(update).delete(revoke))
        .route("/shares/{id}/uploads", get(uploads_log))
}

pub fn public_routes() -> Router<Arc<App>> {
    Router::new()
        .route("/s/{token}", get(page))
        .route("/s/{token}/unlock", post(unlock))
        .route("/s/{token}/t/{uid}", get(s_thumb))
        .route("/s/{token}/p/{uid}", get(s_preview))
        .route("/s/{token}/o/{uid}", get(s_original))
        .route("/s/{token}/file", get(s_file))
        .route("/s/{token}/f", get(s_folder_file))
        .route("/s/{token}/ft", get(s_folder_picture))
        .route("/s/{token}/zip", get(s_zip))
        .route("/s/{token}/u", post(drop_start))
        .route(
            "/s/{token}/u/{id}",
            put(drop_chunk).layer(DefaultBodyLimit::max(9 * 1024 * 1024)),
        )
        .route("/s/{token}/u/{id}/commit", post(drop_commit))
        .route("/_cf/{asset}", get(asset))
}

#[derive(Clone, Debug)]
struct Share {
    id: i64,
    token: String,
    owner_id: i64,
    target: ShareTarget,
    title: String,
    password_hash: Option<String>,
    expires_at: Option<i64>,
    allow_download: bool,
    show_location: bool,
    created_at: i64,
    revoked: bool,
    views: u64,
    downloads: u64,
    /// Upload links.
    note: Option<String>,
    max_bytes: Option<u64>,
    per_person: bool,
    received_files: u64,
    received_bytes: u64,
    last_received_at: Option<i64>,
    /// Folder links: people may add files too.
    allow_upload: bool,
}

fn row_share(r: &rusqlite::Row<'_>) -> rusqlite::Result<Share> {
    let target: String = r.get(3)?;
    Ok(Share {
        id: r.get(0)?,
        token: r.get(1)?,
        owner_id: r.get(2)?,
        target: serde_json::from_str(&target).unwrap_or(ShareTarget::Items { uids: vec![] }),
        title: r.get(4)?,
        password_hash: r.get(5)?,
        expires_at: r.get(6)?,
        allow_download: r.get(7)?,
        show_location: r.get(8)?,
        created_at: r.get(9)?,
        revoked: r.get::<_, Option<i64>>(10)?.is_some(),
        views: r.get::<_, i64>(11)? as u64,
        downloads: r.get::<_, i64>(12)? as u64,
        note: r.get(13)?,
        max_bytes: r.get::<_, Option<i64>>(14)?.map(|b| b as u64),
        per_person: r.get(15)?,
        received_files: r.get::<_, i64>(16)? as u64,
        received_bytes: r.get::<_, i64>(17)? as u64,
        last_received_at: r.get(18)?,
        allow_upload: r.get(19)?,
    })
}

const SHARE_COLS: &str = "id, token, owner_id, target, title, password_hash, expires_at, allow_download, show_location, created_at, revoked_at, views, downloads,
    note, max_bytes, per_person, received_files, received_bytes, last_received_at, allow_upload";

/// The owner's view of the library: a share never shows more than its owner could see.
async fn owner_caller(app: &Arc<App>, owner_id: i64) -> ApiResult<Option<Caller>> {
    let row = app
        .state
        .read(move |c| {
            let Some(u) = crate::auth::load_user(c, owner_id)? else {
                return Ok(None);
            };
            if u.disabled {
                return Ok(None);
            }
            let libs = crate::auth::granted_libraries(c, &u)?;
            Ok(Some((u, libs)))
        })
        .await?;
    Ok(row.map(|(user, libs)| Caller {
        user,
        device_id: None,
        session_id: None,
        client: net::Client {
            ip: std::net::IpAddr::from([127, 0, 0, 1]),
            home: false,
            https: false,
        },
        libs,
        trueform: false,
    }))
}

async fn share_items(app: &Arc<App>, s: &Share, owner: &Caller) -> ApiResult<Vec<ItemSummary>> {
    let (uid, libs) = (owner.user.id, owner.lib_sql());
    match &s.target {
        ShareTarget::Items { .. } => {
            let sid = s.id;
            Ok(app
                .cache
                .read(move |c| {
                    cache::query(
                        c,
                        uid,
                        &format!("i.uid IN (SELECT uid FROM st.share_items WHERE share_id = ?2) AND i.library_id IN ({libs})"),
                        &[&sid],
                        "ORDER BY i.taken_at DESC",
                    )
                })
                .await?)
        }
        ShareTarget::Album { album_id } => albums::album_items(app, owner, album_id).await,
        ShareTarget::Folder { library_id, dir } => {
            owner.check_lib(*library_id)?;
            let (lib, dir) = (*library_id, library::norm_rel(dir));
            Ok(app
                .cache
                .read(move |c| {
                    cache::query(
                        c,
                        uid,
                        &format!("i.library_id = ?2 AND {}", cache::under(&dir, "?3")),
                        &[&lib, &dir],
                        "ORDER BY i.taken_at DESC",
                    )
                })
                .await?)
        }
        ShareTarget::File { .. } | ShareTarget::Drop { .. } => Ok(vec![]),
    }
}

async fn item_in_share(
    app: &Arc<App>,
    s: &Share,
    owner: &Caller,
    uid: &str,
) -> ApiResult<(ItemFile, library::Library)> {
    let f = file_in_share(app, s, owner, uid).await?;
    let lib = library_api::library_of(app, &f).await?;
    Ok((f, lib))
}

async fn file_in_share(
    app: &Arc<App>,
    s: &Share,
    owner: &Caller,
    uid: &str,
) -> ApiResult<ItemFile> {
    let f = library_api::visible_file(app, owner, uid).await?;
    let ok = match &s.target {
        ShareTarget::Items { .. } => {
            let (sid, u) = (s.id, uid.to_string());
            app.state
                .read(move |c| {
                    Ok(c.query_row(
                        "SELECT 1 FROM share_items WHERE share_id = ?1 AND uid = ?2",
                        params![sid, u],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some())
                })
                .await?
        }
        ShareTarget::Album { album_id } => match album_id
            .strip_prefix('c')
            .and_then(|n| n.parse::<i64>().ok())
        {
            Some(n) => {
                let u = uid.to_string();
                app.state
                    .read(move |c| {
                        Ok(c.query_row(
                            "SELECT 1 FROM album_items WHERE album_id = ?1 AND uid = ?2",
                            params![n, u],
                            |_| Ok(()),
                        )
                        .optional()?
                        .is_some())
                    })
                    .await?
            }
            None => {
                albums::folder_album_id(f.library_id, &f.path).as_deref() == Some(album_id.as_str())
            }
        },
        ShareTarget::Folder { library_id, dir } => {
            let d = library::norm_rel(dir);
            f.library_id == *library_id && (d.is_empty() || f.path.starts_with(&format!("{d}/")))
        }
        ShareTarget::File { .. } | ShareTarget::Drop { .. } => false,
    };
    if !ok {
        return Err(AppError::not_found("That isn't part of this share."));
    }
    Ok(f)
}

async fn share_info(
    app: &Arc<App>,
    s: &Share,
    headers: &HeaderMap,
    client: &net::Client,
) -> ApiResult<ShareInfo> {
    let base = net::link_base_url(app, headers, client);
    let (count, cover, cover_v) = match owner_caller(app, s.owner_id).await? {
        Some(owner) => {
            let items = share_items(app, s, &owner).await.unwrap_or_default();
            let c = if matches!(s.target, ShareTarget::File { .. }) {
                1
            } else if matches!(s.target, ShareTarget::Drop { .. }) {
                s.received_files
            } else if let Some((lib, dir)) = files_folder(app, s, &owner).await? {
                // A Files folder: what's in it at the top.
                safe_join(&lib.path, &dir)
                    .ok()
                    .and_then(|p| std::fs::read_dir(p).ok())
                    .map(|rd| {
                        rd.flatten()
                            .filter(|e| {
                                !(dir.is_empty()
                                    && e.file_name().eq_ignore_ascii_case(library::INTERNAL))
                            })
                            .count() as u64
                    })
                    .unwrap_or(0)
            } else {
                items.len() as u64
            };
            (
                c,
                items.first().map(|i| i.uid.clone()),
                items.first().map(|i| i.thumb_v),
            )
        }
        None => (0, None, None),
    };
    Ok(ShareInfo {
        id: s.id,
        url: format!("{base}/s/{}", s.token),
        token: s.token.clone(),
        target: s.target.clone(),
        title: s.title.clone(),
        has_password: s.password_hash.is_some(),
        expires_at: s.expires_at,
        allow_download: s.allow_download,
        show_location: s.show_location,
        created_at: s.created_at,
        views: s.views,
        downloads: s.downloads,
        revoked: s.revoked,
        count,
        cover,
        cover_thumb_v: cover_v,
        note: s.note.clone(),
        max_bytes: s.max_bytes,
        per_person: s.per_person,
        received_files: s.received_files,
        received_bytes: s.received_bytes,
        last_received_at: s.last_received_at,
        allow_upload: s.allow_upload,
    })
}

// ---------------------------------------------------------------------------
// Owner API
// ---------------------------------------------------------------------------

async fn list(
    State(app): S,
    caller: Caller,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<ShareInfo>>> {
    let uid = caller.user.id;
    let shares: Vec<Share> = app
        .state
        .read(move |c| {
            let mut st = c.prepare(&format!(
                "SELECT {SHARE_COLS} FROM shares WHERE owner_id = ?1 ORDER BY created_at DESC"
            ))?;
            let rows = st.query_map([uid], row_share)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut out = vec![];
    for s in &shares {
        out.push(share_info(&app, s, &headers, &caller.client).await?);
    }
    Ok(Json(out))
}

/// `video`: it's of one video.
fn default_title(t: &ShareTarget, video: bool) -> String {
    match t {
        ShareTarget::Items { .. } if video => "A video".into(),
        ShareTarget::Items { uids } if uids.len() == 1 => "A photo".into(),
        ShareTarget::Items { uids } => format!("{} photos", uids.len()),
        ShareTarget::Album { .. } => "An album".into(),
        ShareTarget::Folder { dir, .. } => dir
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("A folder")
            .to_string(),
        ShareTarget::File { path, .. } => path.rsplit('/').next().unwrap_or("A file").to_string(),
        ShareTarget::Drop { dir, .. } => dir
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(|d| format!("Files for {d}"))
            .unwrap_or_else(|| "Send files".into()),
    }
}

async fn create(
    State(app): S,
    caller: Caller,
    headers: HeaderMap,
    Json(req): Json<ShareCreate>,
) -> ApiResult<Json<ShareInfo>> {
    // Validate the target against what the caller can see.
    let mut uids = vec![];
    let mut video = false;
    let mut title = req.title.clone().filter(|t| !t.trim().is_empty());
    match &req.target {
        ShareTarget::Items { uids: u } => {
            if u.is_empty() {
                return Err(AppError::bad("Pick something to share."));
            }
            let (user, libs, list) = (caller.user.id, caller.lib_sql(), u.clone());
            let items = app
                .cache
                .read(move |c| cache::items_by_uids(c, user, &libs, &list))
                .await?;
            video = matches!(items.as_slice(), [i] if i.kind == MediaKind::Video);
            uids = items.into_iter().map(|i| i.uid).collect();
            if uids.is_empty() {
                return Err(AppError::not_found("Those photos aren't there anymore."));
            }
        }
        ShareTarget::Album { album_id } => {
            albums::album_items(&app, &caller, album_id).await?;
            if title.is_none() {
                title = album_name(&app, &caller, album_id).await;
            }
        }
        ShareTarget::Folder { library_id, dir } => {
            caller.check_lib(*library_id)?;
            let lib_id = *library_id;
            let lib = app
                .state
                .read(move |c| library::load(c, lib_id))
                .await?
                .ok_or_else(|| AppError::not_found("No such library."))?;
            safe_join(&lib.path, dir)?;
        }
        ShareTarget::File { library_id, path } => {
            caller.check_lib(*library_id)?;
            let lib_id = *library_id;
            let lib = app
                .state
                .read(move |c| library::load(c, lib_id))
                .await?
                .ok_or_else(|| AppError::not_found("No such library."))?;
            if !safe_join(&lib.path, path)?.is_file() {
                return Err(AppError::not_found("That file doesn't exist."));
            }
        }
        ShareTarget::Drop { library_id, dir } => {
            caller.check_lib(*library_id)?;
            let lib_id = *library_id;
            let lib = app
                .state
                .read(move |c| library::load(c, lib_id))
                .await?
                .ok_or_else(|| AppError::not_found("No such library."))?;
            if !lib.writable {
                return Err(AppError::bad(
                    "That folder is read-only, so nothing can be sent into it.",
                ));
            }
            if !safe_join(&lib.path, dir)?.is_dir() {
                return Err(AppError::not_found("That folder doesn't exist."));
            }
        }
    }
    if req.allow_upload {
        check_uploads(&app, &req.target).await?;
    }
    let title = match title {
        Some(t) => t.trim().chars().take(120).collect(),
        None => default_title(&req.target, video),
    };
    let pw = match req.password.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => Some(hash_password(p)?),
        None => None,
    };
    let token = random_token(16); // 128 bits
    let target =
        serde_json::to_string(&req.target).map_err(|e| AppError::internal(e.to_string()))?;
    let note = clean_note(req.note.as_deref());
    let max_bytes = req.max_bytes.filter(|b| *b > 0).map(|b| b as i64);
    let owner = caller.user.id;
    let (t2, ti2) = (token.clone(), title.clone());
    let id = app
        .state
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO shares(token, owner_id, target, title, password_hash, expires_at, allow_download, show_location, created_at, note, max_bytes, per_person,
                                    allow_upload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![t2, owner, target, ti2, pw, req.expires_at, req.allow_download, req.show_location, now_ms(), note, max_bytes, req.per_person,
                        req.allow_upload],
            )?;
            let id = tx.last_insert_rowid();
            for u in &uids {
                tx.execute("INSERT OR IGNORE INTO share_items(share_id, uid) VALUES (?1, ?2)", params![id, u])?;
            }
            tx.commit()?;
            Ok(id)
        })
        .await?;
    app.audit(Some(owner), caller.client.ip, "share_created", title)
        .await;
    let s = load_share(&app, id).await?;
    Ok(Json(share_info(&app, &s, &headers, &caller.client).await?))
}

async fn album_name(app: &Arc<App>, caller: &Caller, album_id: &str) -> Option<String> {
    match album_id
        .strip_prefix('c')
        .and_then(|n| n.parse::<i64>().ok())
    {
        Some(n) => {
            let uid = caller.user.id;
            app.state
                .read(move |c| {
                    Ok(c.query_row(
                        "SELECT name FROM albums WHERE id = ?1 AND owner_id = ?2",
                        params![n, uid],
                        |r| r.get(0),
                    )
                    .optional()?)
                })
                .await
                .ok()
                .flatten()
        }
        None => album_id.rsplit('/').next().map(str::to_string),
    }
}

async fn load_share(app: &Arc<App>, id: i64) -> ApiResult<Share> {
    app.state
        .read(move |c| {
            Ok(c.query_row(
                &format!("SELECT {SHARE_COLS} FROM shares WHERE id = ?1"),
                [id],
                row_share,
            )
            .optional()?)
        })
        .await?
        .ok_or_else(|| AppError::not_found("No such share."))
}

/// A link the caller may revoke: their own, or anyone's for an admin.
async fn own_share(app: &Arc<App>, caller: &Caller, id: i64) -> ApiResult<Share> {
    let s = load_share(app, id).await?;
    if s.owner_id != caller.user.id && !caller.user.is_admin {
        return Err(AppError::not_found("No such share."));
    }
    Ok(s)
}

/// A link only its owner may change or read back: the answer carries its address, which opens
/// whatever it shares (an encrypted group's photos too), so not even an admin gets someone else's.
async fn my_share(app: &Arc<App>, caller: &Caller, id: i64) -> ApiResult<Share> {
    let s = load_share(app, id).await?;
    if s.owner_id != caller.user.id {
        return Err(AppError::not_found("No such share."));
    }
    Ok(s)
}

async fn update(
    State(app): S,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(p): Json<SharePatch>,
) -> ApiResult<Json<ShareInfo>> {
    let s = my_share(&app, &caller, id).await?;
    if p.allow_upload == Some(true) {
        check_uploads(&app, &s.target).await?;
    }
    let pw = match p.password.as_deref() {
        Some("") => Some(None),
        Some(x) => Some(Some(hash_password(x)?)),
        None => None,
    };
    app.state
        .write(move |c| {
            if let Some(t) = p.title.filter(|t| !t.trim().is_empty()) {
                c.execute(
                    "UPDATE shares SET title = ?2 WHERE id = ?1",
                    params![id, t.trim()],
                )?;
            }
            if let Some(pw) = pw {
                c.execute(
                    "UPDATE shares SET password_hash = ?2 WHERE id = ?1",
                    params![id, pw],
                )?;
            }
            if let Some(e) = p.expires_at {
                c.execute(
                    "UPDATE shares SET expires_at = ?2 WHERE id = ?1",
                    params![id, if e == 0 { None } else { Some(e) }],
                )?;
            }
            if let Some(d) = p.allow_download {
                c.execute(
                    "UPDATE shares SET allow_download = ?2 WHERE id = ?1",
                    params![id, d],
                )?;
            }
            if let Some(l) = p.show_location {
                c.execute(
                    "UPDATE shares SET show_location = ?2 WHERE id = ?1",
                    params![id, l],
                )?;
            }
            if let Some(n) = &p.note {
                c.execute(
                    "UPDATE shares SET note = ?2 WHERE id = ?1",
                    params![id, clean_note(Some(n))],
                )?;
            }
            if let Some(m) = p.max_bytes {
                c.execute(
                    "UPDATE shares SET max_bytes = ?2 WHERE id = ?1",
                    params![id, (m > 0).then_some(m as i64)],
                )?;
            }
            if let Some(pp) = p.per_person {
                c.execute(
                    "UPDATE shares SET per_person = ?2 WHERE id = ?1",
                    params![id, pp],
                )?;
            }
            if let Some(u) = p.allow_upload {
                c.execute(
                    "UPDATE shares SET allow_upload = ?2 WHERE id = ?1",
                    params![id, u],
                )?;
            }
            Ok(())
        })
        .await?;
    let s = load_share(&app, id).await?;
    Ok(Json(share_info(&app, &s, &headers, &caller.client).await?))
}

/// Only a folder link whose folder can be written to may take files.
async fn check_uploads(app: &Arc<App>, target: &ShareTarget) -> ApiResult<()> {
    let ShareTarget::Folder { library_id, .. } = target else {
        return Err(AppError::bad("Only links to a folder can take files."));
    };
    let lib_id = *library_id;
    let writable = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .is_some_and(|l| l.writable);
    if !writable {
        return Err(AppError::bad(
            "That folder is read-only, so nobody can add files to it.",
        ));
    }
    Ok(())
}

async fn revoke(State(app): S, caller: Caller, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let s = own_share(&app, &caller, id).await?;
    app.state
        .write(move |c| {
            Ok(c.execute(
                "UPDATE shares SET revoked_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?)
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "share_revoked",
        s.title,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Public pages
// ---------------------------------------------------------------------------

fn private_headers(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // A file shown in the tab keeps its own, sandboxing policy; pages get the share pages' one.
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(
        "default-src 'self'; img-src 'self' data: blob:; media-src 'self'; style-src 'self'; script-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    ));
    r
}

fn message(status: StatusCode, title: &str, text: &str) -> Response {
    private_headers((status, Html(templates::message_page(title, text))).into_response())
}

enum Gate {
    Open(Share, Caller),
    Locked(Share),
    Closed(Response),
}

fn unlock_cookie_name(s: &Share) -> String {
    format!("cf_share_{}", s.id)
}

/// Signed over the password as it is now, too: a new one locks out whoever had the old one.
fn unlock_value(app: &App, s: &Share, exp: i64) -> String {
    let pw = s.password_hash.as_deref().unwrap_or_default();
    let mac = blake3::keyed_hash(&app.secret, format!("share:{}:{exp}:{pw}", s.id).as_bytes());
    format!(
        "{exp}.{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(mac.as_bytes())
    )
}

fn unlocked(app: &App, s: &Share, headers: &HeaderMap) -> bool {
    let name = unlock_cookie_name(s);
    let val = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| {
            v.split(';').find_map(|kv| {
                let (k, val) = kv.trim().split_once('=')?;
                (k == name).then(|| val.to_string())
            })
        });
    let Some(val) = val else { return false };
    let Some((exp, _)) = val.split_once('.') else {
        return false;
    };
    let Ok(exp) = exp.parse::<i64>() else {
        return false;
    };
    exp > now_ms() && unlock_value(app, s, exp) == val
}

async fn gate(app: &Arc<App>, token: &str, headers: &HeaderMap) -> ApiResult<Gate> {
    let t = token.to_string();
    let s = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                &format!("SELECT {SHARE_COLS} FROM shares WHERE token = ?1"),
                [t],
                row_share,
            )
            .optional()?)
        })
        .await?;
    let Some(s) = s else {
        return Ok(Gate::Closed(message(
            StatusCode::NOT_FOUND,
            "Link not found",
            "This link doesn't exist. Check that you copied all of it.",
        )));
    };
    if s.revoked {
        return Ok(Gate::Closed(message(
            StatusCode::GONE,
            "Link turned off",
            "The person who shared this turned the link off.",
        )));
    }
    if s.expires_at.is_some_and(|e| e <= now_ms()) {
        return Ok(Gate::Closed(message(
            StatusCode::GONE,
            "Link expired",
            "This link has expired. Ask for a new one.",
        )));
    }
    let Some(owner) = owner_caller(app, s.owner_id).await? else {
        return Ok(Gate::Closed(message(
            StatusCode::GONE,
            "Link unavailable",
            "This link no longer works.",
        )));
    };
    if s.password_hash.is_some() && !unlocked(app, &s, headers) {
        return Ok(Gate::Locked(s));
    }
    Ok(Gate::Open(s, owner))
}

/// A place inside a shared Files folder, relative to the folder; a picture's size; `play=1` to
/// play a video or song instead of downloading it.
#[derive(Deserialize, Default)]
struct InQ {
    #[serde(default)]
    p: String,
    size: Option<u32>,
    play: Option<u8>,
}

/// A Folder link into a Files library: browsed as files (photo libraries show a gallery). Like
/// every link, it never shows more than its owner can see now.
async fn files_folder(
    app: &Arc<App>,
    s: &Share,
    owner: &Caller,
) -> ApiResult<Option<(library::Library, String)>> {
    let ShareTarget::Folder { library_id, dir } = &s.target else {
        return Ok(None);
    };
    let lib_id = *library_id;
    let lib = app.state.read(move |c| library::load(c, lib_id)).await?;
    let Some(lib) = lib.filter(|l| l.kind == library::Kind::Files) else {
        return Ok(None);
    };
    owner.check_lib(lib_id)?;
    Ok(Some((lib, library::norm_rel(dir))))
}

/// A place a link's visitor asks for that really is in the library: a junction or link inside the
/// shared folder mustn't lead anywhere else on the PC.
fn stays_inside(lib: &library::Library, p: &std::path::Path) -> ApiResult<()> {
    match (std::fs::canonicalize(&lib.path), std::fs::canonicalize(p)) {
        (Ok(root), Ok(real)) if real.starts_with(&root) => Ok(()),
        _ => Err(AppError::not_found("That isn't in this link.")),
    }
}

/// `sub` (inside the shared folder `dir`) as a path in the library.
fn inside(dir: &str, sub: &str) -> String {
    let sub = library::norm_rel(sub);
    match (dir.is_empty(), sub.is_empty()) {
        (_, true) => dir.to_string(),
        (true, false) => sub,
        (false, false) => format!("{dir}/{sub}"),
    }
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn folder_listing(
    app: &Arc<App>,
    s: &Share,
    lib: &library::Library,
    dir: &str,
    sub: &str,
    secure: bool,
) -> ApiResult<Response> {
    let sub = library::norm_rel(sub);
    let here = safe_join(&lib.path, &inside(dir, &sub))?;
    let at_root = dir.is_empty() && sub.is_empty();
    // Read on a blocking thread, like the signed-in Files list: a big folder on a slow drive
    // mustn't hold up other requests.
    let lib2 = lib.clone();
    let mut rows =
        tokio::task::spawn_blocking(move || -> ApiResult<Vec<(bool, String, u64, i64)>> {
            stays_inside(&lib2, &here)?;
            let rd = std::fs::read_dir(&here)
                .map_err(|_| AppError::not_found("That folder isn't in this link anymore."))?;
            Ok(rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if at_root && name.eq_ignore_ascii_case(library::INTERNAL) {
                        return None;
                    }
                    if e.file_type().ok()?.is_symlink() {
                        return None;
                    }
                    let md = e.metadata().ok()?;
                    Some((md.is_dir(), name, md.len(), crate::fsutil::mtime_ms(&md)))
                })
                .collect())
        })
        .await
        .map_err(|e| AppError::internal(e.to_string()))??;
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    let t = &s.token;
    let entries = rows
        .into_iter()
        .map(|(is_dir, name, len, mtime)| {
            let rel = if sub.is_empty() {
                name.clone()
            } else {
                format!("{sub}/{name}")
            };
            let picture = !is_dir && cf_media::kind_for(std::path::Path::new(&name)).is_some();
            let href = if is_dir {
                Some(format!("/s/{t}?p={}", enc(&rel)))
            } else if playable(std::path::Path::new(&name)) {
                Some(format!("/s/{t}/f?p={}&play=1", enc(&rel)))
            } else if s.allow_download {
                Some(format!("/s/{t}/f?p={}", enc(&rel)))
            } else if picture {
                Some(format!("/s/{t}/ft?p={}&size=1600&v={mtime}", enc(&rel)))
            } else {
                None
            };
            templates::FolderEntry {
                size: if is_dir {
                    String::new()
                } else {
                    templates::human_size(len)
                },
                open: !is_dir && href.is_some(),
                thumb: picture.then(|| format!("/s/{t}/ft?p={}&v={mtime}", enc(&rel))),
                href,
                dir: is_dir,
                name,
            }
        })
        .collect();
    let mut crumbs = vec![];
    if !sub.is_empty() {
        crumbs.push(templates::Crumb {
            name: s.title.clone(),
            href: format!("/s/{t}"),
        });
        let parts: Vec<&str> = sub.split('/').collect();
        for i in 0..parts.len() - 1 {
            crumbs.push(templates::Crumb {
                name: parts[i].to_string(),
                href: format!("/s/{t}?p={}", enc(&parts[..=i].join("/"))),
            });
        }
    }
    let heading = sub
        .rsplit('/')
        .next()
        .filter(|x| !x.is_empty())
        .unwrap_or(&s.title)
        .to_string();
    let server = app.settings().server_name;
    let html = templates::folder_page(templates::FolderPage {
        heading: &heading,
        crumbs,
        entries,
        allow_download: s.allow_download,
        zip: if sub.is_empty() {
            format!("/s/{t}/zip")
        } else {
            format!("/s/{t}/zip?p={}", enc(&sub))
        },
        server: &server,
        add: s.allow_upload.then_some(templates::AddFiles {
            token: t,
            p: &sub,
            secure,
        }),
    });
    Ok(private_headers(Html(html).into_response()))
}

/// A file inside a shared Files folder: shown in the tab when that's safe, else downloaded.
async fn s_folder_file(
    State(app): S,
    Path(token): Path<String>,
    Query(q): Query<InQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    let Some((lib, dir)) = files_folder(&app, &s, &owner).await? else {
        return Err(AppError::not_found("Not a folder link."));
    };
    let rel = library::norm_rel(&q.p);
    if rel.is_empty() {
        return Err(AppError::not_found("Pick a file."));
    }
    let p = safe_join(&lib.path, &inside(&dir, &rel))?;
    let play = q.play == Some(1) && playable(&p);
    if !s.allow_download && !play {
        return Err(AppError::forbidden(
            "Downloads are turned off for this link.",
        ));
    }
    if !p.is_file() {
        return Err(AppError::not_found("That file isn't in this link anymore."));
    }
    stays_inside(&lib, &p)?;
    if !play && !headers.contains_key(header::RANGE) {
        let sid = s.id;
        app.state
            .write(move |c| {
                Ok(c.execute(
                    "UPDATE shares SET downloads = downloads + 1 WHERE id = ?1",
                    [sid],
                )?)
            })
            .await?;
    }
    let name = rel.rsplit('/').next().unwrap_or("file").to_string();
    Ok(private_headers(
        serve_shared_file(&s, &p, &headers, false, &name).await,
    ))
}

/// A file a link hands out as it is, but a photo or video without its location unless the link
/// shows locations: the switch says so for every kind of link, files and folders too. Anything
/// else (a PDF, a text file) goes out untouched, with its own type and sandbox.
async fn serve_shared_file(
    s: &Share,
    p: &std::path::Path,
    headers: &HeaderMap,
    download: bool,
    name: &str,
) -> Response {
    if !s.show_location && cf_media::kind_for(p).is_some() {
        media::serve_without_location(p, headers, download, name).await
    } else {
        media::serve_original(p, headers, download, name).await
    }
}

/// How a link's file shows in a browser: a video or song plays (`video`, `audio`), a photo shows
/// as a picture (`image`), anything else (`None`) only downloads.
fn shown_as(p: &std::path::Path) -> Option<&'static str> {
    let (mime, _) = media::served_type(p);
    if mime.starts_with("video/") {
        Some("video")
    } else if mime.starts_with("audio/") {
        Some("audio")
    } else if cf_media::kind_for(p) == Some(MediaKind::Image) {
        Some("image")
    } else {
        None
    }
}

/// A video or song: it plays in the browser even when the link's downloads are off, like a photo
/// link's videos, and playing it isn't counted as a download.
fn playable(p: &std::path::Path) -> bool {
    matches!(shown_as(p), Some("video" | "audio"))
}

/// A File link's library and the file's path in it.
async fn file_link(
    app: &Arc<App>,
    s: &Share,
    owner: &Caller,
) -> ApiResult<Option<(library::Library, String)>> {
    let ShareTarget::File { library_id, path } = &s.target else {
        return Ok(None);
    };
    owner.check_lib(*library_id)?;
    let lib_id = *library_id;
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .ok_or_else(|| AppError::not_found("Gone."))?;
    Ok(Some((lib, path.clone())))
}

/// A picture of a photo or video: a file link's own, or one inside a shared Files folder.
async fn s_folder_picture(
    State(app): S,
    Path(token): Path<String>,
    Query(q): Query<InQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    let (lib, rel) = match file_link(&app, &s, &owner).await? {
        Some(f) => f,
        None => {
            let Some((lib, dir)) = files_folder(&app, &s, &owner).await? else {
                return Err(AppError::not_found("Not a folder link."));
            };
            let rel = inside(&dir, &q.p);
            stays_inside(&lib, &safe_join(&lib.path, &rel)?)?;
            (lib, rel)
        }
    };
    let r = crate::files::file_picture(&app, &lib, &rel, q.size.unwrap_or(360)).await?;
    Ok(private_headers(r))
}

async fn page(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Path(token): Path<String>,
    Query(q): Query<InQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = match gate(&app, &token, &headers).await? {
        Gate::Open(s, o) => (s, o),
        Gate::Locked(s) => {
            return Ok(private_headers(
                Html(templates::password_page(&s.title, &s.token, false)).into_response(),
            ));
        }
        Gate::Closed(r) => return Ok(r),
    };
    if let ShareTarget::Drop { .. } = &s.target {
        if !client.home && !client.https {
            return Ok(message(
                StatusCode::FORBIDDEN,
                "Use the https:// link",
                "This page came over plain HTTP, so files sent from it wouldn't be private. Open the link starting with https:// instead.",
            ));
        }
        let sid = s.id;
        app.state
            .write(move |c| {
                Ok(c.execute("UPDATE shares SET views = views + 1 WHERE id = ?1", [sid])?)
            })
            .await?;
        let server = app.settings().server_name;
        let left = s.max_bytes.map(|m| m.saturating_sub(s.received_bytes));
        return Ok(private_headers(
            Html(templates::drop_page(&templates::DropPage {
                title: &s.title,
                token: &s.token,
                note: s.note.as_deref(),
                left,
                per_person: s.per_person,
                server: &server,
            }))
            .into_response(),
        ));
    }
    let sid = s.id;
    if q.p.is_empty() {
        app.state
            .write(move |c| {
                Ok(c.execute("UPDATE shares SET views = views + 1 WHERE id = ?1", [sid])?)
            })
            .await?;
    }
    if let Some((lib, dir)) = files_folder(&app, &s, &owner).await? {
        return folder_listing(&app, &s, &lib, &dir, &q.p, client.home || client.https).await;
    }
    let base = net::base_url(&app, &headers, &client);
    let server = app.settings().server_name;
    if let ShareTarget::File { library_id, path } = &s.target {
        let lib_id = *library_id;
        let lib = app.state.read(move |c| library::load(c, lib_id)).await?;
        let size = lib
            .and_then(|l| safe_join(&l.path, path).ok())
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);
        let name = path.rsplit('/').next().unwrap_or("file");
        return Ok(private_headers(
            Html(templates::file_share_page(
                &s.title,
                &s.token,
                name,
                size,
                s.allow_download,
                &server,
                shown_as(std::path::Path::new(name)),
            ))
            .into_response(),
        ));
    }
    let items = share_items(&app, &s, &owner).await?;
    let og_image = (s.password_hash.is_none())
        .then(|| {
            items
                .first()
                .map(|i| format!("{base}/s/{}/p/{}?size=1080", s.token, i.uid))
        })
        .flatten();
    // Photos of an encrypted group wait until one of its members signs in after a restart.
    let locked = app.state.read(crate::private::locked_libraries).await?;
    let html = templates::share_page(&templates::SharePage {
        title: &s.title,
        token: &s.token,
        url: &format!("{base}/s/{}", s.token),
        items: &items,
        locked: items.iter().any(|i| locked.contains(&i.library_id)),
        allow_download: s.allow_download,
        og_image: og_image.as_deref(),
        og: s.password_hash.is_none(),
        server: &server,
        add: s.allow_upload.then_some(templates::AddFiles {
            token: &s.token,
            p: "",
            secure: client.home || client.https,
        }),
    });
    Ok(private_headers(Html(html).into_response()))
}

#[derive(Deserialize)]
struct UnlockForm {
    password: String,
}

async fn unlock(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Path(token): Path<String>,
    headers: HeaderMap,
    Form(f): Form<UnlockForm>,
) -> ApiResult<Response> {
    if !client.home && !client.https {
        return Ok(message(
            StatusCode::FORBIDDEN,
            "Use the https:// link",
            "This page came over plain HTTP, so its password isn't sent. Open the link starting with https:// instead.",
        ));
    }
    let key = format!("share-pw:{}", client.ip);
    // Per link too: guesses spread over many addresses still meet a limit.
    let link_key = format!("share-pw-link:{token}");
    let keys = [key.as_str(), link_key.as_str()];
    if let Err(e) = app.limiter.begin(&keys) {
        return Ok(message(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many tries",
            &e.message,
        ));
    }
    let gate = gate(&app, &token, &headers).await;
    let s = match gate.inspect_err(|_| app.limiter.undo(&keys))? {
        Gate::Open(s, _) | Gate::Locked(s) => s,
        Gate::Closed(r) => {
            app.limiter.undo(&keys);
            return Ok(r);
        }
    };
    let ok = match s.password_hash.as_deref() {
        Some(h) => crate::auth::check_password(h, &f.password).await,
        None => true,
    };
    if !ok {
        return Ok(private_headers(
            Html(templates::password_page(&s.title, &s.token, true)).into_response(),
        ));
    }
    app.limiter.ok(&key);
    app.limiter.ok(&link_key);
    let exp = now_ms() + 24 * 3600 * 1000;
    let cookie = format!(
        "{}={}; Path=/s/{}; HttpOnly; SameSite=Lax; Max-Age=86400{}",
        unlock_cookie_name(&s),
        unlock_value(&app, &s, exp),
        s.token,
        if client.https { "; Secure" } else { "" }
    );
    Ok(private_headers(
        (
            [(header::SET_COOKIE, cookie)],
            Redirect::to(&format!("/s/{}", s.token)),
        )
            .into_response(),
    ))
}

async fn open(app: &Arc<App>, token: &str, headers: &HeaderMap) -> ApiResult<(Share, Caller)> {
    match gate(app, token, headers).await? {
        Gate::Open(s, o) => Ok((s, o)),
        _ => Err(AppError::not_found("Not available.")),
    }
}

async fn s_thumb(
    State(app): S,
    Path((token, uid)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    let f = file_in_share(&app, &s, &owner, &uid).await?;
    Ok(private_headers(
        library_api::thumb_response(&app, &f).await?,
    ))
}

#[derive(Deserialize)]
struct SizeQ {
    size: Option<u32>,
}

async fn s_preview(
    State(app): S,
    Path((token, uid)): Path<(String, String)>,
    Query(q): Query<SizeQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    let (f, lib) = item_in_share(&app, &s, &owner, &uid).await?;
    Ok(private_headers(
        library_api::preview_response(&app, &f, &lib, q.size.unwrap_or(1600)).await?,
    ))
}

#[derive(Deserialize)]
struct DlQ {
    download: Option<u8>,
}

/// Originals: videos always stream (never transcoded); downloads only when allowed.
/// Location is stripped unless the owner turned "show location" on.
async fn s_original(
    State(app): S,
    Path((token, uid)): Path<(String, String)>,
    Query(q): Query<DlQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    let (f, lib) = item_in_share(&app, &s, &owner, &uid).await?;
    let download = q.download == Some(1);
    if !s.allow_download && (download || f.kind != MediaKind::Video) {
        return Err(AppError::forbidden(
            "Downloads are turned off for this link.",
        ));
    }
    let path = safe_join(&lib.path, &f.path)?;
    if download && !headers.contains_key(header::RANGE) {
        let sid = s.id;
        app.state
            .write(move |c| {
                Ok(c.execute(
                    "UPDATE shares SET downloads = downloads + 1 WHERE id = ?1",
                    [sid],
                )?)
            })
            .await?;
    }
    let r = if s.show_location {
        media::serve_original(&path, &headers, download, &f.name).await
    } else {
        media::serve_without_location(&path, &headers, download, &f.name).await
    };
    Ok(private_headers(r))
}

/// A file link's file: downloaded, or played in its page (`play=1`, a video or song).
async fn s_file(
    State(app): S,
    Path(token): Path<String>,
    Query(q): Query<InQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    let Some((lib, path)) = file_link(&app, &s, &owner).await? else {
        return Err(AppError::not_found("Not a file link."));
    };
    let p = safe_join(&lib.path, &path)?;
    let play = q.play == Some(1) && playable(&p);
    if !s.allow_download && !play {
        return Err(AppError::forbidden(
            "Downloads are turned off for this link.",
        ));
    }
    let name = path.rsplit('/').next().unwrap_or("file").to_string();
    if !play && !headers.contains_key(header::RANGE) {
        let sid = s.id;
        app.state
            .write(move |c| {
                Ok(c.execute(
                    "UPDATE shares SET downloads = downloads + 1 WHERE id = ?1",
                    [sid],
                )?)
            })
            .await?;
    }
    Ok(private_headers(
        serve_shared_file(&s, &p, &headers, !play, &name).await,
    ))
}

/// "Download all": a zip streamed straight from the folders (stored, not recompressed).
async fn s_zip(
    State(app): S,
    Path(token): Path<String>,
    Query(q): Query<InQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (s, owner) = open(&app, &token, &headers).await?;
    if !s.allow_download {
        return Err(AppError::forbidden(
            "Downloads are turned off for this link.",
        ));
    }
    if let Some((lib, dir)) = files_folder(&app, &s, &owner).await? {
        let here = inside(&dir, &q.p);
        stays_inside(&lib, &safe_join(&lib.path, &here)?)?;
        let title = here
            .rsplit('/')
            .next()
            .filter(|x| !x.is_empty() && !q.p.is_empty())
            .unwrap_or(&s.title)
            .to_string();
        let root = lib.path.clone();
        let files = tokio::task::spawn_blocking(move || crate::files::zip_list(&root, &here, &[]))
            .await
            .map_err(|e| AppError::internal(e.to_string()))??;
        let sid = s.id;
        app.state
            .write(move |c| {
                Ok(c.execute(
                    "UPDATE shares SET downloads = downloads + 1 WHERE id = ?1",
                    [sid],
                )?)
            })
            .await?;
        // Photos and videos without their location unless the link shows it (others untouched).
        return Ok(private_headers(zip_response(
            files,
            !s.show_location,
            &title,
        )?));
    }
    let items = share_items(&app, &s, &owner).await?;
    let libs: Vec<library::Library> = app.state.read(library::all).await?;
    let mut files = vec![];
    for it in &items {
        if let Some(lib) = libs.iter().find(|l| l.id == it.library_id)
            && let Ok(p) = safe_join(&lib.path, &it.path)
        {
            let name = it.path.rsplit('/').next().unwrap_or("file").to_string();
            files.push((p, name));
        }
    }
    let sid = s.id;
    app.state
        .write(move |c| {
            Ok(c.execute(
                "UPDATE shares SET downloads = downloads + 1 WHERE id = ?1",
                [sid],
            )?)
        })
        .await?;
    let r = zip_response(files, !s.show_location, &s.title)?;
    Ok(private_headers(r))
}

/// A zip of `files` (each with its name inside the zip, subfolders as `a/b.txt`), streamed as it's
/// written: stored, not recompressed. Named `title.zip`.
pub(crate) fn zip_response(
    files: Vec<(std::path::PathBuf, String)>,
    strip_gps: bool,
    title: &str,
) -> ApiResult<Response> {
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<bytes::Bytes>>(8);
    tokio::task::spawn_blocking(move || {
        let w = ChannelWriter {
            tx: tx.clone(),
            buf: Vec::with_capacity(256 * 1024),
        };
        if let Err(e) = write_zip(w, &files, strip_gps) {
            let _ = tx.blocking_send(Err(std::io::Error::other(e.to_string())));
        }
    });
    let stream =
        futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|x| (x, rx)) });
    let name = format!("{}.zip", library::sanitize_name(title));
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, media::disposition(true, &name))
        .body(Body::from_stream(stream))
        .map_err(|e| AppError::internal(e.to_string()))
}

/// `p` after `from` became `to` (a file or folder in the same library), if `p` is it or inside it.
pub(crate) fn moved_path(p: &str, from: &str, to: &str) -> Option<String> {
    if p == from {
        return Some(to.to_string());
    }
    let rest = p.strip_prefix(from)?.strip_prefix('/')?;
    Some(format!("{to}/{rest}"))
}

/// Links to a folder or file follow it when it's renamed or moved in CloudForm.
pub(crate) async fn fix_paths(app: &Arc<App>, lib_id: i64, from: &str, to: &str) -> ApiResult<()> {
    let (from, to) = (from.to_string(), to.to_string());
    if from.is_empty() || from == to {
        return Ok(());
    }
    app.state
        .write(move |c| {
            // Nothing was at `to` before (moves never replace): links still aimed there were for
            // something deleted, and mustn't open what moves in.
            revoke_at(c, lib_id, &to)?;
            retarget(c, lib_id, |p| moved_path(p, &from, &to))
        })
        .await?;
    Ok(())
}

/// Links that work now, with what they share.
fn open_links(c: &rusqlite::Connection) -> anyhow::Result<Vec<(i64, ShareTarget)>> {
    let mut st = c.prepare_cached("SELECT id, target FROM shares WHERE revoked_at IS NULL")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
    let mut out = vec![];
    for r in rows {
        let (id, t) = r?;
        out.extend(serde_json::from_str(&t).ok().map(|t| (id, t)));
    }
    Ok(out)
}

/// The folder album (its id is made from its folder) in library `lib_id`, by folder.
fn album_dir(lib_id: i64, album_id: &str) -> Option<&str> {
    album_id
        .strip_prefix('f')?
        .split_once(':')
        .filter(|(lib, _)| lib.parse() == Ok(lib_id))
        .map(|(_, dir)| dir)
}

/// Aims links to files, folders and folder albums of a library at where those went: `now` says
/// where a path is now, if it moved. In the caller's transaction.
pub(crate) fn retarget(
    c: &rusqlite::Connection,
    lib_id: i64,
    now: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<()> {
    for (id, mut target) in open_links(c)? {
        let changed = match &mut target {
            ShareTarget::Folder { library_id, dir } | ShareTarget::Drop { library_id, dir }
                if *library_id == lib_id =>
            {
                now(dir).map(|d| *dir = d)
            }
            ShareTarget::File { library_id, path } if *library_id == lib_id => {
                now(path).map(|p| *path = p)
            }
            ShareTarget::Album { album_id } => album_dir(lib_id, album_id)
                .and_then(&now)
                .map(|d| *album_id = format!("f{lib_id}:{d}")),
            _ => None,
        };
        if changed.is_some() {
            c.execute(
                "UPDATE shares SET target = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(&target)?],
            )?;
        }
    }
    Ok(())
}

/// Stops the links aimed at `rel` or below it (a folder, a file, an upload folder): what was
/// shared there is gone, so a new file or folder at that path isn't what the link's owner shared.
/// In the caller's transaction.
pub(crate) fn revoke_at(c: &rusqlite::Connection, lib_id: i64, rel: &str) -> anyhow::Result<()> {
    let under = format!("{rel}/");
    for (id, target) in open_links(c)? {
        let at = match &target {
            ShareTarget::Folder { library_id, dir } | ShareTarget::Drop { library_id, dir }
                if *library_id == lib_id =>
            {
                Some(dir.as_str())
            }
            ShareTarget::File { library_id, path } if *library_id == lib_id => Some(path.as_str()),
            ShareTarget::Album { album_id } => album_dir(lib_id, album_id),
            _ => None,
        };
        if at.is_some_and(|p| p == rel || p.starts_with(&under)) {
            c.execute(
                "UPDATE shares SET revoked_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?;
        }
    }
    Ok(())
}

trait ReadSeek: std::io::Read + std::io::Seek {}
impl<T: std::io::Read + std::io::Seek> ReadSeek for T {}

struct ChannelWriter {
    tx: tokio::sync::mpsc::Sender<std::io::Result<bytes::Bytes>>,
    buf: Vec<u8>,
}

impl Write for ChannelWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        if self.buf.len() >= 256 * 1024 {
            self.flush()?;
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            let chunk = bytes::Bytes::from(std::mem::take(&mut self.buf));
            self.tx.blocking_send(Ok(chunk)).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "client went away")
            })?;
        }
        Ok(())
    }
}

/// A file's modified time as a zip keeps it: by this PC's clock, as zips know no time zones. A date
/// they can't hold (before 1980, after 2107) gives their first day.
fn zip_time(md: &std::fs::Metadata) -> zip::DateTime {
    use chrono::{DateTime, Datelike, Local, Timelike};
    let Ok(t) = md.modified().map(DateTime::<Local>::from) else {
        return zip::DateTime::default();
    };
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).unwrap_or_default(),
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .unwrap_or_default()
}

fn write_zip(
    w: ChannelWriter,
    files: &[(std::path::PathBuf, String)],
    strip_gps: bool,
) -> anyhow::Result<()> {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new_stream(w);
    let mut used = std::collections::HashSet::new();
    for (p, name) in files {
        let Ok(md) = std::fs::metadata(p) else {
            continue;
        };
        // An encrypted original goes in decrypted; one whose group is locked is left out.
        let mut r: Box<dyn ReadSeek> = match crate::crypto::opener(p) {
            Ok(Some((f, o))) => Box::new(crate::crypto::PlainReader::new(f, o)),
            Ok(None) => match std::fs::File::open(p) {
                Ok(f) => Box::new(f),
                Err(_) => continue,
            },
            Err(_) => continue,
        };
        let mut entry = name.clone();
        let mut n = 2;
        while !used.insert(entry.to_lowercase()) {
            let (stem, ext) = library::split_ext(name);
            entry = format!("{stem} ({n}){ext}");
            n += 1;
        }
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip_time(&md))
            .large_file(md.len() >= 0xFFFF_FFFF);
        z.start_file(entry, opts)?;
        let patches = if strip_gps {
            cf_media::gps_patches_from(&mut r).unwrap_or_default()
        } else {
            vec![]
        };
        r.seek(std::io::SeekFrom::Start(0))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut pos = 0u64;
        loop {
            let k = r.read(&mut buf)?;
            if k == 0 {
                break;
            }
            for patch in &patches {
                patch.apply(&mut buf[..k], pos);
            }
            z.write_all(&buf[..k])?;
            pos += k as u64;
        }
    }
    let mut w = z.finish()?.into_inner();
    w.flush()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Upload links: anyone with the link sends files into its folder, never seeing what's there.
// ---------------------------------------------------------------------------

/// Files a sender's address, and a link, may start in one hour.
const DROP_FILES_PER_ADDRESS_HOUR: u32 = 1_000;
const DROP_FILES_PER_LINK_HOUR: u32 = 3_000;
/// The most files one link takes in all.
const DROP_MAX_FILES: u64 = 20_000;

/// Starts counted in the current clock hour, by key.
// ponytail: fixed hourly windows in memory (a restart forgets them); a sliding window if it matters.
static DROP_STARTS: std::sync::Mutex<Option<(i64, std::collections::HashMap<String, u32>)>> =
    std::sync::Mutex::new(None);

/// Counts one more start for every key, unless one of them is at its limit.
fn drop_allowed(keys: &[(&str, u32)]) -> bool {
    let hour = now_ms() / 3_600_000;
    let mut g = DROP_STARTS.lock().unwrap_or_else(|p| p.into_inner());
    let (h, counts) = g.get_or_insert_with(|| (hour, Default::default()));
    if *h != hour {
        *h = hour;
        counts.clear();
    }
    if keys
        .iter()
        .any(|(k, max)| counts.get(*k).copied().unwrap_or(0) >= *max)
    {
        return false;
    }
    for (k, _) in keys {
        *counts.entry(k.to_string()).or_default() += 1;
    }
    true
}

/// A note for senders: trimmed, at most 500 characters; empty is none.
fn clean_note(n: Option<&str>) -> Option<String> {
    n.map(|n| n.trim().chars().take(500).collect::<String>())
        .filter(|n| !n.is_empty())
}

/// The name a sender gives: at most 60 characters, no control characters.
fn clean_sender(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// An open link that takes files (an upload link, or a folder link that lets people add files) for
/// a sender's request: the link, its owner, the library and the link's folder.
async fn drop_open(
    app: &Arc<App>,
    token: &str,
    headers: &HeaderMap,
    client: &net::Client,
) -> ApiResult<(Share, Caller, library::Library, String)> {
    // Another site's page can't add this header; the link's own page always does.
    if headers.get("x-cloudform").is_none() {
        return Err(AppError::forbidden("Send files from the link's page."));
    }
    if !client.home && !client.https {
        return Err(AppError::forbidden(
            "Open the link starting with https:// to send files.",
        ));
    }
    let (s, owner) = open(app, token, headers).await?;
    let (lib_id, dir) = match &s.target {
        ShareTarget::Drop { library_id, dir } => (*library_id, dir),
        ShareTarget::Folder { library_id, dir } if s.allow_upload => (*library_id, dir),
        _ => return Err(AppError::not_found("This link doesn't take files.")),
    };
    owner.check_lib(lib_id)?;
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .ok_or_else(|| AppError::not_found("This link's folder is gone."))?;
    let dir = library::norm_rel(dir);
    if !safe_join(&lib.path, &dir)?.is_dir() {
        return Err(AppError::not_found(
            "This link's folder isn't there anymore. Ask for a new link.",
        ));
    }
    Ok((s, owner, lib, dir))
}

#[derive(Deserialize)]
struct DropStart {
    name: String,
    size: u64,
    #[serde(default)]
    sender: String,
    /// The file's own modified time (ms), from the sender's browser.
    #[serde(default)]
    modified_at: Option<i64>,
    /// Folder links: the subfolder being looked at, relative to the shared folder.
    #[serde(default)]
    p: String,
}

async fn drop_start(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Path(token): Path<String>,
    headers: HeaderMap,
    Json(r): Json<DropStart>,
) -> ApiResult<Json<UploadState>> {
    let (s, owner, lib, dir) = drop_open(&app, &token, &headers, &client).await?;
    let sender = clean_sender(&r.sender);
    if sender.is_empty() {
        return Err(AppError::bad("Add your name first."));
    }
    if r.name.trim().is_empty() {
        return Err(AppError::bad("That file has no name."));
    }
    if s.received_files >= DROP_MAX_FILES {
        return Err(AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            codes::DISK_FULL,
            "This link has taken all the files it can. Ask whoever sent it for a new one.",
        ));
    }
    // What's still arriving counts against the limit too; uploads that stopped an hour ago don't,
    // so starting files and never sending them can't keep others out.
    let sid = s.id;
    let arriving: i64 = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT COALESCE(SUM(size), 0) FROM uploads WHERE share_id = ?1 AND committed_at IS NULL AND updated_at > ?2",
                params![sid, now_ms() - 3_600_000],
                |r| r.get(0),
            )?)
        })
        .await?;
    if let Some(max) = s.max_bytes
        && s.received_bytes + arriving as u64 + r.size > max
    {
        let left = max.saturating_sub(s.received_bytes + arriving as u64);
        return Err(AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            codes::DISK_FULL,
            format!(
                "This link has room for {} more, and this file is {}. Ask whoever sent it for more room.",
                templates::human_size(left),
                templates::human_size(r.size)
            ),
        ));
    }
    let (by_address, by_link) = (format!("drop-ip:{}", client.ip), format!("drop-link:{sid}"));
    if !drop_allowed(&[
        (&by_address, DROP_FILES_PER_ADDRESS_HOUR),
        (&by_link, DROP_FILES_PER_LINK_HOUR),
    ]) {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            codes::RATE_LIMITED,
            "That's a lot of files at once. Send the rest in an hour.",
        ));
    }
    let dest = if let ShareTarget::Folder { .. } = &s.target {
        // A folder link: the folder the page shows, inside the shared one.
        let here = inside(&dir, &r.p);
        let at = safe_join(&lib.path, &here)?;
        if !at.is_dir() {
            return Err(AppError::not_found(
                "That folder isn't in this link anymore.",
            ));
        }
        stays_inside(&lib, &at)?;
        here
    } else if s.per_person {
        let me = library::sanitize_name(&sender);
        if dir.is_empty() {
            me
        } else {
            format!("{dir}/{me}")
        }
    } else {
        dir
    };
    Ok(Json(
        ingest::start_drop(
            &app,
            &owner,
            sid,
            &sender,
            FileUploadStart {
                library_id: lib.id,
                dir: dest,
                name: r.name,
                size: r.size,
                modified_at: r.modified_at,
            },
        )
        .await?,
    ))
}

async fn drop_chunk(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Path((token, id)): Path<(String, String)>,
    Query(q): Query<library_api::OffsetQ>,
    headers: HeaderMap,
    body: bytes::Bytes,
) -> ApiResult<Json<UploadState>> {
    let (s, owner, _, _) = drop_open(&app, &token, &headers, &client).await?;
    Ok(Json(
        ingest::chunk(&app, &owner, &id, &format!("drop:{}", s.id), q.offset, body).await?,
    ))
}

async fn drop_commit(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Path((token, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let (s, owner, lib, _) = drop_open(&app, &token, &headers, &client).await?;
    ingest::to_the_end(&id.clone(), async move {
        let d = ingest::commit_drop(&app, &owner, s.id, &id).await?;
        if d.fresh {
            received(&app, &s, &lib, &d, &client).await;
        }
        // Only the name: senders never learn the folders around theirs.
        let name = d.path.rsplit('/').next().unwrap_or_default();
        Ok(Json(serde_json::json!({ "name": name })))
    })
    .await
}

/// Notes a file that came in: the link's log and counts, the owner's alert (one a batch: it grows
/// until they dismiss it) and the audit log.
async fn received(
    app: &Arc<App>,
    s: &Share,
    lib: &library::Library,
    d: &ingest::Dropped,
    client: &net::Client,
) {
    let (sid, sender, path, size, ip) = (
        s.id,
        d.sender.clone(),
        d.path.clone(),
        d.size as i64,
        client.ip.to_string(),
    );
    let key = format!("drop:{sid}");
    let (k2, owner_id) = (key.clone(), s.owner_id);
    let batch = app
        .state
        .write(move |c| {
            let tx = c.transaction()?;
            let now = now_ms();
            tx.execute(
                "INSERT INTO share_uploads(share_id, sender, ip, rel_path, size, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![sid, sender, ip, path, size, now],
            )?;
            tx.execute(
                "UPDATE shares SET received_files = received_files + 1, received_bytes = received_bytes + ?2, last_received_at = ?3 WHERE id = ?1",
                params![sid, size, now],
            )?;
            // A dismissed alert makes way for the next batch's. The batch starts with this file:
            // its alert is opened here, stamped the same moment, so the count includes it.
            tx.execute(
                "UPDATE alerts SET resolved_at = ?2 WHERE key = ?1 AND resolved_at IS NULL AND dismissed_at IS NOT NULL",
                params![k2, now],
            )?;
            tx.execute(
                "INSERT INTO alerts(key, user_id, level, title, detail, created_at)
                 SELECT ?1, ?3, 'ok', 'Files arrived', '', ?2
                 WHERE NOT EXISTS (SELECT 1 FROM alerts WHERE key = ?1 AND resolved_at IS NULL)",
                params![k2, now, owner_id],
            )?;
            let since: i64 = tx.query_row(
                "SELECT created_at FROM alerts WHERE key = ?1 AND resolved_at IS NULL",
                [&k2],
                |r| r.get(0),
            )?;
            let mut st = tx.prepare(
                "SELECT sender, COUNT(*), SUM(size) FROM share_uploads WHERE share_id = ?1 AND created_at >= ?2 GROUP BY sender ORDER BY MIN(created_at)",
            )?;
            let rows = st.query_map(params![sid, since], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            })?;
            let rows = rows.collect::<Result<Vec<_>, _>>()?;
            drop(st);
            tx.commit()?;
            Ok(rows)
        })
        .await;
    match batch {
        Ok(rows) => {
            let n: i64 = rows.iter().map(|r| r.1).sum();
            let bytes: i64 = rows.iter().map(|r| r.2).sum();
            let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
            let who = match names.as_slice() {
                [] => "Someone".to_string(),
                [one] => one.to_string(),
                [a, b] => format!("{a} and {b}"),
                [a, b, rest @ ..] => format!("{a}, {b} and {} others", rest.len()),
            };
            app.raise_alert(
                &key,
                Some(s.owner_id),
                Level::Ok,
                &format!("Files arrived: {}", s.title),
                &format!(
                    "{who} sent {n} file{} ({}) {}.",
                    if n == 1 { "" } else { "s" },
                    templates::human_size(bytes as u64),
                    if matches!(s.target, ShareTarget::Drop { .. }) {
                        "through your upload link"
                    } else {
                        "to the folder you shared"
                    }
                ),
            )
            .await;
        }
        Err(e) => tracing::warn!("upload link {sid}: noting a file: {e:#}"),
    }
    app.audit(
        Some(s.owner_id),
        client.ip,
        "upload_link",
        format!("{}: {} from {}", lib.name, d.path, d.sender),
    )
    .await;
}

/// The files that came in through one of your upload links, newest first.
async fn uploads_log(
    State(app): S,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<ShareUpload>>> {
    my_share(&app, &caller, id).await?;
    Ok(Json(
        app.state
            .read(move |c| {
                let mut st = c.prepare(
                    "SELECT sender, rel_path, size, created_at FROM share_uploads WHERE share_id = ?1 ORDER BY created_at DESC LIMIT 1000",
                )?;
                let rows = st.query_map([id], |r| {
                    Ok(ShareUpload {
                        sender: r.get(0)?,
                        path: r.get(1)?,
                        size: r.get::<_, i64>(2)? as u64,
                        at: r.get(3)?,
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?,
    ))
}

async fn asset(Path(asset): Path<String>) -> Response {
    let (body, ct): (&'static str, &'static str) = match asset.as_str() {
        "share.css" => (templates::SHARE_CSS, "text/css; charset=utf-8"),
        "share.js" => (templates::SHARE_JS, "text/javascript; charset=utf-8"),
        "tokens.css" => (templates::TOKENS_CSS, "text/css; charset=utf-8"),
        "drop.js" => (templates::DROP_JS, "text/javascript; charset=utf-8"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, ct),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_follow_what_moved_and_nothing_else() {
        use super::moved_path as m;
        assert_eq!(m("Trip", "Trip", "2026/Trip").as_deref(), Some("2026/Trip"));
        assert_eq!(
            m("Trip/Day 1", "Trip", "Holiday").as_deref(),
            Some("Holiday/Day 1")
        );
        assert_eq!(m("Trips", "Trip", "Holiday"), None);
        assert_eq!(m("Other/Trip", "Trip", "Holiday"), None);
    }

    #[test]
    fn places_inside_a_shared_folder_stay_inside_it() {
        assert_eq!(super::inside("Docs", ""), "Docs");
        assert_eq!(super::inside("Docs", "a/b"), "Docs/a/b");
        assert_eq!(super::inside("", "a"), "a");
        assert_eq!(super::inside("Docs", "/a//b/"), "Docs/a/b");
    }

    /// A link's page, as a browser reads its attributes.
    async fn page_of(app: &Arc<App>, token: &str) -> String {
        let client = net::Client {
            ip: [127, 0, 0, 1].into(),
            home: true,
            https: false,
        };
        let r = page(
            State(app.clone()),
            ClientInfo(client),
            Path(token.into()),
            Query(InQ::default()),
            HeaderMap::new(),
        )
        .await
        .unwrap();
        let b = axum::body::to_bytes(r.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(b.to_vec())
            .unwrap()
            .replace("&#x2f;", "/")
            .replace("&amp;", "&")
    }

    /// A file link's file (or a folder link's file `p`): the answer's status and disposition.
    async fn fetch(
        app: &Arc<App>,
        token: &str,
        p: Option<&str>,
        play: bool,
    ) -> (StatusCode, String) {
        let q = Query(InQ {
            p: p.unwrap_or_default().into(),
            size: None,
            play: play.then_some(1),
        });
        let (a, t, h) = (
            State(app.clone()),
            Path(token.to_string()),
            HeaderMap::new(),
        );
        let r = match p {
            Some(_) => s_folder_file(a, t, q, h).await,
            None => s_file(a, t, q, h).await,
        };
        let r = r.unwrap_or_else(|e| e.into_response());
        let how = r
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        (r.status(), how)
    }

    /// A link's video or song plays in the browser even with downloads off, and a photo shows;
    /// anything else only ever downloads.
    #[tokio::test]
    async fn shared_videos_play_and_other_files_only_download() {
        let e = crate::ingest::props::env().await;
        for f in ["clip.mp4", "song.mp3", "notes.txt", "pic.jpg"] {
            std::fs::write(e.lib.path.join(f), b"data").unwrap();
        }
        let link = |target, allow_download| {
            let req = ShareCreate {
                target,
                note: None,
                max_bytes: None,
                per_person: false,
                title: None,
                password: None,
                expires_at: None,
                allow_download,
                show_location: false,
                allow_upload: false,
            };
            create(
                State(e.app.clone()),
                e.caller.clone(),
                HeaderMap::new(),
                Json(req),
            )
        };
        let file = |p: &str| ShareTarget::File {
            library_id: e.lib.id,
            path: p.into(),
        };

        let v = link(file("clip.mp4"), false).await.unwrap().0;
        let html = page_of(&e.app, &v.token).await;
        assert!(html.contains(&format!("<video src=\"/s/{}/file?play=1\"", v.token)));
        assert!(!html.contains(" download>"));
        let (status, how) = fetch(&e.app, &v.token, None, true).await;
        assert_eq!(status, StatusCode::OK);
        assert!(how.starts_with("inline"), "{how}");
        assert_eq!(
            fetch(&e.app, &v.token, None, false).await.0,
            StatusCode::FORBIDDEN
        );
        // Played, not downloaded.
        assert_eq!(load_share(&e.app, v.id).await.unwrap().downloads, 0);

        let s = link(file("song.mp3"), false).await.unwrap().0;
        assert!(page_of(&e.app, &s.token).await.contains("<audio src="));
        assert_eq!(fetch(&e.app, &s.token, None, true).await.0, StatusCode::OK);
        let p = link(file("pic.jpg"), false).await.unwrap().0;
        let want = format!("<img src=\"/s/{}/ft?size=1600\"", p.token);
        assert!(page_of(&e.app, &p.token).await.contains(&want));

        let n = link(file("notes.txt"), false).await.unwrap().0;
        let html = page_of(&e.app, &n.token).await;
        assert!(html.contains("Downloads are turned off") && !html.contains("<video"));
        assert_eq!(
            fetch(&e.app, &n.token, None, true).await.0,
            StatusCode::FORBIDDEN
        );
        let n = link(file("notes.txt"), true).await.unwrap().0;
        let (status, how) = fetch(&e.app, &n.token, None, true).await;
        assert_eq!(status, StatusCode::OK);
        assert!(how.starts_with("attachment"), "{how}");

        // A shared Files folder with downloads off: its video plays, its other files stay shut.
        let lib = e.lib.id;
        e.app
            .state
            .write(move |c| {
                Ok(c.execute("UPDATE libraries SET kind = 'files' WHERE id = ?1", [lib])?)
            })
            .await
            .unwrap();
        let f = link(
            ShareTarget::Folder {
                library_id: lib,
                dir: String::new(),
            },
            false,
        )
        .await
        .unwrap()
        .0;
        let html = page_of(&e.app, &f.token).await;
        assert!(html.contains(&format!("href=\"/s/{}/f?p=clip.mp4&play=1\"", f.token)));
        assert!(!html.contains("p=notes.txt"));
        assert_eq!(
            fetch(&e.app, &f.token, Some("clip.mp4"), true).await.0,
            StatusCode::OK
        );
        assert_eq!(
            fetch(&e.app, &f.token, Some("notes.txt"), true).await.0,
            StatusCode::FORBIDDEN
        );
    }

    /// A link says what it holds when its maker gave it no name.
    #[tokio::test]
    async fn a_link_to_one_video_is_called_a_video() {
        let e = crate::ingest::props::env().await;
        for f in ["clip.mp4", "pic.jpg"] {
            std::fs::write(e.lib.path.join(f), f).unwrap();
            crate::scanner::index_one(&e.app, &e.lib, f, None)
                .await
                .unwrap();
        }
        let uid = |path: &'static str| {
            e.app.cache.read_blocking(move |c| {
                Ok(
                    c.query_row("SELECT uid FROM items WHERE path = ?1", [path], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
        };
        let (video, photo) = (uid("clip.mp4").unwrap(), uid("pic.jpg").unwrap());
        for (uids, title) in [
            (vec![video.clone()], "A video"),
            (vec![photo.clone()], "A photo"),
            (vec![video, photo], "2 photos"),
        ] {
            let req = ShareCreate {
                target: ShareTarget::Items { uids },
                note: None,
                max_bytes: None,
                per_person: false,
                title: None,
                password: None,
                expires_at: None,
                allow_download: true,
                show_location: false,
                allow_upload: false,
            };
            let (app, me) = (State(e.app.clone()), e.caller.clone());
            let s = create(app, me, HeaderMap::new(), Json(req)).await.unwrap();
            assert_eq!(s.0.title, title);
        }
    }

    /// Someone who opened a link with its password is out again once it has another one.
    #[tokio::test]
    async fn a_new_password_locks_out_whoever_had_the_old_one() {
        let e = crate::ingest::props::env().await;
        std::fs::write(e.lib.path.join("notes.txt"), b"notes").unwrap();
        let req = ShareCreate {
            target: ShareTarget::File {
                library_id: e.lib.id,
                path: "notes.txt".into(),
            },
            note: None,
            max_bytes: None,
            per_person: false,
            title: None,
            password: Some("first".into()),
            expires_at: None,
            allow_download: true,
            show_location: false,
            allow_upload: false,
        };
        let (app, me) = (State(e.app.clone()), e.caller.clone());
        let s = create(app, me, HeaderMap::new(), Json(req)).await.unwrap();
        // Enters a password; the cookie that opens the link from then on.
        let enter = async |password: &str| {
            let r = unlock(
                State(e.app.clone()),
                ClientInfo(e.caller.client),
                Path(s.token.clone()),
                HeaderMap::new(),
                Form(UnlockForm {
                    password: password.into(),
                }),
            );
            let r = r.await.unwrap();
            let cookie = r.headers().get(header::SET_COOKIE)?.to_str().unwrap();
            let kept = cookie.split(';').next().unwrap().parse().unwrap();
            Some(HeaderMap::from_iter([(header::COOKIE, kept)]))
        };
        let opens = async |cookie: &HeaderMap| {
            let gate = gate(&e.app, &s.token, cookie).await.unwrap();
            matches!(gate, Gate::Open(..))
        };
        let had = enter("first").await.unwrap();
        assert!(opens(&had).await && !opens(&HeaderMap::new()).await);
        let new = SharePatch {
            password: Some("second".into()),
            ..Default::default()
        };
        let (app, me) = (State(e.app.clone()), e.caller.clone());
        let r = update(app, me, HeaderMap::new(), Path(s.id), Json(new)).await;
        assert!(r.is_ok());
        assert!(!opens(&had).await, "the old password still opens it");
        assert!(enter("first").await.is_none());
        assert!(opens(&enter("second").await.unwrap()).await);
    }

    /// Guesses at a link's password sent all at once: five are looked at, the others wait like the
    /// sixth of a row would.
    #[tokio::test(flavor = "multi_thread")]
    async fn guesses_sent_at_once_meet_the_limit() {
        let e = crate::ingest::props::env().await;
        std::fs::write(e.lib.path.join("notes.txt"), b"notes").unwrap();
        let req = ShareCreate {
            target: ShareTarget::File {
                library_id: e.lib.id,
                path: "notes.txt".into(),
            },
            note: None,
            max_bytes: None,
            per_person: false,
            title: None,
            password: Some("right".into()),
            expires_at: None,
            allow_download: true,
            show_location: false,
            allow_upload: false,
        };
        let (app, me) = (State(e.app.clone()), e.caller.clone());
        let s = create(app, me, HeaderMap::new(), Json(req)).await.unwrap();
        let guess = |password: String| {
            unlock(
                State(e.app.clone()),
                ClientInfo(e.caller.client),
                Path(s.token.clone()),
                HeaderMap::new(),
                Form(UnlockForm { password }),
            )
        };
        let all = futures::future::join_all((0..20).map(|n| guess(format!("guess {n}")))).await;
        let refused =
            |r: &ApiResult<Response>| r.as_ref().unwrap().status() == StatusCode::TOO_MANY_REQUESTS;
        assert_eq!(all.iter().filter(|r| refused(r)).count(), 15);
    }

    /// What's in a zip has the date its file has, by this PC's clock, unless a zip can't hold it.
    #[tokio::test]
    async fn files_in_a_zip_keep_their_dates() {
        use chrono::{Local, TimeZone};
        let d = tempfile::tempdir().unwrap();
        let file = |name: &str, year| {
            let p = d.path().join(name);
            let t = Local.with_ymd_and_hms(year, 7, 4, 23, 34, 56).unwrap();
            std::fs::write(&p, name).unwrap();
            crate::fsutil::set_mtime_ms(&p, t.timestamp_millis()).unwrap();
            (p, format!("in/{name}"))
        };
        let files = vec![
            file("a.jpg", 2019),
            file("old.jpg", 1975),
            file("far.jpg", 2150),
        ];
        let r = zip_response(files, false, "Trip").unwrap();
        let body = axum::body::to_bytes(r.into_body(), usize::MAX).await;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(body.unwrap())).unwrap();
        let mut date = |name: &str| {
            let t = z.by_name(name).unwrap().last_modified().unwrap();
            let time = (t.hour(), t.minute(), t.second());
            ((t.year(), t.month(), t.day()), time)
        };
        assert_eq!(date("in/a.jpg"), ((2019, 7, 4), (23, 34, 56)));
        for name in ["in/old.jpg", "in/far.jpg"] {
            assert_eq!(date(name), ((1980, 1, 1), (0, 0, 0)), "{name}");
        }
    }

    /// Sends one file through a link the way its page does; the name it landed under.
    async fn send(
        app: &Arc<App>,
        token: &str,
        p: &str,
        name: &str,
        body: &'static [u8],
    ) -> ApiResult<String> {
        let client = net::Client {
            ip: [127, 0, 0, 1].into(),
            home: true,
            https: false,
        };
        let mut h = HeaderMap::new();
        h.insert("x-cloudform", HeaderValue::from_static("1"));
        let start = DropStart {
            name: name.into(),
            size: body.len() as u64,
            sender: "Sam".into(),
            modified_at: None,
            p: p.into(),
        };
        let st = drop_start(
            State(app.clone()),
            ClientInfo(client),
            Path(token.into()),
            h.clone(),
            Json(start),
        )
        .await?
        .0;
        let at = (token.to_string(), st.upload_id.clone());
        let q = Query(library_api::OffsetQ { offset: 0 });
        let got = drop_chunk(
            State(app.clone()),
            ClientInfo(client),
            Path(at.clone()),
            q,
            h.clone(),
            bytes::Bytes::from_static(body),
        )
        .await?;
        assert_eq!(got.0.offset, body.len() as u64);
        let r = drop_commit(State(app.clone()), ClientInfo(client), Path(at), h)
            .await?
            .0;
        Ok(r["name"].as_str().unwrap_or_default().to_string())
    }

    /// What an upload leaves on record is written in one go. A PC that goes off halfway (here: the
    /// database refusing one of the writes) can't leave a file that counts as arrived with nobody's
    /// name on it, or one that's counted but not in the link's log.
    #[tokio::test]
    async fn an_upload_is_on_record_whole_or_not_at_all() {
        let e = crate::ingest::props::env().await;
        std::fs::create_dir_all(e.lib.path.join("In")).unwrap();
        let sql = |q: &'static str| e.app.state.write(move |c| Ok(c.execute_batch(q)?));
        let count = |q: &'static str| {
            let one = |c: &rusqlite::Connection| Ok(c.query_row(q, [], |r| r.get::<_, i64>(0))?);
            e.app.state.read_blocking(one).unwrap()
        };
        let req = ShareCreate {
            target: ShareTarget::Drop {
                library_id: e.lib.id,
                dir: "In".into(),
            },
            note: None,
            max_bytes: None,
            per_person: false,
            title: None,
            password: None,
            expires_at: None,
            allow_download: false,
            show_location: false,
            allow_upload: false,
        };
        let (app, me) = (State(e.app.clone()), e.caller.clone());
        let link = create(app, me, HeaderMap::new(), Json(req)).await.unwrap();
        let link = link.0.token;
        // Through a link, and from a browser.
        let from_browser = async |name: &str| {
            let f = FileUploadStart {
                library_id: e.lib.id,
                dir: "In".into(),
                name: name.into(),
                size: 3,
                modified_at: None,
            };
            let up = ingest::start_file(&e.app, &e.caller, f).await?.upload_id;
            let body = bytes::Bytes::from_static(b"abc");
            ingest::chunk(&e.app, &e.caller, &up, "file", 0, body).await?;
            ingest::commit_file(&e.app, &e.caller, &up).await
        };
        sql(
            "CREATE TRIGGER off BEFORE INSERT ON file_owners BEGIN SELECT RAISE(ABORT, 'off'); END",
        )
        .await
        .unwrap();
        assert!(send(&e.app, &link, "", "a.txt", b"abc").await.is_err());
        assert!(from_browser("b.txt").await.is_err());
        let arrived = "SELECT COUNT(*) FROM uploads WHERE committed_at IS NOT NULL";
        assert_eq!(count(arrived), 0, "arrived, but nobody's");
        sql("DROP TRIGGER off").await.unwrap();

        sql("CREATE TRIGGER off BEFORE INSERT ON alerts BEGIN SELECT RAISE(ABORT, 'off'); END")
            .await
            .unwrap();
        send(&e.app, &link, "", "c.txt", b"abc").await.unwrap();
        let logged = "SELECT COUNT(*) FROM share_uploads";
        let counted = "SELECT received_files FROM shares";
        assert_eq!((count(logged), count(counted)), (0, 0));
        sql("DROP TRIGGER off").await.unwrap();

        send(&e.app, &link, "", "d.txt", b"abc").await.unwrap();
        from_browser("e.txt").await.unwrap();
        assert_eq!((count(logged), count(counted)), (1, 1));
        assert_eq!(count(arrived), count("SELECT COUNT(*) FROM file_owners"));
    }

    /// A folder link that lets people add files takes them into the folder its page shows, never
    /// over a file that's there; without the switch, outside the folder or into a read-only one,
    /// it takes none.
    #[tokio::test]
    async fn folder_links_take_files_when_allowed_and_change_none() {
        let e = crate::ingest::props::env().await;
        let root = e.lib.path.clone();
        std::fs::create_dir_all(root.join("Shared/Sub")).unwrap();
        std::fs::create_dir_all(root.join("Private")).unwrap();
        std::fs::write(root.join("Shared/Sub/a.txt"), b"old").unwrap();
        let lib = e.lib.id;
        e.app
            .state
            .write(move |c| {
                Ok(c.execute("UPDATE libraries SET kind = 'files' WHERE id = ?1", [lib])?)
            })
            .await
            .unwrap();
        let link = |target: ShareTarget, allow_upload| {
            let req = ShareCreate {
                target,
                note: None,
                max_bytes: None,
                per_person: false,
                title: None,
                password: None,
                expires_at: None,
                allow_download: true,
                show_location: false,
                allow_upload,
            };
            create(
                State(e.app.clone()),
                e.caller.clone(),
                HeaderMap::new(),
                Json(req),
            )
        };
        let folder = || ShareTarget::Folder {
            library_id: lib,
            dir: "Shared".into(),
        };
        let rw = link(folder(), true).await.unwrap().0;
        let ro = link(folder(), false).await.unwrap().0;
        assert!(rw.allow_upload && !ro.allow_upload);
        assert!(page_of(&e.app, &rw.token).await.contains("Add files"));
        assert!(!page_of(&e.app, &ro.token).await.contains("Add files"));

        // Into the subfolder being looked at, beside (not over) what's there.
        assert_eq!(
            send(&e.app, &rw.token, "Sub", "a.txt", b"new")
                .await
                .unwrap(),
            "a (2).txt"
        );
        assert_eq!(
            std::fs::read(root.join("Shared/Sub/a.txt")).unwrap(),
            b"old"
        );
        assert_eq!(
            std::fs::read(root.join("Shared/Sub/a (2).txt")).unwrap(),
            b"new"
        );
        assert_eq!(
            send(&e.app, &rw.token, "", "b.txt", b"b").await.unwrap(),
            "b.txt"
        );
        assert!(root.join("Shared/b.txt").is_file());

        // Not through the read-only link, and never outside the shared folder.
        assert!(send(&e.app, &ro.token, "", "c.txt", b"c").await.is_err());
        assert!(
            send(&e.app, &rw.token, "../Private", "x.txt", b"x")
                .await
                .is_err()
        );
        assert!(!root.join("Shared/c.txt").exists() && !root.join("Private/x.txt").exists());

        // Only folder links take files, and only from a folder that can be written to.
        std::fs::write(root.join("Shared/f.txt"), b"f").unwrap();
        let file = link(
            ShareTarget::File {
                library_id: lib,
                path: "Shared/f.txt".into(),
            },
            false,
        )
        .await
        .unwrap()
        .0;
        let on = || SharePatch {
            allow_upload: Some(true),
            ..Default::default()
        };
        assert!(
            update(
                State(e.app.clone()),
                e.caller.clone(),
                HeaderMap::new(),
                Path(file.id),
                Json(on())
            )
            .await
            .is_err()
        );
        assert!(
            update(
                State(e.app.clone()),
                e.caller.clone(),
                HeaderMap::new(),
                Path(ro.id),
                Json(on())
            )
            .await
            .is_ok()
        );
        e.app
            .state
            .write(
                move |c| Ok(c.execute("UPDATE libraries SET writable = 0 WHERE id = ?1", [lib])?),
            )
            .await
            .unwrap();
        assert!(link(folder(), true).await.is_err());
        assert!(send(&e.app, &rw.token, "", "d.txt", b"d").await.is_err());
    }
}
