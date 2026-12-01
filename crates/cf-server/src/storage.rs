//! How much room the cache folder takes (thumbnails, previews, the photo index) and what's free on
//! its drive: Settings → Thumbnails in the web app, and an admin's phone.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use cf_proto::CacheUsage;

use crate::app::App;
use crate::auth::{Admin, Device};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/storage", get(admin_usage))
        .route("/device/storage", get(phone_usage))
}

async fn admin_usage(State(app): State<Arc<App>>, Admin(_c): Admin) -> ApiResult<Json<CacheUsage>> {
    Ok(Json(usage(&app).await?))
}

async fn phone_usage(
    State(app): State<Arc<App>>,
    Device(c): Device,
) -> ApiResult<Json<CacheUsage>> {
    if !c.user.is_admin {
        return Err(AppError::forbidden("Only an admin can see the PC's cache."));
    }
    Ok(Json(usage(&app).await?))
}

/// A walk over a big cache takes a moment: one measurement serves everyone for a minute.
static LAST: Mutex<Option<(Instant, CacheUsage)>> = Mutex::new(None);
const FRESH: Duration = Duration::from_secs(60);

async fn usage(app: &Arc<App>) -> ApiResult<CacheUsage> {
    if let Some((at, u)) = LAST.lock().unwrap_or_else(|p| p.into_inner()).as_ref()
        && at.elapsed() < FRESH
    {
        return Ok(u.clone());
    }
    let dir = app.paths.cache.clone();
    let cap = app.settings().thumbs.preview_cap_gb as u64 * 1_000_000_000;
    let mut u = tokio::task::spawn_blocking(move || measure(&dir))
        .await
        .map_err(|e| AppError::internal(format!("measuring the cache: {e}")))?;
    u.preview_cap_bytes = cap;
    *LAST.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), u.clone()));
    Ok(u)
}

/// Sizes the cache folder by part, from its top-level names.
fn measure(dir: &Path) -> CacheUsage {
    let mut u = CacheUsage {
        path: dir.display().to_string(),
        ..Default::default()
    };
    for e in walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !e.file_type().is_file() {
            continue;
        }
        let len = e.metadata().map(|m| m.len()).unwrap_or(0);
        let top = e
            .path()
            .strip_prefix(dir)
            .ok()
            .and_then(|r| r.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        match top.as_str() {
            "thumbs" => u.thumbs_bytes += len,
            "previews" => u.previews_bytes += len,
            t if t.starts_with("metadata.db") => u.index_bytes += len,
            _ => u.other_bytes += len,
        }
        u.files += 1;
    }
    u.total_bytes = u.thumbs_bytes + u.previews_bytes + u.index_bytes + u.other_bytes;
    if let Some((free, total)) = crate::fsutil::disk_space(dir) {
        u.free_bytes = Some(free);
        u.disk_bytes = Some(total);
    }
    u.measured_at = now_ms();
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_sorts_the_cache_by_part() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("thumbs/ab")).unwrap();
        std::fs::create_dir_all(p.join("previews/1600/ab")).unwrap();
        std::fs::create_dir_all(p.join("trash")).unwrap();
        std::fs::write(p.join("thumbs/ab/x.webp"), vec![0u8; 10]).unwrap();
        std::fs::write(p.join("previews/1600/ab/x-1.webp"), vec![0u8; 20]).unwrap();
        std::fs::write(p.join("metadata.db"), vec![0u8; 30]).unwrap();
        std::fs::write(p.join("metadata.db-wal"), vec![0u8; 5]).unwrap();
        std::fs::write(p.join("trash/1.webp"), vec![0u8; 7]).unwrap();
        let u = measure(p);
        assert_eq!(
            (
                u.thumbs_bytes,
                u.previews_bytes,
                u.index_bytes,
                u.other_bytes
            ),
            (10, 20, 35, 7)
        );
        assert_eq!((u.total_bytes, u.files), (72, 5));
    }
}
