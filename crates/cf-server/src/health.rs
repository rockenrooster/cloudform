//! Health page (green/amber/red with a one-line fix), alerts, and the diagnostics bundle.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::body::Body;
use axum::extract::State;
use axum::http::header;
use axum::response::Response;
use cf_proto::{HealthCheck, HealthReport, Level};

use crate::app::{App, VERSION, kv_get};
use crate::auth::Admin;
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, human_bytes};

const DAY: i64 = 24 * 3600 * 1000;

fn check(
    id: &str,
    title: &str,
    level: Level,
    detail: impl Into<String>,
    fix: Option<&str>,
) -> HealthCheck {
    HealthCheck {
        id: id.into(),
        title: title.into(),
        level,
        detail: detail.into(),
        fix: fix.map(str::to_string),
    }
}

/// For someone looking: what the disks said lately.
pub async fn report(app: &Arc<App>) -> Result<HealthReport> {
    report_with(app, Duration::from_secs(10 * 60)).await
}

/// `disks`: how old the disks' last word on their health may be.
async fn report_with(app: &Arc<App>, disks: Duration) -> Result<HealthReport> {
    let s = app.settings();
    let mut checks = vec![];
    let libs = app.state.read(library::all).await?;
    if libs.is_empty() {
        checks.push(check(
            "libraries",
            "Library folders",
            Level::Error,
            "No library folders yet.",
            Some("Add a folder in Settings → Libraries."),
        ));
    }
    let floor = s.backup.free_space_floor_gb as u64 * 1_000_000_000;
    for l in &libs {
        let id = format!("library:{}", l.id);
        if !l.online() {
            checks.push(check(
                &id,
                &l.name,
                Level::Error,
                format!("{} is missing.", l.path.display()),
                Some("Reconnect the drive. Backups to it are paused until it's back."),
            ));
            continue;
        }
        match crate::fsutil::disk_space(&l.path) {
            Some((free, _)) if l.writable && free < floor => checks.push(check(
                &id,
                &l.name,
                Level::Error,
                format!("Only {} free; backups are paused.", human_bytes(free)),
                Some("Free some space on this drive."),
            )),
            Some((free, _)) if l.writable && free < floor * 2 => checks.push(check(
                &id,
                &l.name,
                Level::Warn,
                format!("{} free.", human_bytes(free)),
                Some("Free some space soon; backups stop at the floor."),
            )),
            Some((free, _)) => checks.push(check(
                &id,
                &l.name,
                Level::Ok,
                format!("Online · {} free", human_bytes(free)),
                None,
            )),
            None => checks.push(check(&id, &l.name, Level::Ok, "Online", None)),
        }
    }
    // Phones that went quiet.
    let devices: Vec<(i64, String, Option<i64>, Option<i64>)> = app
        .state
        .read(|c| {
            let mut st = c.prepare("SELECT id, name, last_seen_at, last_backup_at FROM devices WHERE revoked_at IS NULL")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    for (id, name, seen, backup) in devices {
        let last = seen.max(backup).unwrap_or(0);
        let days = (now_ms() - last) / DAY;
        let cid = format!("device:{id}");
        if days >= 3 {
            checks.push(check(&cid, &name, Level::Warn, format!("Silent for {days} days."), Some("Open CloudForm on the phone and check its battery settings (Backup → Battery checklist).")));
        } else {
            checks.push(check(&cid, &name, Level::Ok, "Checked in recently.", None));
        }
    }
    // Disks Windows says are failing (pool members included); "Unknown" is common on USB enclosures.
    let ask = move || crate::fsutil::disk_health(disks);
    if let Ok(Some(disks)) = tokio::task::spawn_blocking(ask).await {
        let failing: Vec<_> = disks
            .iter()
            .filter(|d| matches!(d.health.as_str(), "Warning" | "Unhealthy"))
            .collect();
        if failing.is_empty() {
            checks.push(check(
                "disks",
                "Drive health",
                Level::Ok,
                format!("Windows reports all {} drives healthy.", disks.len()),
                None,
            ));
        }
        for d in failing {
            let level = if d.health == "Unhealthy" {
                Level::Error
            } else {
                Level::Warn
            };
            let status = if d.status.is_empty() || d.status == "OK" {
                String::new()
            } else {
                format!(" ({})", d.status)
            };
            checks.push(check(
                &format!("disk:{}", d.id),
                &format!("Drive health: {}", d.name),
                level,
                format!(
                    "Windows reports this drive as {}{status}.",
                    d.health.to_lowercase()
                ),
                Some("Copy anything on it that isn't backed up elsewhere, then replace the drive."),
            ));
        }
    }
    let tools = cf_media::Tools::discover();
    checks.push(if let (Some(ff), Some(_)) = (&tools.ffmpeg, &tools.ffprobe) {
        check("ffmpeg", "Video and HEIC support", Level::Ok, format!("Using {}", ff.display()), None)
    } else {
        check("ffmpeg", "Video and HEIC support", Level::Warn, "ffmpeg isn't installed, so videos and HEIC photos have no thumbnails.", Some("Install it (winget install Gyan.FFmpeg) or put ffmpeg.exe and ffprobe.exe next to cloudform.exe."))
    });
    let failed: i64 = app
        .cache
        .read(|c| {
            Ok(
                c.query_row("SELECT COUNT(*) FROM items WHERE work = 2", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .await?;
    let pending: i64 = app
        .cache
        .read(|c| {
            Ok(
                c.query_row("SELECT COUNT(*) FROM items WHERE work = 1", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .await?;
    checks.push(match (pending, failed) {
        _ if app.scanner.is_scanning() => check(
            "cache",
            "Thumbnails",
            Level::Ok,
            "Scanning your folders…",
            None,
        ),
        (p, _) if p > 0 => check(
            "cache",
            "Thumbnails",
            Level::Ok,
            format!("Making thumbnails: {p} to go."),
            None,
        ),
        (_, f) if f > 0 => check(
            "cache",
            "Thumbnails",
            Level::Warn,
            unreadable(app, f).await?,
            Some("Open them on the PC to see if they're damaged. A rescan (Settings → Libraries) tries them again."),
        ),
        _ => check("cache", "Thumbnails", Level::Ok, "Up to date.", None),
    });
    if let Some(e) = app.updater.failed() {
        checks.push(check(
            "updates",
            "Updates",
            Level::Warn,
            format!("Last check failed: {e}"),
            Some("Check the internet connection; it retries daily."),
        ));
    } else if let Some(v) = app.updater.ready_version() {
        checks.push(check(
            "updates",
            "Updates",
            Level::Ok,
            format!(
                "Version {v} is ready and installs at {}:00.",
                s.updates.quiet_hour
            ),
            None,
        ));
    } else {
        checks.push(check(
            "updates",
            "Updates",
            Level::Ok,
            format!("Version {VERSION} is current."),
            None,
        ));
    }
    if let Some(exp) = app.updater.token_expires()
        && exp - now_ms() < 14 * DAY
    {
        let date = chrono::DateTime::from_timestamp_millis(exp)
            .map(|d| d.with_timezone(&chrono::Local).format("%b %-d").to_string())
            .unwrap_or_default();
        checks.push(check(
            "update_token",
            "Update token",
            Level::Warn,
            if exp <= now_ms() {
                format!("The GitHub token for updates expired on {date}.")
            } else {
                format!("The GitHub token for updates expires on {date}.")
            },
            Some("Create a new read-only token on GitHub and paste it under Settings → Updates."),
        ));
    }
    if !app.supervised {
        checks.push(check("service", "Service", Level::Warn, "Running outside the Windows service, so updates can't install or roll back by themselves.", Some("Install it with: cloudform install (administrator terminal).")));
    }
    // An encrypted group whose files aren't all encrypted yet (a folder it couldn't reach, files it
    // couldn't change): its group page says so too.
    let crypt: Vec<(i64, String)> = app
        .state
        .read(|c| {
            let mut st = c.prepare("SELECT id, name FROM user_groups WHERE private != 0")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    for (g, name) in crypt {
        if let Some(words) = crate::private::leftover(g) {
            checks.push(check(
                &format!("group-crypt:{g}"),
                &format!("{name}: encryption"),
                Level::Error,
                words,
                Some("Fix what's named here; the next rescan (Libraries → Rescan, or tonight's) finishes the rest."),
            ));
        }
    }
    // CloudForm's own copies where Files would show them (set before this was refused).
    let snapshots = crate::tasks::snapshot_dir(app);
    if let Some(l) = crate::fsutil::overlapping(&libs, &snapshots) {
        checks.push(check(
            "snapshots-place",
            "State snapshots",
            Level::Error,
            format!(
                "{} is inside the library \"{}\" (or holds it), so everyone who sees that library can download copies of CloudForm's accounts and link addresses.",
                snapshots.display(),
                l.name
            ),
            Some("Pick a folder outside your libraries under Settings → Backups, then delete the old snapshots there."),
        ));
    }
    if let Some(cache) = s
        .thumbs
        .cache_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        && let Some(l) = crate::fsutil::overlapping(&libs, std::path::Path::new(cache))
    {
        checks.push(check(
            "cache-place",
            "Cache folder",
            Level::Error,
            format!("{cache} is inside the library \"{}\" (or holds it), so everyone who sees that library can download its pictures.", l.name),
            Some("Pick a folder outside your libraries under Settings → Thumbnails."),
        ));
    }
    let last_snap: Option<i64> = app
        .state
        .read(|c| kv_get(c, "last_snapshot"))
        .await?
        .and_then(|v| v.parse().ok());
    checks.push(match last_snap {
        Some(t) if now_ms() - t < 2 * DAY => check(
            "snapshots",
            "Nightly state backup",
            Level::Ok,
            "Last night's snapshot is in place.",
            None,
        ),
        Some(_) => check(
            "snapshots",
            "Nightly state backup",
            Level::Warn,
            "The last snapshot is more than a day old.",
            Some("Check that the snapshot folder exists and has space."),
        ),
        None => check(
            "snapshots",
            "Nightly state backup",
            Level::Ok,
            format!("First snapshot tonight at {}:00.", s.snapshots.hour),
            None,
        ),
    });
    let last_check: Option<cf_proto::SelfCheckResult> = app
        .state
        .read(|c| kv_get(c, "last_selfcheck"))
        .await?
        .and_then(|v| serde_json::from_str(&v).ok());
    checks.push(match last_check {
        Some(r) if r.damaged.is_empty() => check(
            "selfcheck",
            "Backup check",
            Level::Ok,
            format!(
                "Last check re-read {} backed-up files; all match.",
                r.checked
            ),
            None,
        ),
        Some(r) => check(
            "selfcheck",
            "Backup check",
            Level::Error,
            match r.damaged.len() {
                1 => "1 backed-up file changed on disk without being edited.".to_string(),
                n => format!("{n} backed-up files changed on disk without being edited."),
            },
            Some("Restore them from your other backup; the alert lists them."),
        ),
        None => check(
            "selfcheck",
            "Backup check",
            Level::Ok,
            "First check tonight, after the rescan.",
            None,
        ),
    });
    if let Some((ip, at)) = *app
        .untrusted_proxy
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        && now_ms() - at < DAY
        // Trusted since (Settings → Network): the warning goes right away, not a day later.
        && !crate::net::listed(&s.trusted_proxies, ip)
    {
        checks.push(check("proxy", "Reverse proxy", Level::Warn, format!("Requests arrive through a proxy at {ip} that isn't trusted, so they're treated as outside your home."), Some(&format!("If {ip} is your reverse proxy, add it under Settings → Network → Trusted proxies."))));
    }
    let admins_without_mfa: Vec<String> = app
        .state
        .read(|c| {
            let mut st = c.prepare(
                "SELECT display_name FROM users WHERE totp_enabled = 0 AND disabled = 0 ORDER BY id",
            )?;
            let rows = st.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    if !admins_without_mfa.is_empty() {
        checks.push(check("mfa", "Two-step sign-in", Level::Warn, format!("Not set up yet for {}.", admins_without_mfa.join(", ")), Some("Every account needs an authenticator app. They're asked to set it up the next time they sign in from a browser at home.")));
    }
    if crate::tls::builtin(&s.https) {
        let t = app.tls.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let d = s.https.domain.trim();
        checks.push(match (t.cert_at, t.error) {
            (_, Some((_, e))) => check("https", "HTTPS", Level::Error, format!("No certificate for {d} yet: {e}"), Some(&format!("Check that {d} points at your home's public address and that port 443 is forwarded to this PC (port {}).", s.https.port))),
            (Some(_), None) => check("https", "HTTPS", Level::Ok, format!("Serving https://{d} with a Let's Encrypt certificate that renews by itself."), None),
            (None, None) => check("https", "HTTPS", Level::Ok, format!("Getting a certificate for {d}…"), None),
        });
    }
    if crate::net::public_url(app).is_none() {
        checks.push(check(
            "public_url",
            "Public address",
            Level::Warn,
            "Not set, so share links use whatever address the browser used.",
            Some("Set it under Settings → Network (e.g. https://photos.example.com)."),
        ));
    }
    if let Some((free, _)) = crate::fsutil::disk_space(&app.paths.cache)
        && free < 5_000_000_000
    {
        checks.push(check(
            "cache_disk",
            "Cache drive",
            Level::Warn,
            format!("Only {} free for thumbnails.", human_bytes(free)),
            Some("Free space on the cache drive or lower the preview cache cap."),
        ));
    }
    let overall = if checks.iter().any(|c| c.level == Level::Error) {
        Level::Error
    } else if checks.iter().any(|c| c.level == Level::Warn) {
        Level::Warn
    } else {
        Level::Ok
    };
    Ok(HealthReport {
        overall,
        checks,
        generated_at: now_ms(),
    })
}

/// Names the files that couldn't be read: the newest few, and how many more.
async fn unreadable(app: &Arc<App>, n: i64) -> Result<String> {
    let names: Vec<String> = app
        .cache
        .read(|c| {
            let mut st = c.prepare(
                "SELECT l.name, i.path FROM items i JOIN st.libraries l ON l.id = i.library_id
                 WHERE i.work = 2 ORDER BY i.mtime DESC LIMIT 5",
            )?;
            let rows = st.query_map([], |r| {
                let (lib, path): (String, String) = (r.get(0)?, r.get(1)?);
                Ok(format!("{lib}\\{}", path.replace('/', "\\")))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let more = n - names.len() as i64;
    Ok(format!(
        "{} couldn't be read (damaged or unsupported): {}{}.",
        if n == 1 {
            "1 file".into()
        } else {
            format!("{n} files")
        },
        names.join(", "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        }
    ))
}

/// Turns red/amber health items that need attention into alerts (shown on phones too), and
/// resolves them once they're fixed.
pub async fn raise_alerts(app: &Arc<App>) -> Result<()> {
    // Every ten minutes, but disks fail slowly: they're asked a few times a day.
    let r = report_with(app, Duration::from_secs(6 * 3600)).await?;
    for c in &r.checks {
        let alertable = c.id.starts_with("library:")
            || c.id.starts_with("device:")
            || c.id.starts_with("disk:")
            || c.id == "snapshots"
            || c.id == "update_token";
        if !alertable {
            continue;
        }
        let key = format!("health:{}", c.id);
        if c.level == Level::Ok {
            app.resolve_alert(&key).await;
        } else {
            let text = match &c.fix {
                Some(f) => format!("{} {f}", c.detail),
                None => c.detail.clone(),
            };
            app.raise_alert(&key, None, c.level, &c.title, &text).await;
        }
    }
    // Items that went away (a removed phone, a cleared token) resolve their alerts too.
    let open: Vec<String> = app
        .state
        .read(|c| {
            let mut st = c.prepare(
                "SELECT key FROM alerts WHERE key LIKE 'health:%' AND resolved_at IS NULL",
            )?;
            let rows = st.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    for k in open {
        if !r.checks.iter().any(|c| k == format!("health:{}", c.id)) {
            app.resolve_alert(&k).await;
        }
    }
    Ok(())
}

/// One download with logs, health and settings (no secrets) for troubleshooting.
pub async fn diagnostics(State(app): State<Arc<App>>, Admin(_c): Admin) -> ApiResult<Response> {
    let health = report(&app).await?;
    let settings = app.settings();
    let logs = app.paths.logs.clone();
    let status = crate::updates::status_of(&app).await;
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        z.start_file("health.json", opts)?;
        z.write_all(serde_json::to_string_pretty(&health)?.as_bytes())?;
        z.start_file("settings.json", opts)?;
        z.write_all(serde_json::to_string_pretty(&settings)?.as_bytes())?;
        z.start_file("updates.json", opts)?;
        z.write_all(serde_json::to_string_pretty(&status)?.as_bytes())?;
        z.start_file("version.txt", opts)?;
        z.write_all(format!("CloudForm {VERSION}\n{}\n", std::env::consts::OS).as_bytes())?;
        let mut files: Vec<_> = std::fs::read_dir(&logs)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.sort();
        for f in files.iter().rev().take(3) {
            if let Ok(b) = std::fs::read(f) {
                z.start_file(
                    format!(
                        "logs/{}",
                        f.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    opts,
                )?;
                z.write_all(&b)?;
            }
        }
        Ok(z.finish()?.into_inner())
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"cloudform-diagnostics.zip\"",
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::internal(e.to_string()))
}
