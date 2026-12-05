//! Background jobs: nightly snapshot, rescan and backup self-check, daily update check, quiet-hour install, trash purge,
//! preview-cache eviction, alerts and housekeeping.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Timelike;
use rusqlite::params;

use crate::app::{App, kv_set};
use crate::db::now_ms;
use crate::{files, health, ingest, library, scanner, updates};

pub fn start(app: &Arc<App>) {
    let app = app.clone();
    tokio::spawn(async move {
        // The Trash can't hide a file, whatever happened while the server was down.
        if let Err(e) = files::reconcile_trash(&app).await {
            tracing::warn!("trash reconcile: {e:#}");
        }
        // Photos backed up before the PC kept files' own dates get the phone's date back.
        if let Err(e) = ingest::restore_dates(&app).await {
            tracing::warn!("restoring backed-up photos' dates: {e:#}");
        }
        let mut last_hourly = 0i64;
        let mut last_alerts = 0i64;
        let mut done_today: std::collections::HashSet<(&'static str, u32)> = Default::default();
        // First update check a few minutes after start, then daily.
        let mut next_update_check = now_ms() + 3 * 60_000;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                _ = app.shutdown.cancelled() => return,
            }
            let now = chrono::Local::now();
            let (hour, day) = (now.hour() as u8, chrono::Datelike::ordinal(&now));
            let s = app.settings();
            let mut daily = |name: &'static str, at: u8| -> bool {
                hour == at && done_today.insert((name, day))
            };
            if daily("snapshot", s.snapshots.hour)
                && let Err(e) = snapshot(&app).await
            {
                tracing::warn!("snapshot: {e:#}");
            }
            if daily("rescan", s.rescan_hour) {
                rescan_all(&app).await;
                if let Err(e) = ingest::self_check(&app).await {
                    tracing::warn!("self-check: {e:#}");
                }
            }
            if daily("trash", 5) {
                match files::purge_expired(&app).await {
                    Ok(n) if n > 0 => tracing::info!("trash: purged {n} expired item(s)"),
                    Err(e) => tracing::warn!("trash purge: {e:#}"),
                    _ => {}
                }
                if let Err(e) = files::reconcile_trash(&app).await {
                    tracing::warn!("trash reconcile: {e:#}");
                }
                housekeeping(&app).await;
            }
            if now_ms() >= next_update_check {
                next_update_check = now_ms() + 24 * 3600 * 1000;
                if let Err(e) = updates::check_now(&app).await {
                    tracing::info!("update check: {e:#}");
                }
            }
            updates::maybe_install_quietly(&app).await;
            if now_ms() - last_alerts > 10 * 60_000 {
                last_alerts = now_ms();
                if let Err(e) = health::raise_alerts(&app).await {
                    tracing::warn!("health alerts: {e:#}");
                }
            }
            if now_ms() - last_hourly > 3_600_000 {
                last_hourly = now_ms();
                if let Err(e) = ingest::gc(&app).await {
                    tracing::warn!("upload cleanup: {e:#}");
                }
                if let Err(e) = crate::music::gc(&app).await {
                    tracing::warn!("music upload cleanup: {e:#}");
                }
                if let Err(e) = evict_previews(&app).await {
                    tracing::warn!("preview eviction: {e:#}");
                }
                let a = app.clone();
                let _ = tokio::task::spawn_blocking(move || trim_file_pictures(&a)).await;
                scanner::retry_transient(&app).await;
            }
        }
    });
}

async fn rescan_all(app: &Arc<App>) {
    let Ok(libs) = app.state.read(library::all).await else {
        return;
    };
    for l in libs {
        let r = match l.kind {
            crate::library::Kind::Music => crate::music::index(app, &l).await,
            crate::library::Kind::Photos => scanner::full_scan(app, &l).await,
            crate::library::Kind::Files => continue,
        };
        if let Err(e) = r {
            tracing::warn!("nightly rescan of {}: {e:#}", l.name);
        }
    }
}

pub fn snapshot_dir(app: &App) -> PathBuf {
    app.settings()
        .snapshots
        .dir
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| app.paths.default_snapshots.clone())
}

/// Writes a consistent copy of the state DB (VACUUM INTO) and keeps the newest N.
pub async fn snapshot(app: &Arc<App>) -> Result<PathBuf> {
    let dir = snapshot_dir(app);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let name = format!(
        "cloudform-state-{}.db",
        chrono::Local::now().format("%Y-%m-%d-%H%M")
    );
    let target = dir.join(name);
    let t = target.clone();
    app.state
        .write(move |c| {
            c.execute("VACUUM INTO ?1", [t.display().to_string()])?;
            Ok(())
        })
        .await?;
    let keep = app.settings().snapshots.keep.max(1) as usize;
    let mut all: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with("cloudform-state-"))
                .unwrap_or(false)
        })
        .collect();
    all.sort();
    while all.len() > keep {
        let _ = std::fs::remove_file(all.remove(0));
    }
    let now = now_ms().to_string();
    app.state
        .write(move |c| kv_set(c, "last_snapshot", &now))
        .await?;
    app.resolve_alert("health:snapshots").await;
    tracing::info!("state snapshot written to {}", target.display());
    Ok(target)
}

/// Pictures of files in Files (`files::file_picture`) get a quarter of the preview space, at least
/// 1 GB; past that the oldest go first, made again if they're looked at.
// ponytail: oldest-made, not least-viewed (no access log); fine while they're cheap to remake.
fn trim_file_pictures(app: &Arc<App>) {
    let cap = (app.settings().thumbs.preview_cap_gb as u64 * 1_000_000_000 / 4).max(1_000_000_000);
    let mut all: Vec<(std::time::SystemTime, u64, PathBuf)> =
        walkdir::WalkDir::new(files::file_pictures(app))
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), e.into_path()))
            })
            .collect();
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    if total <= cap {
        return;
    }
    all.sort();
    for (_, len, p) in all {
        if total <= cap / 10 * 9 {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}

/// Drops the least recently viewed previews once the cache passes its cap.
async fn evict_previews(app: &Arc<App>) -> Result<()> {
    let cap = app.settings().thumbs.preview_cap_gb as i64 * 1_000_000_000;
    let total: i64 = app
        .cache
        .read(|c| {
            Ok(
                c.query_row("SELECT COALESCE(SUM(bytes), 0) FROM previews", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .await?;
    if total <= cap {
        return Ok(());
    }
    let mut over = total - cap * 9 / 10;
    let victims: Vec<(String, u32, i64)> = app
        .cache
        .read(|c| {
            let mut st =
                c.prepare("SELECT uid, size, bytes FROM previews ORDER BY last_access LIMIT 5000")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let fmt = app.settings().thumbs.format;
    let mut gone = vec![];
    for (uid, size, bytes) in victims {
        if over <= 0 {
            break;
        }
        let dir = app
            .paths
            .previews()
            .join(size.to_string())
            .join(&uid[..2.min(uid.len())]);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{uid}-"))
                {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let _ = fmt;
        over -= bytes;
        gone.push((uid, size));
    }
    let n = gone.len();
    app.cache
        .write(move |c| {
            let tx = c.transaction()?;
            for (u, s) in gone {
                tx.execute(
                    "DELETE FROM previews WHERE uid = ?1 AND size = ?2",
                    params![u, s],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    tracing::info!("preview cache: evicted {n} preview(s)");
    Ok(())
}

async fn housekeeping(app: &Arc<App>) {
    let _ = app
        .state
        .write(|c| {
            let now = now_ms();
            c.execute(
                "DELETE FROM sessions WHERE last_seen_at < ?1",
                [now - 31 * 24 * 3600 * 1000],
            )?;
            c.execute("DELETE FROM pairing_codes WHERE expires_at < ?1", [now])?;
            c.execute(
                "DELETE FROM audit WHERE at < ?1",
                [now - 365 * 24 * 3600 * 1000],
            )?;
            c.execute(
                "DELETE FROM alerts WHERE resolved_at IS NOT NULL AND resolved_at < ?1",
                [now - 30 * 24 * 3600 * 1000],
            )?;
            Ok(())
        })
        .await;
}
