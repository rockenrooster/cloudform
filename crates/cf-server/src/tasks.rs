//! Background jobs: nightly snapshot, rescan and backup self-check, daily update check, quiet-hour install, trash purge,
//! preview-cache eviction, alerts and housekeeping.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate};
use rusqlite::params;

use crate::app::{App, kv_get, kv_set};
use crate::db::now_ms;
use crate::{files, health, ingest, library, media, scanner, updates};

const HOUR_MS: i64 = 3600 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// The jobs done once a day, and when each last ran (kept in the state database). One whose hour
/// passed while the PC was off or asleep runs when it's back.
struct Daily {
    ran: HashMap<&'static str, i64>,
    started: Instant,
}

/// The last time a clock said `hour`:00.
fn last_time(now: DateTime<Local>, hour: u8) -> i64 {
    let at = |d: NaiveDate| {
        d.and_hms_opt(hour.min(23) as u32, 0, 0)?
            .and_local_timezone(Local)
            .earliest()
    };
    let today = now.date_naive();
    at(today)
        .filter(|t| *t <= now)
        .or_else(|| at(today.pred_opt()?))
        .map_or(0, |t| t.timestamp_millis())
}

/// Is a job of this hour due, when it last ran at `ran`? One that missed its hour waits until the
/// server has been up a while: a PC that was just turned on has enough to do.
fn is_due(now: DateTime<Local>, hour: u8, ran: i64, up: Duration) -> bool {
    let time = last_time(now, hour);
    let missed = now.timestamp_millis() - time >= HOUR_MS;
    ran < time && (!missed || up >= Duration::from_secs(15 * 60))
}

impl Daily {
    async fn load(app: &Arc<App>, names: [&'static str; 3]) -> Self {
        let ran = app
            .state
            .read(move |c| {
                let mut ran = HashMap::new();
                for n in names {
                    let at = kv_get(c, &format!("ran:{n}"))?.and_then(|v| v.parse().ok());
                    // Never ran, or by a clock that was ahead: from its next hour on.
                    ran.insert(n, at.unwrap_or(i64::MAX).min(now_ms()));
                }
                Ok(ran)
            })
            .await
            .unwrap_or_default();
        Self {
            ran,
            started: Instant::now(),
        }
    }

    /// Whether to run a job now; from then on it has run.
    async fn due(&mut self, app: &Arc<App>, name: &'static str, hour: u8) -> bool {
        let ran = self.ran.entry(name).or_insert_with(now_ms);
        if !is_due(Local::now(), hour, *ran, self.started.elapsed()) {
            return false;
        }
        *ran = now_ms();
        let at = ran.to_string();
        let _ = app
            .state
            .write(move |c| kv_set(c, &format!("ran:{name}"), &at))
            .await;
        true
    }
}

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
        let mut daily = Daily::load(&app, ["snapshot", "rescan", "trash"]).await;
        // First update check a few minutes after start, then daily.
        let mut next_update_check = now_ms() + 3 * 60_000;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                _ = app.shutdown.cancelled() => return,
            }
            let s = app.settings();
            if daily.due(&app, "snapshot", s.snapshots.hour).await
                && let Err(e) = snapshot(&app).await
            {
                tracing::warn!("snapshot: {e:#}");
            }
            if daily.due(&app, "rescan", s.rescan_hour).await {
                rescan_all(&app).await;
                if let Err(e) = ingest::self_check(&app).await {
                    tracing::warn!("self-check: {e:#}");
                }
            }
            if daily.due(&app, "trash", 5).await {
                match files::purge_expired(&app).await {
                    Ok(n) if n > 0 => tracing::info!("trash: purged {n} expired item(s)"),
                    Err(e) => tracing::warn!("trash purge: {e:#}"),
                    _ => {}
                }
                if let Err(e) = files::reconcile_trash(&app).await {
                    tracing::warn!("trash reconcile: {e:#}");
                }
                housekeeping(&app).await;
                let a = app.clone();
                match tokio::task::spawn_blocking(move || clean_pictures(&a)).await {
                    Ok(Ok((n, bytes))) if n > 0 => tracing::info!(
                        "cache: removed {n} pictures of photos that are gone or changed ({})",
                        library::human_bytes(bytes)
                    ),
                    Ok(Err(e)) => tracing::warn!("cache cleanup: {e:#}"),
                    _ => {}
                }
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
                let _ = tokio::task::spawn_blocking(move || {
                    trim_file_pictures(&a);
                    updates::clean_up(&a);
                })
                .await;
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
            crate::fsutil::to_disk(&t)?; // SQLite leaves it in memory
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

/// Removes the cached pictures nothing shows any more: of photos that are gone (they'd stay on disk
/// for good), and of a photo's earlier versions or another format. Not ones made in the last day:
/// a new photo has its picture before its row says so. Returns how many, and their bytes.
fn clean_pictures(app: &App) -> Result<(u64, u64)> {
    let now: HashMap<String, u32> = app.cache.read_blocking(|c| {
        let mut st = c.prepare("SELECT uid, thumb_v FROM items")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u32)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    })?;
    if now.is_empty() {
        return Ok((0, 0)); // a new cache, not looked through yet
    }
    let ext = media::ext(app.settings().thumbs.format);
    let day_ago = SystemTime::now() - Duration::from_millis(DAY_MS as u64);
    let (mut n, mut bytes) = (0, 0);
    for (dir, previews) in [(app.paths.thumbs(), false), (app.paths.previews(), true)] {
        for e in walkdir::WalkDir::new(dir).into_iter().flatten() {
            let Some(name) = e.file_name().to_str().filter(|_| e.file_type().is_file()) else {
                continue;
            };
            // `<uid>.webp`, and `<uid>-<version>.webp` for previews.
            let current = name.rsplit_once('.').is_some_and(|(stem, x)| {
                let shown = match stem.rsplit_once('-').filter(|_| previews) {
                    Some((uid, v)) => now.get(uid).is_some_and(|now| now.to_string() == v),
                    None => !previews && now.contains_key(stem),
                };
                shown && x == ext
            });
            if let (false, Ok(md)) = (current, e.metadata())
                && md.modified().is_ok_and(|t| t < day_ago)
                && std::fs::remove_file(e.path()).is_ok()
            {
                n += 1;
                bytes += md.len();
            }
        }
    }
    app.cache.write_blocking(|c| {
        Ok(c.execute(
            "DELETE FROM previews WHERE uid NOT IN (SELECT uid FROM items)",
            [],
        )?)
    })?;
    Ok((n, bytes))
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
    // Ids of photos that are gone: past the longest one waits in the Trash, and only those nothing
    // goes by any more (another photo at the same path would get the album the old one was in).
    let keep_ids = (app.settings().trash_retention_days as i64 + 30) * DAY_MS;
    let forget_ids = format!(
        "DELETE FROM path_ids WHERE gone_at < ?1 AND NOT {}",
        crate::scanner::referred("path_ids.uid")
    );
    let _ = app
        .state
        .write(move |c| {
            let now = now_ms();
            c.execute(&forget_ids, [now - keep_ids])?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_daily_job_runs_at_its_hour_or_once_the_pc_is_back() {
        let at = |d: u32, h: u32, m: u32| Local.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap();
        let ran = |d, h, m| at(d, h, m).timestamp_millis();
        let (long, short) = (Duration::from_secs(3600), Duration::from_secs(60));
        // It ran last night: not again before 4, then once.
        assert!(!is_due(at(10, 3, 59), 4, ran(9, 4, 0), long));
        assert!(is_due(at(10, 4, 0), 4, ran(9, 4, 0), long));
        assert!(is_due(at(10, 4, 0), 4, ran(9, 4, 0), short));
        assert!(!is_due(at(10, 4, 1), 4, ran(10, 4, 0), long));
        // Off or asleep at 4: once it has been up a while.
        assert!(!is_due(at(10, 9, 0), 4, ran(9, 4, 0), short));
        assert!(is_due(at(10, 9, 0), 4, ran(9, 4, 0), long));
        assert!(!is_due(at(10, 9, 1), 4, ran(10, 9, 0), long));
        assert!(is_due(at(11, 4, 0), 4, ran(10, 9, 0), long));
        // Off since the evening before: last night's still counts after midnight.
        assert!(is_due(at(11, 1, 0), 23, ran(9, 23, 0), long));
        assert_eq!(last_time(at(11, 1, 0), 23), ran(10, 23, 0));
    }

    /// SQLite leaves `VACUUM INTO`'s copy in memory, and older copies go once it is made.
    #[tokio::test]
    async fn the_nightly_copy_is_on_the_disk() {
        let e = crate::ingest::props::env().await;
        let copy = snapshot(&e.app).await.unwrap();
        assert!(copy.is_file());
        assert!(crate::fsutil::forced(&copy));
    }

    /// The id of a photo long gone is forgotten, unless something still goes by it.
    #[tokio::test]
    async fn ids_still_in_use_are_kept() {
        let e = crate::ingest::props::env().await;
        e.app
            .state
            .write(|c| {
                c.execute_batch(
                    "INSERT INTO path_ids(library_id, path, uid, gone_at) VALUES
                       (1, 'here.jpg', 'here', NULL), (1, 'old.jpg', 'old', 1), (1, 'heart.jpg', 'heart', 1),
                       (1, 'cover.jpg', 'cover', 1);
                     INSERT INTO favorites VALUES (1, 'heart', 0);
                     INSERT INTO albums(owner_id, name, cover_uid, created_at, updated_at) VALUES (1, 'A', 'cover', 0, 0);",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        housekeeping(&e.app).await;
        let left: Vec<String> = e
            .app
            .state
            .read(|c| {
                let mut st = c.prepare("SELECT uid FROM path_ids ORDER BY uid")?;
                let rows = st.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(left, ["cover", "heart", "here"]);
    }

    /// Pictures of photos that are gone, or of how they were, leave the cache; the rest stays.
    #[tokio::test]
    async fn pictures_of_gone_photos_leave_the_cache() {
        let e = crate::ingest::props::env().await;
        let app = &e.app;
        app.cache
            .write(|c| {
                c.execute_batch(
                    "INSERT INTO items(uid, library_id, path, dir, name, kind, size, mtime, taken_at, month, mime, thumb_v, seq)
                     VALUES ('aa1', 1, 'a.jpg', '', 'a.jpg', 1, 1, 1, 1, '2026-01', 'image/jpeg', 7, 1);
                     INSERT INTO previews VALUES ('aa1', 1600, 1, 1), ('bb2', 1600, 1, 1);",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let (thumbs, previews) = (app.paths.thumbs(), app.paths.previews().join("1600"));
        let put = |p: PathBuf, days: i64| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"picture").unwrap();
            crate::fsutil::set_mtime_ms(&p, now_ms() - days * DAY_MS).unwrap();
            p
        };
        let stay = [
            put(thumbs.join("aa/aa1.webp"), 90),
            put(thumbs.join("cc/cc3.webp"), 0), // being indexed right now
            put(previews.join("aa/aa1-7.webp"), 90),
        ];
        let go = [
            put(thumbs.join("aa/aa1.jpg"), 90), // the other format, before it was changed
            put(thumbs.join("bb/bb2.webp"), 90),
            put(previews.join("aa/aa1-6.webp"), 90), // before it was turned
            put(previews.join("bb/bb2-1.webp"), 90),
        ];
        assert_eq!(clean_pictures(app).unwrap(), (4, 28));
        assert!(stay.iter().all(|p| p.exists()));
        assert!(!go.iter().any(|p| p.exists()));
    }
}
