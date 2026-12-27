//! Passwords, sessions, device tokens, rate limits, and the request extractors that enforce them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use argon2::Argon2;
use argon2::password_hash::{
    PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng,
};
use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use cf_proto::UserInfo;
use rusqlite::{Connection, OptionalExtension, params};

use crate::app::{App, hash_token, random_token};
use crate::db::{id_list, now_ms};
use crate::error::{ApiResult, AppError};
use crate::net;

pub const SESSION_COOKIE: &str = "cf_session";
const SESSION_IDLE_MS: i64 = 30 * 24 * 3600 * 1000;
const TOUCH_EVERY_MS: i64 = 5 * 60 * 1000;

// ---------------------------------------------------------------------------
// Passwords
// ---------------------------------------------------------------------------

pub fn hash_password(pw: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("hash: {e}"))?
        .to_string())
}

pub fn verify_password(hash: &str, pw: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

/// Password checks (Argon2: about 20 MB and some tens of milliseconds each) run off the request
/// threads, two at a time: a flood of sign-ins can only queue behind itself, never stall the server.
static HASHING: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(2));

pub async fn check_password(hash: &str, pw: &str) -> bool {
    let (hash, pw) = (hash.to_string(), pw.to_string());
    let Ok(_turn) = HASHING.acquire().await else {
        return false;
    };
    tokio::task::spawn_blocking(move || verify_password(&hash, &pw))
        .await
        .unwrap_or(false)
}

/// Re-entering the password while signed in (to change it, move the authenticator, see new
/// recovery codes): limited per account like a sign-in, so a borrowed session can't guess it.
pub async fn confirm_password(app: &App, user: &UserRow, pw: &str) -> ApiResult<bool> {
    let key = format!("confirm:{}", user.id);
    app.limiter.begin(&[&key])?;
    let ok = check_password(&user.password_hash, pw).await;
    if ok {
        app.limiter.ok(&key);
    }
    Ok(ok)
}

/// Passwords and codes never cross plain HTTP from outside the home network (only the HTTPS port
/// is meant to face the internet; this holds even if the plain one ends up forwarded too).
pub fn https_or_home(c: &net::Client) -> ApiResult<()> {
    if c.home || c.https {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "From outside your home network, sign in through CloudForm's https:// address.",
        ))
    }
}

/// Rejects passwords too weak to face the internet.
pub fn check_new_password(pw: &str) -> ApiResult<()> {
    if pw.chars().count() < 10 {
        return Err(AppError::bad(
            "Use at least 10 characters for the password.",
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Rate limits: growing delays per key (IP or account)
// ---------------------------------------------------------------------------

/// How long a key goes without a failed try before its count starts over.
const FORGOTTEN_MS: i64 = 3_600_000;

/// One key's failed tries (when each began) and until when it waits.
#[derive(Default)]
struct Tries {
    failed: Vec<i64>,
    until: i64,
}

#[derive(Default)]
pub struct Limiter {
    map: Mutex<HashMap<String, Tries>>,
}

impl Limiter {
    /// A try begins. It counts as failed for each of its keys from now on, and not only once it
    /// turned out wrong: tries sent all at once meet the limit like tries one after the other. While
    /// one of the keys waits it's refused, and counts for none. One that turns out right is taken
    /// back (`undo`, `ok`).
    pub fn begin(&self, keys: &[&str]) -> ApiResult<()> {
        let now = now_ms();
        let mut m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        for k in keys {
            if let Some(until) = m.get(*k).map(|t| t.until).filter(|u| *u > now) {
                return Err(AppError::rate_limited(((until - now) / 1000).max(1) as u64));
            }
        }
        let lately = |t: &Tries| t.failed.last().is_some_and(|l| now - l < FORGOTTEN_MS);
        if m.len() > 10_000 {
            m.retain(|_, t| t.until > now || lately(t));
        }
        for k in keys {
            let t = m.entry(k.to_string()).or_default();
            if !lately(t) {
                t.failed.clear();
            }
            t.failed.push(now);
            let n = t.failed.len();
            if n >= 5 {
                let secs = (30u64 << (n - 5).min(5)).min(15 * 60);
                t.until = now + secs as i64 * 1000;
            }
        }
        Ok(())
    }

    /// A try that began turned out right, or nothing came of it: it no longer counts, and a wait it
    /// brought about ends. (None of its keys waited when it began, or it would have been refused.)
    pub fn undo(&self, keys: &[&str]) {
        let mut m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        for k in keys {
            if let Some(t) = m.get_mut(*k) {
                t.failed.pop();
                t.until = 0;
                if t.failed.is_empty() {
                    m.remove(*k);
                }
            }
        }
    }

    /// Forgets a key's failed tries.
    pub fn ok(&self, key: &str) {
        self.map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(key);
    }
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub has_totp: bool,
    pub disabled: bool,
    pub password_hash: String,
}

pub fn load_user(c: &Connection, id: i64) -> Result<Option<UserRow>> {
    Ok(c.prepare_cached(
        "SELECT id, username, display_name, is_admin, totp_enabled, disabled, password_hash FROM users WHERE id = ?1",
    )?
    .query_row([id], row_user)
    .optional()?)
}

pub fn load_user_by_name(c: &Connection, name: &str) -> Result<Option<UserRow>> {
    Ok(c.query_row(
        "SELECT id, username, display_name, is_admin, totp_enabled, disabled, password_hash FROM users WHERE username = ?1",
        [name.trim()],
        row_user,
    )
    .optional()?)
}

fn row_user(r: &rusqlite::Row<'_>) -> rusqlite::Result<UserRow> {
    Ok(UserRow {
        id: r.get(0)?,
        username: r.get(1)?,
        display_name: r.get(2)?,
        is_admin: r.get(3)?,
        has_totp: r.get(4)?,
        disabled: r.get(5)?,
        password_hash: r.get(6)?,
    })
}

/// Whether an account shares its albums with everyone who sees photos in them, and whether those
/// people may change them too.
pub fn album_sharing(c: &Connection, user_id: i64) -> Result<(bool, bool)> {
    Ok(c.query_row(
        "SELECT share_albums, share_albums_edit FROM users WHERE id = ?1",
        [user_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

pub fn user_info(c: &Connection, u: &UserRow) -> Result<UserInfo> {
    let passkeys: i64 = c.query_row(
        "SELECT COUNT(*) FROM passkeys WHERE user_id = ?1",
        [u.id],
        |r| r.get(0),
    )?;
    let codes: i64 = c.query_row(
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
        [u.id],
        |r| r.get(0),
    )?;
    let sharing = album_sharing(c, u.id)?;
    let can_edit_photos: bool = c.query_row(
        "SELECT can_edit_photos FROM users WHERE id = ?1",
        [u.id],
        |r| r.get(0),
    )?;
    Ok(UserInfo {
        id: u.id,
        username: u.username.clone(),
        display_name: u.display_name.clone(),
        is_admin: u.is_admin,
        has_totp: u.has_totp,
        passkeys: passkeys as u32,
        recovery_codes_left: codes as u32,
        share_albums: sharing.0,
        share_albums_edit: sharing.1,
        can_edit_photos,
    })
}

/// Library ids the user may see: admins see all, family members see their grants.
/// The libraries an account sees. One in a group: only that group's members, admins included. One
/// in no group: admins, and the accounts it's ticked for.
pub fn granted_libraries(c: &Connection, u: &UserRow) -> Result<Vec<i64>> {
    let mut st = c.prepare_cached(
        "SELECT l.id FROM libraries l WHERE CASE
           WHEN EXISTS (SELECT 1 FROM group_libraries g WHERE g.library_id = l.id) THEN EXISTS (
             SELECT 1 FROM group_libraries g JOIN group_members m ON m.group_id = g.group_id
              WHERE g.library_id = l.id AND m.user_id = ?1)
           ELSE ?2 OR EXISTS (SELECT 1 FROM library_grants lg WHERE lg.library_id = l.id AND lg.user_id = ?1)
         END ORDER BY l.id",
    )?;
    let rows = st.query_map(params![u.id, u.is_admin], |r| r.get(0))?;
    Ok(rows.collect::<Result<Vec<i64>, _>>()?)
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

/// Creates a session and returns the cookie value. Raises a "new sign-in" alert for unfamiliar browsers.
pub async fn create_session(
    app: &Arc<App>,
    user_id: i64,
    ip: std::net::IpAddr,
    ua: &str,
) -> Result<String> {
    let token = random_token(32);
    let id = hash_token(&token);
    let ua = ua.chars().take(300).collect::<String>();
    let (ua2, ipstr) = (ua.clone(), ip.to_string());
    let familiar = app
        .state
        .write(move |c| {
            let seen: i64 = c.query_row(
                "SELECT COUNT(*) FROM sessions WHERE user_id = ?1 AND user_agent = ?2",
                params![user_id, ua2],
                |r| r.get(0),
            )?;
            let any: i64 = c.query_row("SELECT COUNT(*) FROM audit WHERE user_id = ?1 AND action = 'login'", [user_id], |r| r.get(0))?;
            let name: String = c.query_row("SELECT username FROM users WHERE id = ?1", [user_id], |r| r.get(0))?;
            let now = now_ms();
            c.execute(
                "INSERT INTO sessions(id, user_id, created_at, last_seen_at, ip, user_agent) VALUES (?1, ?2, ?3, ?3, ?4, ?5)",
                params![id, user_id, now, ipstr, ua2],
            )?;
            Ok((seen > 0 || any == 0, name))
        })
        .await?;
    let (familiar, name) = familiar;
    if !familiar {
        let browser = short_agent(&ua);
        app.raise_alert(
            &format!("login:{}", random_token(6)),
            Some(user_id),
            cf_proto::Level::Warn,
            "New sign-in",
            &format!("Someone signed in as {name} from {browser} at {ip}. If that wasn't you, change your password and sign out other sessions (Settings → Account)."),
        )
        .await;
    }
    app.audit(Some(user_id), ip, "login", short_agent(&ua))
        .await;
    Ok(token)
}

fn short_agent(ua: &str) -> String {
    let b = ["Edg/", "Firefox/", "Chrome/", "Safari/"]
        .iter()
        .find(|b| ua.contains(**b))
        .map(|b| b.trim_end_matches('/'));
    let os = ["Windows", "Android", "iPhone", "Mac OS", "Linux"]
        .iter()
        .find(|o| ua.contains(**o));
    match (b, os) {
        (Some(b), Some(o)) => format!("{b} on {o}"),
        (Some(b), None) => b.to_string(),
        _ => "a new browser".into(),
    }
}

pub fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        SESSION_IDLE_MS / 1000,
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_session_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

pub fn cookie<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| {
            v.split(';').find_map(|kv| {
                let (k, val) = kv.trim().split_once('=')?;
                (k == name).then_some(val)
            })
        })
}

// ---------------------------------------------------------------------------
// Extractors
// ---------------------------------------------------------------------------

/// Any signed-in caller: a browser session or a device token.
#[derive(Debug, Clone)]
pub struct Caller {
    pub user: UserRow,
    pub device_id: Option<i64>,
    pub session_id: Option<String>,
    pub client: net::Client,
    pub libs: Vec<i64>,
    /// A TrueForm phone: music sync only (see [`TRUEFORM_PATHS`]).
    pub trueform: bool,
}

/// All a TrueForm phone may call: music sync, its heartbeat, and the Trash (to undo its deletes).
const TRUEFORM_PATHS: &[&str] = &["/music/", "/device/me", "/trash"];

impl Caller {
    pub fn is_device(&self) -> bool {
        self.device_id.is_some()
    }
    pub fn lib_sql(&self) -> String {
        id_list(&self.libs)
    }
    pub fn can_see(&self, library_id: i64) -> bool {
        self.libs.contains(&library_id)
    }
    pub fn check_lib(&self, library_id: i64) -> ApiResult<()> {
        if self.can_see(library_id) {
            Ok(())
        } else {
            Err(AppError::not_found("That folder doesn't exist."))
        }
    }
}

impl FromRequestParts<Arc<App>> for Caller {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        let client = net::client(app, parts);
        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|t| hash_token(t.trim()));
        if let Some(th) = bearer {
            // Looked up on a read connection: a screenful of thumbnails during a backup doesn't
            // queue behind the backup's writes. The writer only for "last seen", now and then.
            let found = app
                .state
                .read(move |c| {
                    let row: Option<(i64, i64, Option<i64>, String)> = c
                        .prepare_cached(
                            "SELECT d.id, d.user_id, d.last_seen_at, d.app FROM devices d JOIN users u ON u.id = d.user_id
                             WHERE d.token_hash = ?1 AND d.revoked_at IS NULL AND u.disabled = 0",
                        )?
                        .query_row([&th], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                        .optional()?;
                    let Some((device_id, user_id, seen, app)) = row else { return Ok(None) };
                    let user = load_user(c, user_id)?.ok_or_else(|| anyhow::anyhow!("user vanished"))?;
                    let libs = granted_libraries(c, &user)?;
                    Ok(Some((device_id, user, libs, app == "trueform", seen)))
                })
                .await?;
            let Some((device_id, user, libs, trueform, seen)) = found else {
                return Err(AppError::unauthorized());
            };
            let now = now_ms();
            if seen.map(|s| now - s > TOUCH_EVERY_MS).unwrap_or(true) {
                app.state
                    .write(move |c| {
                        c.execute(
                            "UPDATE devices SET last_seen_at = ?2 WHERE id = ?1",
                            params![device_id, now],
                        )?;
                        Ok(())
                    })
                    .await?;
            }
            if trueform {
                let path = parts.uri.path();
                let path = path.strip_prefix("/api/v1").unwrap_or(path);
                if !TRUEFORM_PATHS.iter().any(|p| path.starts_with(p)) {
                    return Err(AppError::forbidden(
                        "TrueForm can only sync music with CloudForm.",
                    ));
                }
            }
            if let Some(t) = raw_bearer(parts) {
                crate::private::touch(
                    app,
                    user.id,
                    crate::private::Cred::Device {
                        id: device_id,
                        token: &t,
                    },
                )
                .await;
            }
            return Ok(Caller {
                user,
                device_id: Some(device_id),
                session_id: None,
                client,
                libs,
                trueform,
            });
        }
        let Some(tok) = cookie(parts, SESSION_COOKIE) else {
            if let Some(key) = cast_key(parts) {
                return cast_caller(app, client, key).await;
            }
            return Err(AppError::unauthorized());
        };
        let sid = hash_token(tok);
        let sid2 = sid.clone();
        // Read first, like a device token; the writer only to end an idle session or to note
        // "last seen" now and then.
        let found = app
            .state
            .read(move |c| {
                let row: Option<(i64, i64)> = c
                    .prepare_cached("SELECT user_id, last_seen_at FROM sessions WHERE id = ?1")?
                    .query_row([&sid2], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                let Some((user_id, seen)) = row else {
                    return Ok(None);
                };
                let Some(user) = load_user(c, user_id)? else {
                    return Ok(None);
                };
                let libs = granted_libraries(c, &user)?;
                Ok(Some((user, libs, seen)))
            })
            .await?;
        let Some((user, libs, seen)) = found else {
            return Err(AppError::unauthorized());
        };
        let now = now_ms();
        if now - seen > SESSION_IDLE_MS {
            let sid3 = sid.clone();
            app.state
                .write(move |c| {
                    Ok(c.execute("DELETE FROM sessions WHERE id = ?1", [&sid3])
                        .map(|_| ())?)
                })
                .await?;
            return Err(AppError::unauthorized());
        }
        if user.disabled {
            return Err(AppError::unauthorized());
        }
        if now - seen > TOUCH_EVERY_MS {
            let sid3 = sid.clone();
            app.state
                .write(move |c| {
                    c.execute(
                        "UPDATE sessions SET last_seen_at = ?2 WHERE id = ?1",
                        params![sid3, now],
                    )?;
                    Ok(())
                })
                .await?;
        }
        if !user.has_totp
            && !ALLOWED_BEFORE_TOTP
                .iter()
                .any(|p| parts.uri.path().ends_with(p))
        {
            return Err(AppError::new(
                StatusCode::FORBIDDEN,
                cf_proto::codes::MFA_SETUP_REQUIRED,
                "Set up two-step sign-in with an authenticator app first.",
            ));
        }
        crate::private::touch(
            app,
            user.id,
            crate::private::Cred::Session {
                id: &sid,
                token: tok,
            },
        )
        .await;
        Ok(Caller {
            user,
            device_id: None,
            session_id: Some(sid),
            client,
            libs,
            trueform: false,
        })
    }
}

/// A TV's request with a cast key (`?cast=`, see cast.rs): only reading photo, video and file
/// bytes. Anything else with a key is a request without credentials.
fn cast_key(parts: &Parts) -> Option<&str> {
    if !matches!(parts.method, Method::GET | Method::HEAD) {
        return None;
    }
    let path = parts.uri.path();
    let path = path.strip_prefix("/api/v1").unwrap_or(path);
    let media = path
        .strip_prefix("/media/")
        .and_then(|r| r.split_once('/'))
        .is_some_and(|(uid, what)| {
            !uid.is_empty() && matches!(what, "thumb" | "preview" | "original")
        });
    if !(media || path == "/files/download" || path == "/files/thumb") {
        return None;
    }
    parts
        .uri
        .query()?
        .split('&')
        .find_map(|kv| kv.strip_prefix("cast="))
        .filter(|k| !k.is_empty())
}

/// The phone that asked for the key, as its caller: what its account sees, nothing more.
async fn cast_caller(app: &Arc<App>, client: net::Client, key: &str) -> Result<Caller, AppError> {
    let (h, now) = (hash_token(key), now_ms());
    let found = app
        .state
        .read(move |c| {
            let row: Option<(i64, i64)> = c
                .query_row(
                    "SELECT d.id, d.user_id FROM cast_keys k JOIN devices d ON d.id = k.device_id JOIN users u ON u.id = d.user_id
                     WHERE k.key_hash = ?1 AND k.expires_at > ?2 AND d.revoked_at IS NULL AND u.disabled = 0",
                    params![h, now],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((device_id, user_id)) = row else { return Ok(None) };
            let Some(user) = load_user(c, user_id)? else { return Ok(None) };
            let libs = granted_libraries(c, &user)?;
            Ok(Some((device_id, user, libs)))
        })
        .await?;
    let Some((device_id, user, libs)) = found else {
        return Err(AppError::unauthorized());
    };
    Ok(Caller {
        user,
        device_id: Some(device_id),
        session_id: None,
        client,
        libs,
        trueform: false,
    })
}

fn raw_bearer(parts: &Parts) -> Option<String> {
    parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string())
}

/// What a browser session may do before its account has an authenticator app: set one up.
const ALLOWED_BEFORE_TOTP: &[&str] = &[
    "/me",
    "/account/totp/begin",
    "/account/totp/confirm",
    "/auth/logout",
];

/// Browser session only (account settings, files view, admin).
pub struct Web(pub Caller);

impl FromRequestParts<Arc<App>> for Web {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        let c = Caller::from_request_parts(parts, app).await?;
        if c.is_device() {
            return Err(AppError::forbidden(
                "Phones can't do that. Use the web app.",
            ));
        }
        Ok(Web(c))
    }
}

/// Device token only (backup ingest, heartbeat).
pub struct Device(pub Caller);

impl FromRequestParts<Arc<App>> for Device {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        let c = Caller::from_request_parts(parts, app).await?;
        if !c.is_device() {
            return Err(AppError::forbidden("Only paired phones can do that."));
        }
        Ok(Device(c))
    }
}

/// Admin, signed in through the web, at home.
pub struct Admin(pub Caller);

impl FromRequestParts<Arc<App>> for Admin {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        let Web(c) = Web::from_request_parts(parts, app).await?;
        if !c.user.is_admin {
            return Err(AppError::forbidden("Only the server owner can do that."));
        }
        if !c.client.home {
            return Err(AppError::home_only());
        }
        Ok(Admin(c))
    }
}

/// Caller's network identity, for public routes.
pub struct ClientInfo(pub net::Client);

impl FromRequestParts<Arc<App>> for ClientInfo {
    type Rejection = AppError;
    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        Ok(ClientInfo(net::client(app, parts)))
    }
}

// ---------------------------------------------------------------------------
// Middleware
// ---------------------------------------------------------------------------

/// Headers for every response: no addresses leak to other sites in `Referer`, and browsers that
/// came over HTTPS stay on HTTPS for this site (HSTS, half a year).
pub async fn security_headers(
    axum::extract::State(app): axum::extract::State<Arc<App>>,
    req: Request,
    next: Next,
) -> Response {
    let (parts, body) = req.into_parts();
    let https = net::client(&app, &parts).https;
    let mut res = next.run(Request::from_parts(parts, body)).await;
    let h = res.headers_mut();
    h.entry(header::REFERRER_POLICY)
        .or_insert(header::HeaderValue::from_static("same-origin"));
    if https {
        h.insert(
            header::STRICT_TRANSPORT_SECURITY,
            header::HeaderValue::from_static("max-age=15552000"),
        );
    }
    res
}

/// CSRF guard: mutating API calls without a bearer token must carry `X-Cloudform: 1`
/// (a header cross-site forms can't add).
/// A request a page in a browser can't forge: it names a device token. Any other Authorization
/// header (say Basic, which a browser can send by itself) still needs the CSRF header.
fn bearer_only(h: &header::HeaderMap) -> bool {
    h.get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("Bearer "))
}

pub async fn csrf(req: Request, next: Next) -> Response {
    let mutating = matches!(
        *req.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    if mutating && req.uri().path().starts_with("/api/") {
        let bearer = bearer_only(req.headers());
        let marked = req
            .headers()
            .get("x-cloudform")
            .map(|v| v == "1")
            .unwrap_or(false);
        if !bearer && !marked {
            return AppError::new(
                StatusCode::FORBIDDEN,
                cf_proto::codes::FORBIDDEN,
                "Missing X-Cloudform header.",
            )
            .into_response();
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bearer_token_skips_the_csrf_header() {
        let with = |v: &str| {
            let mut h = header::HeaderMap::new();
            h.insert(header::AUTHORIZATION, v.parse().unwrap());
            h
        };
        assert!(bearer_only(&with("Bearer abc")));
        assert!(!bearer_only(&with("Basic dXNlcjpwYXNz")));
        assert!(!bearer_only(&with("bearer-ish")));
        assert!(!bearer_only(&header::HeaderMap::new()));
    }

    #[test]
    fn passwords_roundtrip() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(verify_password(&h, "correct horse battery"));
        assert!(!verify_password(&h, "wrong"));
        assert!(!verify_password("garbage", "x"));
    }

    #[test]
    fn limiter_blocks_after_five_failures() {
        let l = Limiter::default();
        for _ in 0..5 {
            assert!(l.begin(&["ip:1"]).is_ok());
        }
        let e = l.begin(&["ip:1"]).unwrap_err();
        assert_eq!(e.code, cf_proto::codes::RATE_LIMITED);
        assert!(e.message.contains("30 seconds") || e.message.contains("29 seconds"));
        assert!(l.begin(&["ip:2"]).is_ok(), "another key has its own count");
        l.ok("ip:1");
        assert!(l.begin(&["ip:1"]).is_ok());
    }

    /// Sixty guesses at the same moment: the same five get through as one after the other.
    #[test]
    fn tries_sent_at_once_meet_the_limit() {
        let l = Limiter::default();
        let go = std::sync::Barrier::new(60);
        let through = std::thread::scope(|s| {
            let try_one = || {
                go.wait();
                l.begin(&["ip", "link"]).is_ok()
            };
            let all: Vec<_> = (0..60).map(|_| s.spawn(try_one)).collect();
            let through = all.into_iter().map(|t| t.join().unwrap());
            through.filter(|ok| *ok).count()
        });
        assert_eq!(through, 5);
    }

    #[test]
    fn a_right_try_is_taken_back() {
        let l = Limiter::default();
        for _ in 0..4 {
            l.begin(&["ip"]).unwrap();
        }
        // The fifth is right. While it's looked at everyone waits; then it's as if it never was.
        for _ in 0..3 {
            l.begin(&["ip", "user"]).unwrap();
            assert!(l.begin(&["ip"]).is_err());
            l.undo(&["ip", "user"]);
        }
        // The next wrong one is the fifth, and has the first wait.
        l.begin(&["ip"]).unwrap();
        assert!(l.begin(&["ip"]).unwrap_err().message.contains("seconds"));
        // Refused for one key, it counts for none of them.
        for _ in 0..9 {
            assert!(l.begin(&["user", "ip"]).is_err());
        }
        for _ in 0..5 {
            l.begin(&["user"]).unwrap();
        }
        assert!(l.begin(&["user"]).is_err());
    }

    /// Later failures wait longer, up to a quarter of an hour, and an hour without any starts over.
    #[test]
    fn waits_grow_and_are_forgotten() {
        let l = Limiter::default();
        // As if every try so far had begun `ms` earlier.
        let later = |ms: i64| {
            for t in l.map.lock().unwrap().values_mut() {
                t.until -= ms;
                t.failed.iter_mut().for_each(|f| *f -= ms);
            }
        };
        let wait = |l: &Limiter| {
            let m = l.map.lock().unwrap();
            (m["ip"].until - now_ms() + 500) / 1000
        };
        for _ in 0..5 {
            l.begin(&["ip"]).unwrap();
        }
        for secs in [30, 60, 120, 240, 480, 900, 900] {
            assert_eq!(wait(&l), secs);
            later(secs * 1000 + 1000);
            // A right one in between changes nothing about the next wrong one's wait.
            l.begin(&["ip"]).unwrap();
            l.undo(&["ip"]);
            l.begin(&["ip"]).unwrap();
        }
        later(FORGOTTEN_MS + 1000);
        for _ in 0..4 {
            l.begin(&["ip"]).unwrap();
        }
        l.begin(&["ip"]).unwrap();
        assert_eq!(wait(&l), 30);
    }
}
