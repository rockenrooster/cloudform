//! HTTP routes: server info, setup, sign-in, account, admin, devices and app distribution.
//! Library, files and sharing routes live in their own modules.

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router, middleware};
use cf_proto::*;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{Predicate, SizeAbove};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::app::{
    App, MIN_APP_VERSION_CODE, VERSION, hash_token, level_from, random_hex, random_token,
};
use crate::auth::{
    self, Admin, Caller, ClientInfo, Device, Web, check_new_password, hash_password,
};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, Library};
use crate::{health, mfa, net, scanner, webauthn};

type S = State<Arc<App>>;

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/info", get(info))
        .route("/device/home-proof", post(home_proof_answer))
        .route("/me", get(me))
        .route("/alerts", get(alerts))
        .route("/alerts/{id}/dismiss", post(dismiss_alert))
        .route("/setup", post(setup))
        .route("/admin/fs/browse", get(browse))
        .route("/auth/login", post(login))
        .route("/auth/mfa", post(mfa_step))
        .route("/auth/passkey/options", post(passkey_login_options))
        .route("/auth/logout", post(logout))
        .route("/account", patch(patch_account))
        .route("/account/password", post(change_password))
        .route("/account/totp/begin", post(totp_begin))
        .route("/account/totp/confirm", post(totp_confirm))
        .route("/account/recovery-codes", post(recovery_codes))
        .route("/account/sessions", get(sessions))
        .route("/account/sessions/{id}", delete(revoke_session))
        .route("/account/passkeys", get(passkeys))
        .route("/account/passkeys/options", post(passkey_reg_options))
        .route("/account/passkeys/finish", post(passkey_reg_finish))
        .route("/account/passkeys/{id}", delete(delete_passkey))
        .route("/libraries", get(libraries))
        .route("/admin/libraries", get(all_libraries).post(add_library))
        .route(
            "/admin/libraries/{id}",
            patch(patch_library).delete(delete_library),
        )
        .route("/admin/libraries/{id}/rescan", post(rescan_library))
        .route("/admin/users", get(users).post(add_user))
        .route("/admin/users/{id}", patch(patch_user).delete(delete_user))
        .route("/admin/settings", get(get_settings).put(put_settings))
        .route("/admin/restart", post(restart))
        .route("/admin/health", get(health_report))
        .route("/admin/self-check", post(self_check))
        .route("/admin/audit", get(audit))
        .route("/admin/diagnostics", get(crate::health::diagnostics))
        .route("/devices/pair-code", post(pair_code))
        .route("/admin/users/{id}/pair-code", post(pair_code_for))
        .route("/pair", post(pair))
        .route("/devices", get(devices))
        .route("/devices/{id}", patch(patch_device).delete(revoke_device))
        .route("/device/me", get(device_me))
        .route("/app/latest", get(app_latest))
        .merge(crate::library_api::routes())
        .merge(crate::groups::routes())
        .merge(crate::files::routes())
        .merge(crate::shares::api_routes())
        .merge(crate::updates::routes())
        .merge(crate::storage::routes())
        .merge(crate::setup_link::routes())
        .merge(crate::immich::routes())
        .merge(crate::music::routes())
        .merge(crate::cast::routes())
        .layer(DefaultBodyLimit::max(9 * 1024 * 1024));

    Router::new()
        .route("/health", get(health_ping))
        .nest("/api/v1", api)
        .merge(crate::shares::public_routes())
        .route("/app", get(app_page))
        .route("/app/{file}", get(apk))
        .route("/pair/{code}", get(pair_page))
        .fallback(crate::web::serve)
        .layer(middleware::from_fn(auth::csrf))
        .layer(middleware::from_fn_with_state(
            app.clone(),
            auth::security_headers,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::HeaderName::from_static(VERSION_HEADER),
            HeaderValue::from_static(VERSION),
        ))
        .layer(compression())
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(app)
}

fn compression() -> CompressionLayer<impl Predicate> {
    CompressionLayer::new().compress_when(SizeAbove::default().and(compressible))
}

/// Gzip only for the web app, the API's JSON and pages: text that shrinks a lot. A file's own
/// bytes (a song, a PDF, a text file, an archive) go as they are, with their length and byte
/// ranges, so a download shows its progress and can resume, and the PC doesn't spend its time
/// squeezing a FLAC for a phone.
fn compressible(
    _: StatusCode,
    _: axum::http::Version,
    h: &HeaderMap,
    _: &axum::http::Extensions,
) -> bool {
    if h.contains_key(header::CONTENT_DISPOSITION) {
        return false;
    }
    let ct = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ct = ct.split(';').next().unwrap_or("").trim();
    let ct = ct.to_ascii_lowercase();
    (ct.starts_with("text/") && ct != "text/event-stream")
        || matches!(
            ct.as_str(),
            "application/json"
                | "application/javascript"
                | "application/manifest+json"
                | "application/xml"
                | "application/wasm"
                | "image/svg+xml"
        )
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

async fn health_ping() -> Json<HealthPing> {
    Json(HealthPing {
        status: "ok".into(),
        version: VERSION.into(),
    })
}

async fn needs_setup(app: &Arc<App>) -> ApiResult<bool> {
    Ok(app
        .state
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0))? == 0))
        .await?)
}

async fn info(State(app): S, ClientInfo(client): ClientInfo) -> ApiResult<Json<ServerInfo>> {
    Ok(Json(ServerInfo {
        server_id: app.server_id.clone(),
        name: if client.home {
            app.settings().server_name
        } else {
            "CloudForm".into()
        },
        version: VERSION.into(),
        api: API_VERSION,
        needs_setup: needs_setup(&app).await?,
        home: client.home,
        min_app_version_code: MIN_APP_VERSION_CODE,
        music_sync: app.settings().music_sync,
    }))
}

/// Proves to a phone that this is its server before it sends its token over plain HTTP: the answer
/// needs the token's hash, which only this server keeps. Only requests straight from the home
/// network get one (none through a proxy), so a stranger who answers at the home address on some
/// other network can't fetch it through the public address.
async fn home_proof_answer(
    State(app): S,
    ClientInfo(client): ClientInfo,
    headers: HeaderMap,
    Json(r): Json<HomeProofRequest>,
) -> ApiResult<Json<HomeProof>> {
    let forwarded = ["x-forwarded-for", "forwarded", "x-real-ip"]
        .iter()
        .any(|h| headers.contains_key(*h));
    if !client.home || forwarded {
        return Err(AppError::home_only());
    }
    let nonce = hex::decode(&r.nonce)
        .ok()
        .filter(|n| n.len() == 32)
        .ok_or_else(|| AppError::bad("The question must be 32 bytes."))?;
    let handle = r.handle.to_ascii_lowercase();
    let hashes: Vec<String> = app
        .state
        .read(|c| {
            let mut st = c.prepare(
                "SELECT d.token_hash FROM devices d JOIN users u ON u.id = d.user_id
                 WHERE d.revoked_at IS NULL AND u.disabled = 0",
            )?;
            let rows = st.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<String>, _>>()?)
        })
        .await?;
    let key = hashes
        .iter()
        .filter_map(|h| <[u8; 32]>::try_from(hex::decode(h).ok()?).ok())
        .find(|k| home_proof::handle(k) == handle)
        .ok_or_else(|| AppError::not_found("No such phone."))?;
    Ok(Json(HomeProof {
        proof: home_proof::answer(&key, &nonce).to_hex().to_string(),
    }))
}

pub fn library_info(app: &App, lib: &Library, count: u64, admin: bool) -> LibraryInfo {
    let space = crate::fsutil::disk_space(&lib.path);
    LibraryInfo {
        id: lib.id,
        name: lib.name.clone(),
        path: admin.then(|| lib.path.display().to_string()),
        writable: lib.writable,
        online: lib.online(),
        item_count: count,
        free_bytes: space.map(|s| s.0),
        total_bytes: space.map(|s| s.1),
        tracked_by_path: app.scanner.tracked_by_path(lib.id),
        group_ids: vec![],
        kind: lib.kind.as_str().into(),
    }
}

async fn library_infos(app: &Arc<App>, caller: &Caller) -> ApiResult<Vec<LibraryInfo>> {
    list_libraries(app, caller.user.is_admin, |id| caller.can_see(id)).await
}

/// Every library, for Settings: admins manage the ones in groups they aren't in too.
async fn all_libraries(State(app): S, Admin(_c): Admin) -> ApiResult<Json<Vec<LibraryInfo>>> {
    Ok(Json(list_libraries(&app, true, |_| true).await?))
}

async fn list_libraries(
    app: &Arc<App>,
    admin: bool,
    keep: impl Fn(i64) -> bool,
) -> ApiResult<Vec<LibraryInfo>> {
    let libs: Vec<Library> = app.state.read(library::all).await?;
    let groups: Vec<(i64, i64)> = if admin {
        app.state
            .read(|c| {
                let mut st = c.prepare(
                    "SELECT library_id, group_id FROM group_libraries ORDER BY group_id",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await?
    } else {
        vec![]
    };
    let counts: std::collections::HashMap<i64, u64> = app
        .cache
        .read(|c| {
            let mut st = c.prepare("SELECT library_id, COUNT(*) FROM items GROUP BY library_id")?;
            let rows = st.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as u64))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?;
    // Photo and Files libraries: music ones live under Settings → Music sync.
    Ok(libs
        .iter()
        .filter(|l| keep(l.id) && !l.music())
        .map(|l| LibraryInfo {
            group_ids: groups.iter().filter(|g| g.0 == l.id).map(|g| g.1).collect(),
            ..library_info(app, l, counts.get(&l.id).copied().unwrap_or(0), admin)
        })
        .collect())
}

async fn me_of(app: &Arc<App>, caller: &Caller) -> ApiResult<Me> {
    let u = caller.user.clone();
    let user = app.state.read(move |c| auth::user_info(c, &u)).await?;
    Ok(Me {
        home_urls: if user.is_admin {
            net::home_urls(app)
        } else {
            vec![]
        },
        user,
        home: caller.client.home,
        libraries: library_infos(app, caller).await?,
        server_name: app.settings().server_name,
        version: VERSION.into(),
    })
}

async fn me(State(app): S, caller: Caller) -> ApiResult<Json<Me>> {
    Ok(Json(me_of(&app, &caller).await?))
}

async fn libraries(State(app): S, caller: Caller) -> ApiResult<Json<Vec<LibraryInfo>>> {
    Ok(Json(library_infos(&app, &caller).await?))
}

pub async fn user_alerts(app: &Arc<App>, user_id: i64, is_admin: bool) -> ApiResult<Vec<Alert>> {
    Ok(app
        .state
        .read(move |c| {
            let mut st = c.prepare(
                "SELECT id, key, level, title, detail, created_at FROM alerts
                 WHERE resolved_at IS NULL AND dismissed_at IS NULL AND (user_id = ?1 OR (user_id IS NULL AND ?2))
                 ORDER BY created_at DESC LIMIT 50",
            )?;
            let rows = st.query_map(params![user_id, is_admin], |r| {
                Ok(Alert {
                    id: r.get(0)?,
                    key: r.get(1)?,
                    level: level_from(&r.get::<_, String>(2)?),
                    title: r.get(3)?,
                    detail: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?)
}

async fn alerts(State(app): S, caller: Caller) -> ApiResult<Json<Vec<Alert>>> {
    Ok(Json(
        user_alerts(&app, caller.user.id, caller.user.is_admin).await?,
    ))
}

async fn dismiss_alert(
    State(app): S,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let (uid, admin) = (caller.user.id, caller.user.is_admin);
    app.state
        .write(move |c| {
            c.execute(
                "UPDATE alerts SET dismissed_at = ?3 WHERE id = ?1 AND (user_id = ?2 OR (user_id IS NULL AND ?4))",
                params![id, uid, now_ms(), admin],
            )?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// First-run setup
// ---------------------------------------------------------------------------

fn validate_username(u: &str) -> ApiResult<String> {
    let u = u.trim();
    if u.len() < 2 || u.len() > 40 || !u.chars().all(|c| c.is_alphanumeric() || "._-".contains(c)) {
        return Err(AppError::bad(
            "Usernames use 2–40 letters, numbers, dots, dashes or underscores.",
        ));
    }
    Ok(u.to_string())
}

/// Checks a new library folder: exists, absolute, not inside another library or CloudForm's data.
async fn validate_new_library(app: &Arc<App>, nl: &NewLibrary) -> ApiResult<std::path::PathBuf> {
    let p = std::path::PathBuf::from(nl.path.trim());
    if !p.is_absolute() {
        return Err(AppError::bad("Pick a full folder path, like D:\\Photos."));
    }
    if !p.is_dir() {
        return Err(AppError::bad("That folder doesn't exist or can't be read."));
    }
    let p = std::fs::canonicalize(&p).map(strip_verbatim).unwrap_or(p);
    let data = std::fs::canonicalize(&app.paths.data)
        .map(strip_verbatim)
        .unwrap_or(app.paths.data.clone());
    if p.starts_with(&data) || data.starts_with(&p) {
        return Err(AppError::bad(
            "That folder overlaps CloudForm's own data folder. Pick another.",
        ));
    }
    let libs = app.state.read(library::all).await?;
    for l in libs {
        if p.starts_with(&l.path) || l.path.starts_with(&p) {
            return Err(AppError::bad(format!(
                "That folder overlaps the library \"{}\". Libraries can't be inside each other.",
                l.name
            )));
        }
    }
    for (what, dir) in own_folders(app) {
        let d = crate::fsutil::resolved(&dir);
        if p.starts_with(&d) || d.starts_with(&p) {
            return Err(AppError::bad(format!(
                "That folder holds the folder CloudForm keeps its {what} in ({}), which everyone who sees the library could then download. Move them first (Settings → Backups, or Thumbnails for the cache), or pick another folder.",
                d.display()
            )));
        }
    }
    if std::fs::read_dir(&p).is_err() {
        return Err(AppError::bad(grant_fix(&p, nl.writable)));
    }
    Ok(p)
}

use crate::fsutil::strip_verbatim;

/// Folders CloudForm keeps its own copies in, when set outside its data folder: the nightly state
/// snapshots (account secrets, link addresses) and the cache. Never inside a library, where Files
/// would let anyone who sees it download them.
fn own_folders(app: &App) -> Vec<(&'static str, std::path::PathBuf)> {
    let s = app.settings();
    let mut out = vec![("state snapshots", crate::tasks::snapshot_dir(app))];
    if let Some(d) = s
        .thumbs
        .cache_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        out.push(("cache", std::path::PathBuf::from(d)));
    }
    out
}

/// What to run (as administrator) so the service may use a folder. cloudform.exe isn't on PATH, so
/// it's named in full: the supervisor's copy in the install folder (this process runs from
/// `<install>\versions\<version>\`), or this exe when it isn't installed.
fn grant_fix(p: &std::path::Path, writable: bool) -> String {
    let me = std::env::current_exe().unwrap_or_else(|_| "cloudform.exe".into());
    let exe = match me.parent().and_then(std::path::Path::parent) {
        Some(v) if v.file_name().is_some_and(|n| n == "versions") => v
            .parent()
            .map_or_else(|| me.clone(), |install| install.join("cloudform.exe")),
        _ => me.clone(),
    };
    format!(
        "CloudForm can't {} this folder. Fix: in PowerShell run as administrator  & \"{}\" grant \"{}\"{}",
        if writable { "write to" } else { "read" },
        exe.display(),
        p.display(),
        if writable { " --write" } else { "" }
    )
}

async fn insert_library(
    app: &Arc<App>,
    nl: &NewLibrary,
    path: std::path::PathBuf,
) -> ApiResult<Library> {
    let name = if nl.name.trim().is_empty() {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    } else {
        nl.name.trim().to_string()
    };
    let lib = Library {
        id: 0,
        name,
        path,
        writable: nl.writable,
        marker_id: random_hex(12),
        kind: if nl.music {
            library::Kind::Music
        } else if nl.files {
            library::Kind::Files
        } else {
            library::Kind::Photos
        },
    };
    if lib.writable {
        lib.write_marker(&app.server_id)
            .map_err(|_| AppError::bad(grant_fix(&lib.path, true)))?;
    }
    let l2 = lib.clone();
    let id = app
        .state
        .write(move |c| {
            c.execute(
                "INSERT INTO libraries(name, path, writable, marker_id, created_at, kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![l2.name, l2.path.display().to_string(), l2.writable, l2.marker_id, now_ms(),
                    l2.kind.as_str()],
            )?;
            Ok(c.last_insert_rowid())
        })
        .await?;
    let lib = Library { id, ..lib };
    if lib.kind == library::Kind::Files {
        // Never scanned: Files reads folders as they are.
        return Ok(lib);
    }
    if lib.music() {
        crate::music::start_library(app, &lib);
        return Ok(lib);
    }
    scanner::watch(app, &lib);
    let (a, l) = (app.clone(), lib.clone());
    tokio::spawn(async move {
        if let Err(e) = scanner::full_scan(&a, &l).await {
            tracing::warn!("first scan of {}: {e:#}", l.name);
        }
    });
    Ok(lib)
}

async fn setup(
    State(app): S,
    ClientInfo(client): ClientInfo,
    headers: HeaderMap,
    Json(req): Json<SetupRequest>,
) -> ApiResult<Response> {
    if !client.home {
        return Err(AppError::home_only());
    }
    if !needs_setup(&app).await? {
        return Err(AppError::conflict(
            "CloudForm is already set up. Sign in instead.",
        ));
    }
    let username = validate_username(&req.username)?;
    check_new_password(&req.password)?;
    let mut paths = vec![];
    for nl in &req.libraries {
        paths.push(validate_new_library(&app, nl).await?);
    }
    let hash = hash_password(&req.password)?;
    let display = if req.display_name.trim().is_empty() {
        username.clone()
    } else {
        req.display_name.trim().to_string()
    };
    let user_id = app
        .state
        .write(move |c| {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
            if n > 0 {
                return Err(AppError::conflict("CloudForm is already set up.").into());
            }
            c.execute(
                "INSERT INTO users(username, display_name, password_hash, is_admin, created_at) VALUES (?1, ?2, ?3, 1, ?4)",
                params![username, display, hash, now_ms()],
            )?;
            Ok(c.last_insert_rowid())
        })
        .await?;
    let mut first_writable = None;
    for (nl, p) in req.libraries.iter().zip(paths) {
        let lib = insert_library(&app, nl, p).await?;
        if lib.writable && first_writable.is_none() {
            first_writable = Some(lib.id);
        }
    }
    let mut s = app.settings();
    if let Some(n) = req.server_name.filter(|n| !n.trim().is_empty()) {
        s.server_name = n.trim().to_string();
    }
    s.backup.default_library_id = first_writable;
    app.save_settings(s).await?;
    app.audit(Some(user_id), client.ip, "setup", "first-run setup")
        .await;
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let token = auth::create_session(&app, user_id, client.ip, &ua).await?;
    let u = app
        .state
        .read(move |c| auth::load_user(c, user_id))
        .await?
        .ok_or_else(|| AppError::internal("user"))?;
    let libs = app
        .state
        .read({
            let u = u.clone();
            move |c| auth::granted_libraries(c, &u)
        })
        .await?;
    let caller = Caller {
        user: u,
        device_id: None,
        session_id: None,
        client,
        libs,
        trueform: false,
    };
    let me = me_of(&app, &caller).await?;
    Ok((
        [(
            header::SET_COOKIE,
            auth::session_cookie(&token, client.https),
        )],
        Json(me),
    )
        .into_response())
}

#[derive(Deserialize)]
struct BrowseQuery {
    #[serde(default)]
    path: String,
}

/// Folder picker for the setup wizard and the libraries page (admin at home, or during setup).
async fn browse(
    State(app): S,
    parts: axum::http::request::Parts,
    Query(q): Query<BrowseQuery>,
) -> ApiResult<Json<BrowseResponse>> {
    let mut parts = parts;
    let allowed = if needs_setup(&app).await? {
        net::client(&app, &parts).home
    } else {
        use axum::extract::FromRequestParts;
        Admin::from_request_parts(&mut parts, &app).await.is_ok()
    };
    if !allowed {
        return Err(AppError::home_only());
    }
    if q.path.trim().is_empty() {
        let mut entries = vec![];
        for d in b'A'..=b'Z' {
            let root = format!("{}:\\", d as char);
            if std::path::Path::new(&root).is_dir() {
                entries.push(BrowseEntry {
                    name: root.clone(),
                    path: root,
                });
            }
        }
        if entries.is_empty() {
            entries.push(BrowseEntry {
                name: "/".into(),
                path: "/".into(),
            });
        }
        return Ok(Json(BrowseResponse {
            path: String::new(),
            parent: None,
            entries,
        }));
    }
    let p = std::path::PathBuf::from(q.path.trim());
    let rd = std::fs::read_dir(&p).map_err(|_| AppError::bad("That folder can't be read."))?;
    let mut entries: Vec<BrowseEntry> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (!name.starts_with('.')
                && !name.starts_with('$')
                && name != "System Volume Information")
                .then(|| BrowseEntry {
                    path: e.path().display().to_string(),
                    name,
                })
        })
        .collect();
    entries.sort_by_key(|e| e.name.to_lowercase());
    let parent = p
        .parent()
        .map(|x| x.display().to_string())
        .or(Some(String::new()));
    Ok(Json(BrowseResponse {
        path: p.display().to_string(),
        parent,
        entries,
    }))
}

// ---------------------------------------------------------------------------
// Sign-in
// ---------------------------------------------------------------------------

async fn login(
    State(app): S,
    ClientInfo(client): ClientInfo,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> ApiResult<Response> {
    auth::https_or_home(&client)?;
    let ip_key = format!("login-ip:{}", client.ip);
    // The account's own limit stops guessing spread over many addresses. At home it doesn't apply,
    // so nobody outside can keep the owner locked out (the address's own limit still does).
    let user_key =
        (!client.home).then(|| format!("login-user:{}", req.username.trim().to_lowercase()));
    let keys: Vec<&str> = [Some(ip_key.as_str()), user_key.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    app.limiter.begin(&keys)?;
    let name = req.username.clone();
    let user = app
        .state
        .read(move |c| auth::load_user_by_name(c, &name))
        .await
        .inspect_err(|_| app.limiter.undo(&keys))?;
    let pw_ok = match &user {
        Some(u) => auth::check_password(&u.password_hash, &req.password).await,
        None => {
            // Same cost as a real check, so timing doesn't reveal which usernames exist.
            let _ = auth::check_password(
                "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b+dWRWJTmaaJObG",
                &req.password,
            )
            .await;
            false
        }
    };
    let Some(user) = user.filter(|u| pw_ok && !u.disabled) else {
        app.audit(
            None,
            client.ip,
            "login_failed",
            req.username.chars().take(60).collect::<String>(),
        )
        .await;
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::UNAUTHORIZED,
            "Wrong username or password.",
        ));
    };
    app.limiter.undo(&keys);
    // The password is only ever seen here: it unlocks the account's encrypted groups.
    crate::private::password_unlock(&app, user.id, &req.password).await;
    // Every account signs in with a code from an authenticator app (like Google Authenticator).
    // An account without one yet may only sign in from a browser at home, to set it up; until
    // then its session can do nothing else (see `auth::Caller`).
    if !user.has_totp {
        if req.device.is_some() || !client.home {
            return Err(AppError::new(
                StatusCode::FORBIDDEN,
                codes::MFA_SETUP_REQUIRED,
                "This account needs two-step sign-in with an authenticator app (like Google Authenticator). Sign in once in a browser at home to set it up, or open the setup link you were sent.",
            ));
        }
    } else {
        let token = random_token(24);
        let mut methods = vec!["totp".to_string()];
        let uid = user.id;
        let pk: i64 = app
            .state
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM passkeys WHERE user_id = ?1",
                    [uid],
                    |r| r.get(0),
                )?)
            })
            .await?;
        if pk > 0 {
            methods.push("passkey".into());
        }
        methods.push("recovery".into());
        let mut pending = app.pending_mfa.lock().unwrap_or_else(|p| p.into_inner());
        let now = now_ms();
        pending.retain(|_, p| now - p.created_at < 5 * 60_000);
        pending.insert(
            token.clone(),
            crate::app::PendingMfa {
                user_id: user.id,
                device: req.device,
                created_at: now,
                attempts: 0,
                webauthn_challenge: None,
            },
        );
        return Ok(Json(LoginResponse {
            status: LoginStatus::MfaRequired,
            user: None,
            mfa_token: Some(token),
            methods,
            device: None,
        })
        .into_response());
    }
    if let Some(k) = &user_key {
        app.limiter.ok(k);
    }
    finish_login(&app, user.id, req.device, client, &headers).await
}

/// Final step of a sign-in: a session cookie for browsers, a device token for phones.
pub(crate) async fn finish_login(
    app: &Arc<App>,
    user_id: i64,
    device: Option<DeviceHello>,
    client: net::Client,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let info = app
        .state
        .read(move |c| {
            let u = auth::load_user(c, user_id)?.ok_or_else(|| anyhow::anyhow!("user"))?;
            auth::user_info(c, &u)
        })
        .await?;
    if let Some(d) = device {
        let alert = format!(
            "\"{}\" signed in as {} at {}. If that wasn't you, remove it under Settings → Devices and change your password.",
            d.name.chars().take(60).collect::<String>(),
            info.username,
            client.ip
        );
        let pr = create_device(app, user_id, d, client.ip, "cloudform".into()).await?;
        app.raise_alert(
            &format!("login:{}", random_token(6)),
            Some(user_id),
            Level::Warn,
            "New phone signed in",
            &alert,
        )
        .await;
        return Ok(Json(LoginResponse {
            status: LoginStatus::Ok,
            user: Some(info),
            mfa_token: None,
            methods: vec![],
            device: Some(pr),
        })
        .into_response());
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let token = auth::create_session(app, user_id, client.ip, &ua).await?;
    Ok((
        [(
            header::SET_COOKIE,
            auth::session_cookie(&token, client.https),
        )],
        Json(LoginResponse {
            status: LoginStatus::Ok,
            user: Some(info),
            mfa_token: None,
            methods: vec![],
            device: None,
        }),
    )
        .into_response())
}

fn rp_and_origin(app: &Arc<App>, headers: &HeaderMap, client: &net::Client) -> (String, String) {
    let origin = net::base_url(app, headers, client);
    let rp = url::Url::parse(&origin)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "localhost".into());
    (rp, origin)
}

async fn mfa_step(
    State(app): S,
    ClientInfo(client): ClientInfo,
    headers: HeaderMap,
    Json(req): Json<MfaRequest>,
) -> ApiResult<Response> {
    auth::https_or_home(&client)?;
    let ip_key = format!("mfa-ip:{}", client.ip);
    app.limiter.begin(&[&ip_key])?;
    let (user_id, device, challenge) =
        begun_sign_in(&app, &req.mfa_token).inspect_err(|_| app.limiter.undo(&[&ip_key]))?;
    // Codes guessed from many addresses still meet a limit: the account's own (not at home).
    let user_key = (!client.home).then(|| format!("mfa-user:{user_id}"));
    let mut keys = vec![ip_key.as_str()];
    if let Some(k) = &user_key {
        let begun = app.limiter.begin(&[k]);
        begun.inspect_err(|_| app.limiter.undo(&keys))?;
        keys.push(k);
    }
    let code = req.code.clone().unwrap_or_default();
    let check = async {
        Ok::<bool, AppError>(match req.method.as_str() {
            "totp" => {
                app.state
                    .read(move |c| {
                        let s: Option<String> = c.query_row(
                            "SELECT totp_secret FROM users WHERE id = ?1 AND totp_enabled = 1",
                            [user_id],
                            |r| r.get(0),
                        )?;
                        Ok(s.map(|s| mfa::check_code(user_id, &s, &code))
                            .unwrap_or(false))
                    })
                    .await?
            }
            "recovery" => {
                app.state
                    .write(move |c| mfa::use_recovery_code(c, user_id, &code))
                    .await?
            }
            "passkey" => {
                let (Some(cred), Some(ch)) = (req.passkey.clone(), challenge) else {
                    return Err(AppError::bad("Passkey response missing."));
                };
                let (rp, origin) = rp_and_origin(&app, &headers, &client);
                verify_passkey(&app, user_id, &cred, &ch, &origin, &rp).await
            }
            _ => return Err(AppError::bad("Unknown sign-in method.")),
        })
    };
    // Only a code that was looked at and is wrong counts.
    if !check.await.inspect_err(|_| app.limiter.undo(&keys))? {
        app.audit(Some(user_id), client.ip, "mfa_failed", req.method.clone())
            .await;
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::UNAUTHORIZED,
            "That code didn't work. Check it and try again.",
        ));
    }
    app.pending_mfa
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&req.mfa_token);
    for k in keys {
        app.limiter.ok(k);
    }
    finish_login(&app, user_id, device, client, &headers).await
}

/// The sign-in a second step is for (at most five tries, within five minutes of the password): its
/// account, the phone signing in and a passkey's challenge.
type Begun = (i64, Option<DeviceHello>, Option<Vec<u8>>);
fn begun_sign_in(app: &App, token: &str) -> ApiResult<Begun> {
    let late = || {
        AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::EXPIRED,
            "That sign-in took too long. Start again.",
        )
    };
    let mut pending = app.pending_mfa.lock().unwrap_or_else(|p| p.into_inner());
    let p = pending.get_mut(token).ok_or_else(late)?;
    if now_ms() - p.created_at > 5 * 60_000 || p.attempts >= 5 {
        pending.remove(token);
        return Err(late());
    }
    p.attempts += 1;
    Ok((p.user_id, p.device.clone(), p.webauthn_challenge.clone()))
}

async fn verify_passkey(
    app: &Arc<App>,
    user_id: i64,
    cred: &serde_json::Value,
    ch: &[u8],
    origin: &str,
    rp: &str,
) -> bool {
    let Some(cid) = webauthn::credential_id(cred) else {
        return false;
    };
    let row: Option<(i64, Vec<u8>, i64, i64)> = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT id, public_key, alg, sign_count FROM passkeys WHERE user_id = ?1 AND credential_id = ?2",
                params![user_id, cid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?)
        })
        .await
        .ok()
        .flatten();
    let Some((id, key, alg, count)) = row else {
        return false;
    };
    match webauthn::verify_assertion(cred, ch, origin, rp, &key, alg, count as u32) {
        Ok(n) => {
            let _ = app
                .state
                .write(move |c| {
                    c.execute(
                        "UPDATE passkeys SET sign_count = ?2, last_used_at = ?3 WHERE id = ?1",
                        params![id, n, now_ms()],
                    )?;
                    Ok(())
                })
                .await;
            true
        }
        Err(e) => {
            tracing::info!("passkey rejected: {e:#}");
            false
        }
    }
}

async fn passkey_login_options(
    State(app): S,
    ClientInfo(client): ClientInfo,
    headers: HeaderMap,
    Json(req): Json<PasskeyOptionsRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let user_id = {
        let p = app.pending_mfa.lock().unwrap_or_else(|p| p.into_inner());
        p.get(&req.mfa_token).map(|p| p.user_id).ok_or_else(|| {
            AppError::new(
                StatusCode::UNAUTHORIZED,
                codes::EXPIRED,
                "Start the sign-in again.",
            )
        })?
    };
    let ids: Vec<String> = app
        .state
        .read(move |c| {
            let mut st = c.prepare("SELECT credential_id FROM passkeys WHERE user_id = ?1")?;
            let rows = st.query_map([user_id], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut ch = vec![0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut ch);
    if let Some(p) = app
        .pending_mfa
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_mut(&req.mfa_token)
    {
        p.webauthn_challenge = Some(ch.clone());
    }
    let (rp, _) = rp_and_origin(&app, &headers, &client);
    Ok(Json(webauthn::request_options(&ch, &rp, &ids)))
}

async fn logout(State(app): S, Web(caller): Web) -> ApiResult<Response> {
    if let Some(sid) = caller.session_id {
        app.state
            .write(move |c| Ok(c.execute("DELETE FROM sessions WHERE id = ?1", [sid])?))
            .await?;
    }
    Ok((
        [(header::SET_COOKIE, auth::clear_session_cookie())],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Account
// ---------------------------------------------------------------------------

/// The caller's own settings, from a browser or a phone: for now whether their albums show to
/// everyone who sees photos in them.
async fn patch_account(
    State(app): S,
    caller: Caller,
    Json(p): Json<AccountPatch>,
) -> ApiResult<Json<UserInfo>> {
    let id = caller.user.id;
    if p.share_albums.is_some() || p.share_albums_edit.is_some() {
        let (share, edit) = (p.share_albums, p.share_albums_edit);
        let now = app
            .state
            .write(move |c| {
                if let Some(on) = share {
                    c.execute(
                        "UPDATE users SET share_albums = ?2 WHERE id = ?1",
                        params![id, on],
                    )?;
                }
                if let Some(on) = edit {
                    c.execute(
                        "UPDATE users SET share_albums_edit = ?2 WHERE id = ?1",
                        params![id, on],
                    )?;
                }
                auth::album_sharing(c, id)
            })
            .await?;
        app.audit(
            Some(id),
            caller.client.ip,
            "share_albums",
            match now {
                (false, _) => "off",
                (true, false) => "on, to see",
                (true, true) => "on, to see and change",
            }
            .to_string(),
        )
        .await;
    }
    let user = caller.user.clone();
    Ok(Json(
        app.state.read(move |c| auth::user_info(c, &user)).await?,
    ))
}

async fn change_password(
    State(app): S,
    Web(caller): Web,
    Json(req): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    if !auth::confirm_password(&app, &caller.user, &req.current).await? {
        return Err(AppError::bad("The current password isn't right."));
    }
    check_new_password(&req.new)?;
    let h = hash_password(&req.new)?;
    let (uid, sid) = (
        caller.user.id,
        caller.session_id.clone().unwrap_or_default(),
    );
    app.state
        .write(move |c| {
            c.execute(
                "UPDATE users SET password_hash = ?2 WHERE id = ?1",
                params![uid, h],
            )?;
            // Sign out everywhere else.
            c.execute(
                "DELETE FROM sessions WHERE user_id = ?1 AND id != ?2",
                params![uid, sid],
            )?;
            Ok(())
        })
        .await?;
    crate::private::password_changed(&app, uid, &req.new).await;
    app.audit(Some(uid), caller.client.ip, "password_changed", "")
        .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
struct TotpBeginRequest {
    /// Needed to switch an account that already has an authenticator app to a new one.
    #[serde(default)]
    password: Option<String>,
}

async fn totp_begin(
    State(app): S,
    Web(caller): Web,
    Json(req): Json<TotpBeginRequest>,
) -> ApiResult<Json<TotpBegin>> {
    if caller.user.has_totp
        && !auth::confirm_password(&app, &caller.user, req.password.as_deref().unwrap_or(""))
            .await?
    {
        return Err(AppError::bad(
            "Enter your password to move two-step sign-in to a new authenticator app.",
        ));
    }
    let secret = mfa::new_secret();
    let issuer = app.settings().server_name;
    let t = mfa::totp(secret.clone(), &caller.user.username, &issuer)?;
    let url = t.get_url();
    // The current app (if any) keeps working until a code from the new one confirms it.
    app.pending_totp
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(caller.user.id, (hex::encode(&secret), now_ms()));
    Ok(Json(TotpBegin {
        secret: t.get_secret_base32(),
        qr_svg: mfa::qr_svg(&url),
        otpauth_url: url,
    }))
}

async fn totp_confirm(
    State(app): S,
    Web(caller): Web,
    Json(req): Json<CodeRequest>,
) -> ApiResult<Json<RecoveryCodes>> {
    let uid = caller.user.id;
    let pending = app
        .pending_totp
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&uid)
        .filter(|(_, at)| now_ms() - at < 15 * 60_000)
        .map(|(s, _)| s.clone());
    let Some(secret) = pending else {
        return Err(AppError::bad(
            "That setup expired. Start again to get a new QR code.",
        ));
    };
    if !mfa::check_code(uid, &secret, &req.code) {
        return Err(AppError::bad(
            "That code didn't match. Check the time on your phone and try again.",
        ));
    }
    let codes = app
        .state
        .write(move |c| {
            c.execute(
                "UPDATE users SET totp_secret = ?2, totp_enabled = 1 WHERE id = ?1",
                params![uid, secret],
            )?;
            mfa::regenerate_recovery_codes(c, uid)
        })
        .await?;
    app.pending_totp
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&uid);
    let what = if caller.user.has_totp {
        "totp_replaced"
    } else {
        "totp_enabled"
    };
    app.audit(Some(uid), caller.client.ip, what, "").await;
    Ok(Json(RecoveryCodes { codes }))
}

async fn recovery_codes(
    State(app): S,
    Web(caller): Web,
    Json(req): Json<PasswordConfirm>,
) -> ApiResult<Json<RecoveryCodes>> {
    if !auth::confirm_password(&app, &caller.user, &req.password).await? {
        return Err(AppError::bad("The password isn't right."));
    }
    let uid = caller.user.id;
    let codes = app
        .state
        .write(move |c| mfa::regenerate_recovery_codes(c, uid))
        .await?;
    Ok(Json(RecoveryCodes { codes }))
}

async fn sessions(State(app): S, Web(caller): Web) -> ApiResult<Json<Vec<SessionInfo>>> {
    let (uid, cur) = (
        caller.user.id,
        caller.session_id.clone().unwrap_or_default(),
    );
    Ok(Json(
        app.state
            .read(move |c| {
                let mut st = c.prepare(
                    "SELECT id, created_at, last_seen_at, ip, user_agent FROM sessions WHERE user_id = ?1 ORDER BY last_seen_at DESC",
                )?;
                let rows = st.query_map([uid], |r| {
                    let id: String = r.get(0)?;
                    Ok(SessionInfo {
                        current: id == cur,
                        id: id[..16].to_string(),
                        created_at: r.get(1)?,
                        last_seen_at: r.get(2)?,
                        ip: r.get(3)?,
                        user_agent: r.get(4)?,
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?,
    ))
}

async fn revoke_session(
    State(app): S,
    Web(caller): Web,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if id.len() < 8 {
        return Err(AppError::bad("Unknown session."));
    }
    let uid = caller.user.id;
    app.state
        .write(move |c| {
            c.execute(
                "DELETE FROM sessions WHERE user_id = ?1 AND substr(id, 1, ?3) = ?2",
                params![uid, id, id.len() as i64],
            )?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn passkeys(State(app): S, Web(caller): Web) -> ApiResult<Json<Vec<PasskeyInfo>>> {
    let uid = caller.user.id;
    Ok(Json(
        app.state
            .read(move |c| {
                let mut st = c.prepare("SELECT id, name, created_at, last_used_at FROM passkeys WHERE user_id = ?1 ORDER BY id")?;
                let rows = st.query_map([uid], |r| {
                    Ok(PasskeyInfo { id: r.get(0)?, name: r.get(1)?, created_at: r.get(2)?, last_used_at: r.get(3)? })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?,
    ))
}

async fn passkey_reg_options(
    State(app): S,
    Web(caller): Web,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let uid = caller.user.id;
    let ids: Vec<String> = app
        .state
        .read(move |c| {
            let mut st = c.prepare("SELECT credential_id FROM passkeys WHERE user_id = ?1")?;
            let rows = st.query_map([uid], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut ch = vec![0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut ch);
    app.passkey_challenges
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(uid, (ch.clone(), now_ms()));
    let (rp, _) = rp_and_origin(&app, &headers, &caller.client);
    Ok(Json(webauthn::creation_options(
        &ch,
        &rp,
        uid,
        &caller.user.username,
        &caller.user.display_name,
        &ids,
    )))
}

async fn passkey_reg_finish(
    State(app): S,
    Web(caller): Web,
    headers: HeaderMap,
    Json(req): Json<PasskeyRegister>,
) -> ApiResult<Json<PasskeyInfo>> {
    let uid = caller.user.id;
    let (ch, at) = app
        .passkey_challenges
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&uid)
        .ok_or_else(|| AppError::bad("Start adding the passkey again."))?;
    if now_ms() - at > 5 * 60_000 {
        return Err(AppError::bad(
            "That took too long. Start adding the passkey again.",
        ));
    }
    let (rp, origin) = rp_and_origin(&app, &headers, &caller.client);
    let nc = webauthn::finish_registration(&req.credential, &ch, &origin, &rp).map_err(|e| {
        tracing::info!("passkey registration rejected: {e:#}");
        AppError::bad("That passkey couldn't be added. Try again.")
    })?;
    let name = if req.name.trim().is_empty() {
        "Passkey".to_string()
    } else {
        req.name.trim().chars().take(60).collect()
    };
    let now = now_ms();
    let n2 = name.clone();
    let id = app
        .state
        .write(move |c| {
            c.execute(
                "INSERT INTO passkeys(user_id, name, credential_id, public_key, alg, sign_count, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![uid, n2, nc.id, nc.cose_key, nc.alg, nc.sign_count, now],
            )?;
            Ok(c.last_insert_rowid())
        })
        .await?;
    app.audit(Some(uid), caller.client.ip, "passkey_added", name.clone())
        .await;
    Ok(Json(PasskeyInfo {
        id,
        name,
        created_at: now,
        last_used_at: None,
    }))
}

async fn delete_passkey(
    State(app): S,
    Web(caller): Web,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let uid = caller.user.id;
    app.state
        .write(move |c| {
            Ok(c.execute(
                "DELETE FROM passkeys WHERE id = ?1 AND user_id = ?2",
                params![id, uid],
            )?)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Admin: libraries, users, settings, health, audit
// ---------------------------------------------------------------------------

async fn add_library(
    State(app): S,
    Admin(caller): Admin,
    Json(nl): Json<NewLibrary>,
) -> ApiResult<Json<LibraryInfo>> {
    let p = validate_new_library(&app, &nl).await?;
    let lib = insert_library(&app, &nl, p).await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "library_added",
        lib.path.display().to_string(),
    )
    .await;
    if lib.writable && lib.photos() && app.settings().backup.default_library_id.is_none() {
        let mut s = app.settings();
        s.backup.default_library_id = Some(lib.id);
        app.save_settings(s).await?;
    }
    Ok(Json(library_info(&app, &lib, 0, true)))
}

async fn patch_library(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
    Json(p): Json<LibraryPatch>,
) -> ApiResult<Json<LibraryInfo>> {
    let mut lib = app
        .state
        .read(move |c| library::load(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("No such library."))?;
    if let Some(n) = p.name.filter(|n| !n.trim().is_empty()) {
        lib.name = n.trim().to_string();
    }
    if let Some(w) = p.writable {
        if w && !lib.writable {
            lib.writable = true;
            lib.write_marker(&app.server_id)
                .map_err(|_| AppError::bad(grant_fix(&lib.path, true)))?;
        }
        // An encrypted group's folder stays writable: files copied in later are encrypted at the
        // next rescan, which a read-only folder would never allow.
        if !w
            && lib.writable
            && app
                .state
                .read(move |c| crate::private::group_of_library(c, id))
                .await?
                .is_some()
        {
            return Err(AppError::bad(
                "This folder's group is encrypted, so it stays writable: new files in it are encrypted only while CloudForm can write there.",
            ));
        }
        lib.writable = w;
    }
    let l2 = lib.clone();
    app.state
        .write(move |c| {
            c.execute(
                "UPDATE libraries SET name = ?2, writable = ?3 WHERE id = ?1",
                params![l2.id, l2.name, l2.writable],
            )?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "library_changed",
        lib.name.clone(),
    )
    .await;
    Ok(Json(library_info(&app, &lib, 0, true)))
}

async fn delete_library(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let music = app
        .state
        .read(move |c| library::load(c, id))
        .await?
        .is_some_and(|l| l.music());
    if music {
        // Its files stay on the PC; phones see them leave on their next sync.
        crate::music::unwatch(&app, id);
        app.cache
            .write(move |c| Ok(c.execute("DELETE FROM music WHERE library_id = ?1", [id])?))
            .await?;
        app.state
            .write(move |c| Ok(c.execute("DELETE FROM libraries WHERE id = ?1", [id])?))
            .await?;
        app.audit(
            Some(caller.user.id),
            caller.client.ip,
            "library_removed",
            id.to_string(),
        )
        .await;
        return Ok(StatusCode::NO_CONTENT);
    }
    if app
        .state
        .read(move |c| crate::private::group_of_library(c, id))
        .await?
        .is_some()
    {
        return Err(AppError::bad(
            "This folder's photos are encrypted for its group. Turn off the group's encryption first (Settings → Groups).",
        ));
    }
    scanner::unwatch(&app, id);
    let app2 = app.clone();
    app.cache
        .write(move |c| {
            let uids: Vec<String> = {
                let mut st = c.prepare("SELECT uid FROM items WHERE library_id = ?1")?;
                let rows = st.query_map([id], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let tx = c.transaction()?;
            for u in uids {
                tx.execute("DELETE FROM items WHERE uid = ?1", [&u])?;
                tx.execute(
                    "INSERT INTO tombstones(uid, seq) VALUES (?1, ?2) ON CONFLICT(uid) DO UPDATE SET seq = excluded.seq",
                    params![u, app2.next_seq()],
                )?;
            }
            tx.execute("DELETE FROM hashes WHERE library_id = ?1", [id])?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.state
        .write(move |c| {
            c.execute("DELETE FROM path_ids WHERE library_id = ?1", [id])?;
            Ok(c.execute("DELETE FROM libraries WHERE id = ?1", [id])?)
        })
        .await?;
    let mut s = app.settings();
    if s.backup.default_library_id == Some(id) {
        s.backup.default_library_id = None;
        app.save_settings(s).await?;
    }
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "library_removed",
        id.to_string(),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn rescan_library(
    State(app): S,
    Admin(_c): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let lib = app
        .state
        .read(move |c| library::load(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("No such library."))?;
    let a = app.clone();
    tokio::spawn(async move {
        let r = match lib.kind {
            // Every file read again for its checksum, not only the walk.
            library::Kind::Music => crate::music::rescan(&a, &lib).await,
            // Files that couldn't be read get another try, too.
            library::Kind::Photos => {
                scanner::retry_unreadable(&a, Some(lib.id)).await;
                scanner::full_scan(&a, &lib).await
            }
            library::Kind::Files => Ok(()),
        };
        if let Err(e) = r {
            tracing::warn!("rescan {}: {e:#}", lib.name);
        }
    });
    Ok(StatusCode::ACCEPTED)
}

fn admin_user(c: &rusqlite::Connection, u: &auth::UserRow) -> anyhow::Result<AdminUser> {
    let created_at: i64 =
        c.query_row("SELECT created_at FROM users WHERE id = ?1", [u.id], |r| {
            r.get(0)
        })?;
    // Photo libraries: who syncs a music library is chosen under Settings → Music sync.
    let mut st = c.prepare(
        "SELECT g.library_id FROM library_grants g JOIN libraries l ON l.id = g.library_id
         WHERE g.user_id = ?1 AND l.kind IN ('photos', 'files') ORDER BY g.library_id",
    )?;
    let library_ids = st
        .query_map([u.id], |r| r.get(0))?
        .collect::<Result<Vec<i64>, _>>()?;
    let (lib, template): (Option<i64>, Option<String>) = c.query_row(
        "SELECT backup_library_id, backup_template FROM users WHERE id = ?1",
        [u.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let backup_dir = match lib {
        Some(id) => library::load(c, id)?
            .map(|l| dest_folder(&l.path, template.as_deref().unwrap_or("")))
            .map(|p| p.display().to_string()),
        None => None,
    };
    Ok(AdminUser {
        user: auth::user_info(c, u)?,
        library_ids,
        disabled: u.disabled,
        created_at,
        backup_dir,
    })
}

/// The folder a backup template starts in: the library plus the folders before any `{token}`
/// (`Family/In-laws/{year}` in `D:\Media` → `D:\Media\Family\In-laws`).
pub(crate) fn dest_folder(lib: &std::path::Path, template: &str) -> std::path::PathBuf {
    template
        .split('/')
        .take_while(|s| !s.contains('{'))
        .filter(|s| !s.is_empty())
        .fold(lib.to_path_buf(), |p, s| p.join(s))
}

/// Where an admin wants an account's phones to back up: any folder on the PC. Inside a writable
/// library it's that library plus a fixed folder in front of the usual template; outside every
/// library it becomes a writable library of its own.
pub(crate) async fn backup_dest_for(app: &Arc<App>, dir: &str) -> ApiResult<(Library, String)> {
    let template = app.settings().backup.default_template;
    let p = std::path::PathBuf::from(dir.trim());
    if !p.is_absolute() {
        return Err(AppError::bad(
            "Pick a full folder path, like D:\\Photos\\Family.",
        ));
    }
    if !p.is_dir() {
        return Err(AppError::bad("That folder doesn't exist or can't be read."));
    }
    let p = std::fs::canonicalize(&p).map(strip_verbatim).unwrap_or(p);
    let libs = app.state.read(library::all).await?;
    if let Some(lib) = libs.iter().find(|l| p.starts_with(&l.path)) {
        if !lib.photos() {
            return Err(AppError::bad(format!(
                "That folder is in \"{}\", a {} library. Pick a photo folder.",
                lib.name,
                if lib.music() { "music" } else { "Files" }
            )));
        }
        if !lib.writable {
            return Err(AppError::bad(format!(
                "That folder is in \"{}\", which is read-only. Make it writable under Libraries, or pick another folder.",
                lib.name
            )));
        }
        let sub = library::rel_of(&lib.path, &p).unwrap_or_default();
        if sub
            .split('/')
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(library::INTERNAL))
        {
            return Err(AppError::bad("That folder is CloudForm's own."));
        }
        let t = if sub.is_empty() {
            template
        } else {
            format!("{sub}/{template}")
        };
        return Ok((lib.clone(), t));
    }
    let nl = NewLibrary {
        name: String::new(),
        path: p.display().to_string(),
        writable: true,
        music: false,
        files: false,
    };
    let path = validate_new_library(app, &nl).await?;
    Ok((insert_library(app, &nl, path).await?, template))
}

/// `UserPatch::backup_dir` / `NewUser::backup_dir`: None leaves it, `""` is the server's default.
async fn resolve_backup_dir(
    app: &Arc<App>,
    dir: Option<&str>,
) -> ApiResult<Option<Option<(Library, String)>>> {
    Ok(match dir {
        None => None,
        Some(d) if d.trim().is_empty() => Some(None),
        Some(d) => Some(Some(backup_dest_for(app, d).await?)),
    })
}

/// A phone may back up only into a library in no group, or one in a group its account is in
/// (`user_id` 0: a new account, in no group yet).
async fn check_dest(app: &Arc<App>, user_id: i64, lib: &Library) -> ApiResult<()> {
    let id = lib.id;
    if app
        .state
        .read(move |c| crate::groups::may_back_up_into(c, user_id, id))
        .await?
    {
        return Ok(());
    }
    Err(AppError::bad(format!(
        "\"{}\" belongs to a group this account isn't in. Add them to that group in Settings → Groups, or pick another folder.",
        lib.name
    )))
}

/// Points an account, and every phone it has paired, at `dest` (None: its group's folder or the
/// server's default), and lets it see that library.
async fn apply_backup_dest(
    app: &Arc<App>,
    caller: &Caller,
    user_id: i64,
    dest: Option<(Library, String)>,
) -> ApiResult<()> {
    let s = app.settings();
    if let Some((l, _)) = &dest {
        check_dest(app, user_id, l).await?;
    }
    let (lib_id, template) = (
        dest.as_ref().map(|d| d.0.id),
        dest.as_ref().map(|d| d.1.clone()),
    );
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "UPDATE users SET backup_library_id = ?2, backup_template = ?3 WHERE id = ?1",
                params![user_id, lib_id, template],
            )?;
            if let Some(l) = lib_id {
                tx.execute(
                    "INSERT OR IGNORE INTO library_grants(user_id, library_id) VALUES (?1, ?2)",
                    params![user_id, l],
                )?;
            }
            crate::groups::repoint_devices(&tx, &[user_id], &s)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "user_backup_folder",
        format!(
            "user {user_id}: {}",
            dest.map(|(l, t)| dest_folder(&l.path, &t).display().to_string())
                .unwrap_or_else(|| "default".into())
        ),
    )
    .await;
    Ok(())
}

async fn users(State(app): S, Admin(_c): Admin) -> ApiResult<Json<Vec<AdminUser>>> {
    Ok(Json(
        app.state
            .read(|c| {
                let ids: Vec<i64> = c
                    .prepare("SELECT id FROM users ORDER BY id")?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let mut out = vec![];
                for id in ids {
                    if let Some(u) = auth::load_user(c, id)? {
                        out.push(admin_user(c, &u)?);
                    }
                }
                Ok(out)
            })
            .await?,
    ))
}

async fn add_user(
    State(app): S,
    Admin(caller): Admin,
    Json(n): Json<NewUser>,
) -> ApiResult<Json<AdminUser>> {
    let username = validate_username(&n.username)?;
    check_new_password(&n.password)?;
    let h = hash_password(&n.password)?;
    let display = if n.display_name.trim().is_empty() {
        username.clone()
    } else {
        n.display_name.trim().to_string()
    };
    let u2 = username.clone();
    if app
        .state
        .read(move |c| auth::load_user_by_name(c, &u2))
        .await?
        .is_some()
    {
        return Err(AppError::conflict("That username is taken."));
    }
    let dest = resolve_backup_dir(&app, n.backup_dir.as_deref()).await?;
    if let Some(Some((l, _))) = &dest {
        check_dest(&app, 0, l).await?;
    }
    let uname = username.clone();
    let mut au = app
        .state
        .write(move |c| {
            if auth::load_user_by_name(c, &uname)?.is_some() {
                return Err(AppError::conflict("That username is taken.").into());
            }
            c.execute(
                "INSERT INTO users(username, display_name, password_hash, is_admin, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![uname, display, h, n.is_admin, now_ms()],
            )?;
            let id = c.last_insert_rowid();
            for l in &n.library_ids {
                c.execute("INSERT OR IGNORE INTO library_grants(user_id, library_id) VALUES (?1, ?2)", params![id, l])?;
            }
            let u = auth::load_user(c, id)?.ok_or_else(|| anyhow::anyhow!("user"))?;
            admin_user(c, &u)
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "user_added",
        username,
    )
    .await;
    if let Some(Some(d)) = dest {
        let id = au.user.id;
        apply_backup_dest(&app, &caller, id, Some(d)).await?;
        au = reload_admin_user(&app, id).await?;
    }
    Ok(Json(au))
}

async fn reload_admin_user(app: &Arc<App>, id: i64) -> ApiResult<AdminUser> {
    Ok(app
        .state
        .read(move |c| {
            let u = auth::load_user(c, id)?.ok_or_else(|| AppError::not_found("No such user."))?;
            admin_user(c, &u)
        })
        .await?)
}

async fn patch_user(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
    Json(p): Json<UserPatch>,
) -> ApiResult<Json<AdminUser>> {
    if id == caller.user.id && (p.is_admin == Some(false) || p.disabled == Some(true)) {
        return Err(AppError::bad(
            "You can't remove your own admin rights or disable yourself.",
        ));
    }
    let hash = match &p.password {
        Some(pw) => {
            check_new_password(pw)?;
            Some(hash_password(pw)?)
        }
        None => None,
    };
    let dest = resolve_backup_dir(&app, p.backup_dir.as_deref()).await?;
    let mut au = app
        .state
        .write(move |c| {
            let tx = c.transaction()?;
            if let Some(d) = p.display_name.filter(|d| !d.trim().is_empty()) {
                tx.execute(
                    "UPDATE users SET display_name = ?2 WHERE id = ?1",
                    params![id, d.trim()],
                )?;
            }
            if let Some(h) = hash {
                tx.execute(
                    "UPDATE users SET password_hash = ?2 WHERE id = ?1",
                    params![id, h],
                )?;
                tx.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
            }
            if let Some(a) = p.is_admin {
                tx.execute(
                    "UPDATE users SET is_admin = ?2 WHERE id = ?1",
                    params![id, a],
                )?;
            }
            if let Some(d) = p.disabled {
                tx.execute(
                    "UPDATE users SET disabled = ?2 WHERE id = ?1",
                    params![id, d],
                )?;
                if d {
                    tx.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
                }
            }
            if let Some(on) = p.share_albums {
                tx.execute(
                    "UPDATE users SET share_albums = ?2 WHERE id = ?1",
                    params![id, on],
                )?;
            }
            if let Some(on) = p.share_albums_edit {
                tx.execute(
                    "UPDATE users SET share_albums_edit = ?2 WHERE id = ?1",
                    params![id, on],
                )?;
            }
            if let Some(on) = p.can_edit_photos {
                tx.execute(
                    "UPDATE users SET can_edit_photos = ?2 WHERE id = ?1",
                    params![id, on],
                )?;
            }
            if let Some(libs) = p.library_ids {
                // Music grants are kept: they're set under Settings → Music sync.
                tx.execute(
                    "DELETE FROM library_grants WHERE user_id = ?1
                       AND library_id NOT IN (SELECT id FROM libraries WHERE kind = 'music')",
                    [id],
                )?;
                for l in libs {
                    tx.execute(
                        "INSERT OR IGNORE INTO library_grants(user_id, library_id) VALUES (?1, ?2)",
                        params![id, l],
                    )?;
                }
            }
            if p.reset_mfa {
                tx.execute(
                    "UPDATE users SET totp_enabled = 0, totp_secret = NULL WHERE id = ?1",
                    [id],
                )?;
                tx.execute("DELETE FROM passkeys WHERE user_id = ?1", [id])?;
                tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [id])?;
            }
            tx.commit()?;
            let u = auth::load_user(c, id)?.ok_or_else(|| AppError::not_found("No such user."))?;
            admin_user(c, &u)
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "user_changed",
        au.user.username.clone(),
    )
    .await;
    if let Some(d) = dest {
        apply_backup_dest(&app, &caller, id, d).await?;
        au = reload_admin_user(&app, id).await?;
    }
    Ok(Json(au))
}

async fn delete_user(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    if id == caller.user.id {
        return Err(AppError::bad("You can't delete your own account."));
    }
    app.state
        .write(move |c| {
            c.execute(
                "UPDATE devices SET revoked_at = ?2 WHERE user_id = ?1 AND revoked_at IS NULL",
                params![id, now_ms()],
            )?;
            c.execute("DELETE FROM users WHERE id = ?1", [id])?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "user_removed",
        id.to_string(),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_settings(State(app): S, Admin(_c): Admin) -> Json<Settings> {
    Json(app.settings())
}

async fn put_settings(
    State(app): S,
    Admin(caller): Admin,
    Json(s): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    let t = &s.thumbs;
    if !(160..=720).contains(&t.grid_px) {
        return Err(AppError::bad(
            "Grid thumbnail size must be between 160 and 720 px.",
        ));
    }
    if !(1..=100).contains(&t.quality) {
        return Err(AppError::bad("Quality must be between 1 and 100."));
    }
    if s.updates.quiet_hour > 23 || s.snapshots.hour > 23 || s.rescan_hour > 23 {
        return Err(AppError::bad("Hours go from 0 to 23."));
    }
    if let Some(id) = s.backup.default_library_id {
        let lib = app.state.read(move |c| library::load(c, id)).await?;
        if !lib.is_some_and(|l| l.photos() && l.writable) {
            return Err(AppError::bad("Backups need a writable photo library."));
        }
    }
    if s.trash_retention_days == 0 {
        // 0 would empty the whole Trash at the next nightly cleanup.
        return Err(AppError::bad("Keep deleted files for at least 1 day."));
    }
    for n in s.home_networks.iter().chain(s.trusted_proxies.iter()) {
        if n.parse::<ipnet::IpNet>().is_err() && n.parse::<std::net::IpAddr>().is_err() {
            return Err(AppError::bad(format!(
                "\"{n}\" isn't an IP address or range like 192.168.1.0/24."
            )));
        }
    }
    if let Some(u) = &s.public_url
        && !u.trim().is_empty()
        && url::Url::parse(u.trim())
            .map(|x| !matches!(x.scheme(), "http" | "https"))
            .unwrap_or(true)
    {
        return Err(AppError::bad(
            "The public address must look like https://photos.example.com",
        ));
    }
    if s.server_name.trim().is_empty() {
        return Err(AppError::bad("Give the server a name."));
    }
    if s.https.provider == HttpsProvider::Cloudform {
        if !crate::tls::valid_domain(&s.https.domain) {
            return Err(AppError::bad(
                "For CloudForm to get a certificate, enter a host name like photos.example.com.",
            ));
        }
        if s.https.port == 0 || s.https.port == app.listen.port() {
            return Err(AppError::bad(
                "Pick an HTTPS port other than the one CloudForm already uses.",
            ));
        }
    }
    if let Some(dir) = s
        .thumbs
        .cache_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        && app.settings().thumbs.cache_dir.as_deref().map(str::trim) != Some(dir)
    {
        let p = std::path::PathBuf::from(dir);
        if !p.is_absolute() {
            return Err(AppError::bad(
                "Give the cache folder as a full path, like D:\\CloudformCache.",
            ));
        }
        let probe = p.join(".cloudform-write-test");
        let ok = std::fs::create_dir_all(&p).is_ok()
            && std::fs::write(&probe, b"ok").is_ok()
            && std::fs::remove_file(&probe).is_ok();
        if !ok {
            return Err(AppError::bad(grant_fix(&p, true)));
        }
        let libs = app.state.read(library::all).await?;
        if let Some(l) = crate::fsutil::overlapping(&libs, &p) {
            return Err(AppError::bad(format!(
                "The cache can't be in the library \"{}\" or hold it: everyone who sees that library could download its pictures. Pick a folder outside your libraries.",
                l.name
            )));
        }
    }
    // The nightly snapshots are copies of the state database (account secrets, link addresses):
    // never where Files would let a family member download them.
    if let Some(dir) = s
        .snapshots
        .dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        && app.settings().snapshots.dir.as_deref().map(str::trim) != Some(dir)
    {
        let p = std::path::PathBuf::from(dir);
        if !p.is_absolute() {
            return Err(AppError::bad(
                "Give the snapshot folder as a full path, like E:\\Backups\\Cloudform.",
            ));
        }
        let _ = std::fs::create_dir_all(&p);
        let libs = app.state.read(library::all).await?;
        if let Some(l) = crate::fsutil::overlapping(&libs, &p) {
            return Err(AppError::bad(format!(
                "Snapshots can't go in the library \"{}\" or hold it: they're copies of CloudForm's accounts and link addresses, and everyone who sees that library could download them. Pick a folder outside your libraries that your own backups cover.",
                l.name
            )));
        }
    }
    let old = app.settings();
    let thumbs_changed = old.thumbs.grid_px != s.thumbs.grid_px
        || old.thumbs.format != s.thumbs.format
        || old.thumbs.quality != s.thumbs.quality;
    app.save_settings(s.clone()).await?;
    if thumbs_changed {
        scanner::bump_thumb_gen(&app).await?;
    }
    if old.music_sync != s.music_sync {
        crate::music::switched(&app, s.music_sync);
    }
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "settings_changed",
        "",
    )
    .await;
    Ok(Json(s))
}

/// Restarts the server under the supervisor (for settings that apply on restart).
async fn restart(State(app): S, Admin(c): Admin) -> ApiResult<StatusCode> {
    if !app.supervised {
        return Err(AppError::conflict(
            "CloudForm isn't running as the service, so it can't restart itself. Stop it and start it again.",
        ));
    }
    app.audit(Some(c.user.id), c.client.ip, "restart", "").await;
    app.request_exit(crate::app::EXIT_RESTART);
    Ok(StatusCode::ACCEPTED)
}

async fn health_report(State(app): S, Admin(_c): Admin) -> ApiResult<Json<HealthReport>> {
    Ok(Json(health::report(&app).await?))
}

async fn self_check(State(app): S, Admin(_c): Admin) -> ApiResult<Json<SelfCheckResult>> {
    Ok(Json(crate::ingest::self_check(&app).await?))
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<u32>,
}

async fn audit(
    State(app): S,
    Admin(_c): Admin,
    Query(q): Query<Limit>,
) -> ApiResult<Json<Vec<AuditEntry>>> {
    let limit = q.limit.unwrap_or(200).min(2000);
    Ok(Json(
        app.state
            .read(move |c| {
                let mut st = c.prepare(
                    "SELECT a.id, a.at, u.username, a.ip, a.action, a.detail FROM audit a LEFT JOIN users u ON u.id = a.user_id
                     ORDER BY a.id DESC LIMIT ?1",
                )?;
                let rows = st.query_map([limit], |r| {
                    Ok(AuditEntry { id: r.get(0)?, at: r.get(1)?, user: r.get(2)?, ip: r.get(3)?, action: r.get(4)?, detail: r.get(5)? })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?,
    ))
}

// ---------------------------------------------------------------------------
// Devices and pairing
// ---------------------------------------------------------------------------

fn pair_code_text() -> String {
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    let s: String = (0..8)
        .map(|_| A[rand::Rng::gen_range(&mut rng, 0..A.len())] as char)
        .collect();
    format!("{}-{}", &s[..4], &s[4..])
}

#[derive(Deserialize)]
struct PairCodeQ {
    /// `trueform`: a code for TrueForm's music sync; otherwise CloudForm's app.
    #[serde(default)]
    app: Option<String>,
}

/// Where TrueForm's app comes from (CloudForm carries only its own).
const TRUEFORM_APP_URL: &str = "https://github.com/rockenrooster/trueform/releases/latest";

async fn pair_code(
    State(app): S,
    Web(caller): Web,
    Query(q): Query<PairCodeQ>,
    headers: HeaderMap,
) -> ApiResult<Json<PairCode>> {
    let trueform = q.app.as_deref() == Some("trueform");
    if trueform && !app.settings().music_sync {
        return Err(AppError::bad(
            "Turn on Music sync first (Settings → Music sync).",
        ));
    }
    let server_url = net::link_base_url(&app, &headers, &caller.client);
    Ok(Json(
        new_pair_code(&app, caller.user.id, trueform, server_url).await?,
    ))
}

/// An admin's code for another account's phone, say right after adding the account: the phone
/// pairs as that account, as if they had made the code themselves.
async fn pair_code_for(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> ApiResult<Json<PairCode>> {
    let user = app
        .state
        .read(move |c| auth::load_user(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("There's no such account."))?;
    if user.disabled {
        return Err(AppError::conflict(
            "This account is disabled. Turn it back on first.",
        ));
    }
    let server_url = net::link_base_url(&app, &headers, &caller.client);
    let code = new_pair_code(&app, id, false, server_url).await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "pair_code_made",
        format!("for {}", user.username),
    )
    .await;
    Ok(Json(code))
}

/// A one-time code (5 minutes) that pairs a phone as `user_id`, with its links and QR code.
async fn new_pair_code(
    app: &App,
    user_id: i64,
    trueform: bool,
    server_url: String,
) -> ApiResult<PairCode> {
    let code = pair_code_text();
    let expires_at = now_ms() + 5 * 60_000;
    let h = hash_token(&code.replace('-', ""));
    let kind = if trueform { "trueform" } else { "cloudform" };
    app.state
        .write(move |c| {
            c.execute("DELETE FROM pairing_codes WHERE expires_at < ?1", [now_ms()])?;
            c.execute(
                "INSERT INTO pairing_codes(code_hash, user_id, created_at, expires_at, app) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![h, user_id, now_ms(), expires_at, kind],
            )?;
            Ok(())
        })
        .await?;
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    let pair_url = format!(
        "{kind}://pair?server={}&code={}",
        enc(&server_url),
        enc(&code)
    );
    // CloudForm's QR code holds the page link: a phone's own camera app opens web links (not
    // cloudform:// ones), the page hands the code to the app, and the shorter text makes a QR
    // code with bigger squares. TrueForm reads only its own app link.
    let web_url = if trueform {
        String::new()
    } else {
        format!("{server_url}/pair/{code}")
    };
    Ok(PairCode {
        qr_svg: mfa::qr_svg(if trueform { &pair_url } else { &web_url }),
        app_url: if trueform {
            TRUEFORM_APP_URL.into()
        } else {
            format!("{server_url}/app")
        },
        code,
        expires_at,
        pair_url,
        web_url,
        server_url,
    })
}

#[derive(Deserialize)]
struct PairPageQ {
    /// Set by the page's own "Open CloudForm" link when the app isn't installed (Chrome's fallback).
    #[serde(default)]
    missing: Option<String>,
}

/// What a pairing link opens on the phone: a button that hands the code to the app, and the app's
/// download for a phone without it. The code isn't checked or used up here; the app does that.
async fn pair_page(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Path(code): Path<String>,
    Query(q): Query<PairPageQ>,
    headers: HeaderMap,
) -> Response {
    let code: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(16)
        .collect::<String>()
        .to_ascii_uppercase();
    let server_url = net::base_url(&app, &headers, &client);
    let rel = crate::updates::app_release(&app).map(|(_, r)| r);
    let android = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ua| ua.contains("Android"));
    let mut r = Html(crate::templates::pair_page(&crate::templates::PairPage {
        server: &app.settings().server_name,
        server_url: &server_url,
        code: &code,
        rel: rel.as_ref(),
        missing: q.missing.is_some(),
        android,
    }))
    .into_response();
    let h = r.headers_mut();
    // The code is in the address: no caches, no referrer, no search engines.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    r
}

async fn create_device(
    app: &Arc<App>,
    user_id: i64,
    d: DeviceHello,
    ip: std::net::IpAddr,
    kind: String,
) -> ApiResult<PairResponse> {
    let token = random_token(32);
    let th = hash_token(&token);
    let s = app.settings();
    // The account's own backup folder, else its group's, else the server's default. TrueForm
    // phones only sync music: they never back up.
    let (lib, template) = if kind == "trueform" {
        (None, String::new())
    } else {
        app.state
            .read(move |c| crate::groups::backup_dest(c, user_id, &s))
            .await?
    };
    let name: String = if d.name.trim().is_empty() {
        "Phone".into()
    } else {
        d.name.trim().chars().take(60).collect()
    };
    let (n2, platform) = (
        name.clone(),
        d.platform.chars().take(20).collect::<String>(),
    );
    let (device_id, user) = app
        .state
        .write(move |c| {
            c.execute(
                "INSERT INTO devices(user_id, name, platform, token_hash, app_version, app_version_code, dest_library_id, dest_template, created_at, last_seen_at, app)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
                params![user_id, n2, platform, th, d.app_version, d.app_version_code, lib, template, now_ms(), kind],
            )?;
            let id = c.last_insert_rowid();
            let u = auth::load_user(c, user_id)?.ok_or_else(|| anyhow::anyhow!("user"))?;
            Ok((id, auth::user_info(c, &u)?))
        })
        .await?;
    app.audit(Some(user_id), ip, "device_paired", name).await;
    Ok(PairResponse {
        device_id,
        token,
        server_id: app.server_id.clone(),
        server_name: app.settings().server_name,
        user,
        alt_urls: net::alt_urls(app),
    })
}

async fn pair(
    State(app): S,
    ClientInfo(client): ClientInfo,
    Json(req): Json<PairRequest>,
) -> ApiResult<Json<PairResponse>> {
    auth::https_or_home(&client)?;
    let key = format!("pair:{}", client.ip);
    app.limiter.begin(&[&key])?;
    let normalized: String = req
        .code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let h = hash_token(&normalized);
    let found = app
        .state
        .write(move |c| {
            let row: Option<(i64, i64, Option<i64>, String)> = c
                .query_row(
                    "SELECT user_id, expires_at, used_at, app FROM pairing_codes WHERE code_hash = ?1",
                    [&h],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            match row {
                Some((uid, exp, None, kind)) if exp > now_ms() => {
                    c.execute(
                        "UPDATE pairing_codes SET used_at = ?2 WHERE code_hash = ?1",
                        params![h, now_ms()],
                    )?;
                    Ok(Some((uid, kind)))
                }
                _ => Ok(None),
            }
        })
        .await
        .inspect_err(|_| app.limiter.undo(&[&key]))?;
    let Some((user_id, kind)) = found else {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::EXPIRED,
            "That pairing code expired or was already used. Make a new one in the web app (Settings → Devices).",
        ));
    };
    app.limiter.ok(&key);
    Ok(Json(
        create_device(&app, user_id, req.device, client.ip, kind).await?,
    ))
}

fn device_info(r: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceInfo> {
    Ok(DeviceInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        platform: r.get(2)?,
        owner: r.get(3)?,
        app_version: r.get(4)?,
        app_version_code: r.get(5)?,
        created_at: r.get(6)?,
        last_seen_at: r.get(7)?,
        last_backup_at: r.get(8)?,
        backed_up_count: r.get::<_, i64>(9)? as u64,
        revoked: r.get::<_, Option<i64>>(10)?.is_some(),
        dest_library_id: r.get(11)?,
        dest_template: r.get(12)?,
        app: r.get(13)?,
        owner_id: r.get(14)?,
    })
}

const DEVICE_COLS: &str = "d.id, d.name, d.platform, u.display_name, d.app_version, d.app_version_code, d.created_at, d.last_seen_at,
  d.last_backup_at, (SELECT COUNT(*) FROM ledger l WHERE l.device_id = d.id), d.revoked_at, d.dest_library_id, d.dest_template, d.app, d.user_id";

async fn devices(State(app): S, Web(caller): Web) -> ApiResult<Json<Vec<DeviceInfo>>> {
    let (uid, admin) = (caller.user.id, caller.user.is_admin);
    Ok(Json(
        app.state
            .read(move |c| {
                let mut st = c.prepare(&format!(
                    "SELECT {DEVICE_COLS} FROM devices d JOIN users u ON u.id = d.user_id
                     WHERE (d.user_id = ?1 OR ?2) ORDER BY d.revoked_at IS NOT NULL, d.last_seen_at DESC"
                ))?;
                let rows = st.query_map(params![uid, admin], device_info)?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?,
    ))
}

async fn load_device(app: &Arc<App>, id: i64) -> ApiResult<DeviceInfo> {
    app.state
        .read(move |c| {
            Ok(c.query_row(
                &format!("SELECT {DEVICE_COLS} FROM devices d JOIN users u ON u.id = d.user_id WHERE d.id = ?1"),
                [id],
                device_info,
            )
            .optional()?)
        })
        .await?
        .ok_or_else(|| AppError::not_found("No such device."))
}

async fn patch_device(
    State(app): S,
    Web(caller): Web,
    Path(id): Path<i64>,
    Json(p): Json<DevicePatch>,
) -> ApiResult<Json<DeviceInfo>> {
    let owner = load_device(&app, id).await?.owner_id;
    if owner != caller.user.id && !caller.user.is_admin {
        return Err(AppError::not_found("No such device."));
    }
    if let Some(l) = p.dest_library_id {
        let lib = app
            .state
            .read(move |c| library::load(c, l))
            .await?
            .ok_or_else(|| AppError::bad("No such library."))?;
        if !lib.writable || !lib.photos() {
            return Err(AppError::bad("Backups need a writable photo library."));
        }
        if !caller.user.is_admin && !caller.can_see(l) {
            return Err(AppError::bad("No such library."));
        }
        check_dest(&app, owner, &lib).await?;
    }
    app.state
        .write(move |c| {
            if let Some(n) = p.name.filter(|n| !n.trim().is_empty()) {
                c.execute(
                    "UPDATE devices SET name = ?2 WHERE id = ?1",
                    params![id, n.trim()],
                )?;
            }
            if let Some(l) = p.dest_library_id {
                c.execute(
                    "UPDATE devices SET dest_library_id = ?2 WHERE id = ?1",
                    params![id, l],
                )?;
            }
            if let Some(t) = p.dest_template.filter(|t| !t.trim().is_empty()) {
                c.execute(
                    "UPDATE devices SET dest_template = ?2 WHERE id = ?1",
                    params![id, t.trim()],
                )?;
            }
            Ok(())
        })
        .await?;
    Ok(Json(load_device(&app, id).await?))
}

async fn revoke_device(
    State(app): S,
    Web(caller): Web,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let d = load_device(&app, id).await?;
    if d.owner_id != caller.user.id && !caller.user.is_admin {
        return Err(AppError::not_found("No such device."));
    }
    app.state
        .write(move |c| {
            Ok(c.execute(
                "UPDATE devices SET revoked_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?)
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "device_revoked",
        d.name,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn device_me(
    State(app): S,
    Device(caller): Device,
    headers: HeaderMap,
) -> ApiResult<Json<DeviceStatus>> {
    let id = caller.device_id.unwrap_or_default();
    // The app reports its version on every heartbeat.
    if let (Some(v), Some(code)) = (
        headers
            .get("x-cloudform-app-version")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        headers
            .get("x-cloudform-app-code")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok()),
    ) {
        let known = load_device(&app, id).await?;
        if (known.app_version.as_str(), known.app_version_code) != (v.as_str(), code) {
            app.state
                .write(move |c| {
                    Ok(c.execute(
                        "UPDATE devices SET app_version = ?2, app_version_code = ?3 WHERE id = ?1",
                        params![id, v, code],
                    )?)
                })
                .await?;
        }
    }
    let device = load_device(&app, id).await?;
    let alerts = user_alerts(&app, caller.user.id, caller.user.is_admin).await?;
    let app_update = crate::updates::app_release(&app)
        .map(|(_, r)| r)
        .filter(|r| r.version_code > device.app_version_code);
    let floor = app.settings().backup.free_space_floor_gb;
    // Exactly where the next upload would land, or why it can't.
    let (backup_ready, backup_blocked_reason) = match crate::ingest::device_dest(&app, id).await {
        Ok(d) => match d.library.check_writable(0, floor) {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e.message)),
        },
        Err(e) => (false, Some(e.message)),
    };
    let uid = caller.user.id;
    let (sharing, can_edit_photos) = app
        .state
        .read(move |c| Ok((auth::album_sharing(c, uid)?, crate::edit::can_edit(c, uid)?)))
        .await?;
    Ok(Json(DeviceStatus {
        device,
        server_version: VERSION.into(),
        alerts,
        app_update,
        backup_ready,
        backup_blocked_reason,
        admin: caller.user.is_admin,
        alt_urls: net::alt_urls(&app),
        share_albums: sharing.0,
        share_albums_edit: sharing.1,
        can_edit_photos,
    }))
}

// ---------------------------------------------------------------------------
// App distribution
// ---------------------------------------------------------------------------

async fn app_latest(State(app): S) -> ApiResult<Json<AppRelease>> {
    crate::updates::app_release(&app)
        .map(|(_, r)| Json(r))
        .ok_or_else(|| AppError::not_found("CloudForm doesn't carry the phone app yet."))
}

async fn app_page(State(app): S) -> Html<String> {
    let rel = crate::updates::app_release(&app).map(|(_, r)| r);
    Html(crate::templates::app_page(
        &app.settings().server_name,
        rel.as_ref(),
    ))
}

async fn apk(State(app): S, Path(file): Path<String>, headers: HeaderMap) -> Response {
    let Some((path, rel)) = crate::updates::app_release(&app) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !file.ends_with(".apk") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut r = crate::media::serve_original(
        &path,
        &headers,
        true,
        &format!("cloudform-{}.apk", rel.version_name),
    )
    .await;
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.android.package-archive"),
    );
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, header};
    use axum::routing::get;
    use tower::ServiceExt;

    /// Pages and JSON are gzipped; a file's bytes keep their length and ranges.
    #[tokio::test]
    async fn only_text_is_gzipped_never_a_file() {
        let big = "x".repeat(4096);
        let with = |ct: &'static str, file: bool| {
            let b = big.clone();
            get(move || async move {
                let mut r = axum::response::Response::new(Body::from(b));
                let h = r.headers_mut();
                h.insert(header::CONTENT_TYPE, ct.parse().unwrap());
                h.insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
                if file {
                    h.insert(header::CONTENT_DISPOSITION, "inline".parse().unwrap());
                }
                r
            })
        };
        let app = axum::Router::new()
            .route("/json", with("application/json", false))
            .route("/js", with("text/javascript; charset=utf-8", false))
            .route("/song", with("audio/flac", true))
            .route("/pdf", with("application/pdf", true))
            .route("/txt", with("text/plain; charset=utf-8", true))
            .route("/iso", with("application/x-iso9660-image", false))
            .layer(super::compression());
        for (path, gzipped) in [
            ("/json", true),
            ("/js", true),
            ("/song", false),
            ("/pdf", false),
            ("/txt", false),
            ("/iso", false),
        ] {
            let req = Request::get(path)
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap();
            let r = app.clone().oneshot(req).await.unwrap();
            let h = r.headers();
            assert_eq!(h.contains_key(header::CONTENT_ENCODING), gzipped, "{path}");
            assert_eq!(h.contains_key(header::ACCEPT_RANGES), !gzipped, "{path}");
        }
    }
}
