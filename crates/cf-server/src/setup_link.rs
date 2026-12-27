//! One-time setup links: an account without its authenticator app yet can do its first sign-in
//! from outside the home network, to set the app up. An admin makes the link (at home); it works
//! once, for a day, over HTTPS, and still needs the account's password, so a link that leaks on the
//! way is no use on its own. The session it opens can only set up two-step sign-in, as at home.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use cf_proto::{SetupLink, SetupLinkInfo, SetupLinkSignIn, codes};
use rusqlite::{OptionalExtension, params};

use crate::app::{App, hash_token, random_token};
use crate::auth::{self, Admin, ClientInfo, UserRow};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::net;

const LIFETIME_MS: i64 = 24 * 3600 * 1000;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/users/{id}/setup-link", post(make))
        .route("/auth/setup-link/{token}", get(info))
        .route("/auth/setup-link", post(sign_in))
}

fn gone() -> AppError {
    AppError::new(
        StatusCode::UNAUTHORIZED,
        codes::EXPIRED,
        "This setup link expired or was already used. Ask whoever runs CloudForm for a new one.",
    )
}

/// An admin's link for an account that has no authenticator app yet; a new one replaces the last.
async fn make(
    State(app): State<Arc<App>>,
    Admin(c): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> ApiResult<Json<SetupLink>> {
    let user = app
        .state
        .read(move |db| auth::load_user(db, id))
        .await?
        .ok_or_else(|| AppError::not_found("There's no such account."))?;
    if user.has_totp {
        return Err(AppError::conflict(
            "This account already has two-step sign-in, so it can sign in from anywhere.",
        ));
    }
    if user.disabled {
        return Err(AppError::conflict(
            "This account is disabled. Turn it back on first.",
        ));
    }
    let token = random_token(32);
    let (h, now, by) = (hash_token(&token), now_ms(), c.user.id);
    let expires_at = now + LIFETIME_MS;
    app.state
        .write(move |db| {
            db.execute(
                "DELETE FROM setup_links WHERE user_id = ?1 OR expires_at < ?2",
                params![id, now],
            )?;
            db.execute(
                "INSERT INTO setup_links(token_hash, user_id, created_by, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![h, id, by, now, expires_at],
            )?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(c.user.id),
        c.client.ip,
        "setup_link_created",
        user.username,
    )
    .await;
    // Meant for outside the home network: the public address when there is one.
    let public = net::public_url(&app);
    let base = public
        .clone()
        .unwrap_or_else(|| net::base_url(&app, &headers, &c.client));
    Ok(Json(SetupLink {
        url: format!("{base}/welcome/{token}"),
        expires_at,
        public: public.is_some(),
    }))
}

/// The account a still-usable link is for.
async fn valid(app: &Arc<App>, token: &str) -> ApiResult<Option<(UserRow, i64)>> {
    let h = hash_token(token);
    Ok(app
        .state
        .read(move |db| {
            let row: Option<(i64, i64)> = db
                .query_row(
                    "SELECT user_id, expires_at FROM setup_links WHERE token_hash = ?1 AND used_at IS NULL",
                    [&h],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((uid, exp)) = row.filter(|r| r.1 > now_ms()) else {
                return Ok(None);
            };
            Ok(auth::load_user(db, uid)?
                .filter(|u| !u.disabled && !u.has_totp)
                .map(|u| (u, exp)))
        })
        .await?)
}

/// Who the link is for, so the page can greet them.
async fn info(
    State(app): State<Arc<App>>,
    ClientInfo(client): ClientInfo,
    Path(token): Path<String>,
) -> ApiResult<Json<SetupLinkInfo>> {
    let key = format!("setup-link:{}", client.ip);
    app.limiter.begin(&[&key])?;
    let found = valid(&app, &token).await;
    let Some((u, expires_at)) = found.inspect_err(|_| app.limiter.undo(&[&key]))? else {
        return Err(gone());
    };
    app.limiter.undo(&[&key]);
    Ok(Json(SetupLinkInfo {
        username: u.username,
        display_name: u.display_name,
        expires_at,
    }))
}

/// The link and the account's password: a session that can only set up two-step sign-in.
async fn sign_in(
    State(app): State<Arc<App>>,
    ClientInfo(client): ClientInfo,
    headers: HeaderMap,
    Json(req): Json<SetupLinkSignIn>,
) -> ApiResult<Response> {
    auth::https_or_home(&client)?;
    let key = format!("setup-link:{}", client.ip);
    // Per link too: guesses at its password from many addresses still meet a limit.
    let link_key = format!("setup-link-token:{}", hash_token(&req.token));
    let keys = [key.as_str(), link_key.as_str()];
    app.limiter.begin(&keys)?;
    let found = valid(&app, &req.token).await;
    let Some((user, _)) = found.inspect_err(|_| app.limiter.undo(&keys))? else {
        // There's no such link to count it for.
        app.limiter.undo(&[&link_key]);
        return Err(gone());
    };
    if !auth::check_password(&user.password_hash, &req.password).await {
        app.audit(Some(user.id), client.ip, "setup_link_failed", "")
            .await;
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::UNAUTHORIZED,
            "That password isn't right. Use the one you were given with the link.",
        ));
    }
    // Used once: two tries racing with the same link open one session at most.
    let h = hash_token(&req.token);
    let used = app
        .state
        .write(move |db| {
            Ok(db.execute(
                "UPDATE setup_links SET used_at = ?2 WHERE token_hash = ?1 AND used_at IS NULL",
                params![h, now_ms()],
            )? == 1)
        })
        .await
        .inspect_err(|_| app.limiter.undo(&keys))?;
    if !used {
        app.limiter.undo(&keys);
        return Err(gone());
    }
    app.limiter.ok(&key);
    app.limiter.ok(&link_key);
    crate::private::password_unlock(&app, user.id, &req.password).await;
    app.audit(Some(user.id), client.ip, "setup_link_used", "")
        .await;
    crate::api::finish_login(&app, user.id, None, client, &headers).await
}
