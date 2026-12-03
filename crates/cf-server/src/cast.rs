//! Casting to a TV (Chromecast, Google TV). The TV's own player fetches photos and videos straight
//! from this server, and it can't send a phone's token: the phone asks for a cast key and puts it in
//! the media URLs it hands the TV (`?cast=`). A key reads only photo, video and file bytes
//! ([`crate::auth`] checks the route), for what that phone's account sees, until it expires or the
//! phone stops casting. Only its hash is kept.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use cf_proto::CastKey;
use rusqlite::params;

use crate::app::{App, hash_token, random_token};
use crate::auth::Device;
use crate::db::now_ms;
use crate::error::ApiResult;

/// A day: longer than any film a TV could be playing when the phone asked. The phone asks again
/// once half of it is gone, so a key the TV still uses always has hours left.
const KEY_MS: i64 = 24 * 3600 * 1000;

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/cast", post(start).delete(stop))
}

async fn start(State(app): State<Arc<App>>, Device(caller): Device) -> ApiResult<Json<CastKey>> {
    let key = random_token(32);
    let (h, device, now) = (hash_token(&key), caller.device_id, now_ms());
    app.state
        .write(move |c| {
            c.execute("DELETE FROM cast_keys WHERE expires_at <= ?1", [now])?;
            c.execute(
                "INSERT INTO cast_keys(key_hash, device_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
                params![h, device, now, now + KEY_MS],
            )?;
            Ok(())
        })
        .await?;
    Ok(Json(CastKey {
        key,
        expires_at: now + KEY_MS,
    }))
}

/// The phone stopped casting: its keys stop working now.
async fn stop(State(app): State<Arc<App>>, Device(caller): Device) -> ApiResult<StatusCode> {
    let device = caller.device_id;
    app.state
        .write(move |c| {
            c.execute("DELETE FROM cast_keys WHERE device_id = ?1", [device])?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
