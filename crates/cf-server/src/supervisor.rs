//! The supervisor: a small, stable process (the Windows service) that runs the current version,
//! swaps to a downloaded one on request, health-checks it, and rolls back if it isn't healthy.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use cf_proto::UpdateEvent;

use crate::app::{EXIT_RESTART, EXIT_UPDATE, Paths};
use crate::db::now_ms;
use crate::updates::{append_history, exe_name};

const HEALTH_WAIT: Duration = Duration::from_secs(60);
const CRASH_WINDOW: Duration = Duration::from_secs(600);

pub struct Config {
    pub install: PathBuf,
    pub data: PathBuf,
    pub listen: SocketAddr,
    /// Inherit stdout/stderr (console) or discard them (service; the server logs to files).
    pub console: bool,
}

fn read_ptr(p: &Path) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn write_ptr(p: &Path, v: &str) -> Result<()> {
    crate::fsutil::write_atomic(p, v.as_bytes())
}

/// The version to run: `current`, else the newest folder in `versions\`.
fn current_version(install: &Path) -> Result<String> {
    if let Some(v) = read_ptr(&install.join("current"))
        && install.join("versions").join(&v).join(exe_name()).is_file()
    {
        return Ok(v);
    }
    let mut best: Option<(semver::Version, String)> = None;
    for e in std::fs::read_dir(install.join("versions"))
        .context("no versions folder")?
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Ok(v) = semver::Version::parse(&name)
            && e.path().join(exe_name()).is_file()
            && best.as_ref().is_none_or(|b| v > b.0)
        {
            best = Some((v, name));
        }
    }
    best.map(|b| b.1).context("no installed version found")
}

fn spawn(cfg: &Config, version: &str) -> Result<Child> {
    let exe = cfg.install.join("versions").join(version).join(exe_name());
    let mut cmd = Command::new(&exe);
    cmd.arg("serve")
        .arg("--data-dir")
        .arg(&cfg.data)
        .arg("--listen")
        .arg(cfg.listen.to_string())
        .env("CLOUDFORM_SUPERVISED", "1")
        .env("CLOUDFORM_INSTALL_DIR", &cfg.install)
        .stdin(Stdio::piped());
    for (var, tool) in [
        ("CLOUDFORM_FFMPEG", "ffmpeg"),
        ("CLOUDFORM_FFPROBE", "ffprobe"),
    ] {
        let file = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
        // A version that ships its own copy (in `ffmpeg\`) finds it by itself.
        let shipped = exe
            .parent()
            .is_some_and(|d| d.join("ffmpeg").join(&file).is_file());
        let p = cfg.install.join(&file);
        if !shipped && p.is_file() && std::env::var_os(var).is_none() {
            cmd.env(var, p);
        }
    }
    if !cfg.console {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    tracing::info!("supervisor: starting {version}");
    cmd.spawn()
        .with_context(|| format!("start {}", exe.display()))
}

/// Asks the child to stop (closing its stdin), then kills it if it lingers.
fn stop(mut child: Child) {
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// GET /health on the loopback address; true when it reports `version`.
pub fn healthy(listen: SocketAddr, version: &str) -> bool {
    let addr = SocketAddr::new(
        if listen.ip().is_unspecified() {
            if listen.is_ipv4() {
                std::net::Ipv4Addr::LOCALHOST.into()
            } else {
                std::net::Ipv6Addr::LOCALHOST.into()
            }
        } else {
            listen.ip()
        },
        listen.port(),
    );
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    if s.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    let Some((head, body)) = buf.split_once("\r\n\r\n") else {
        return false;
    };
    if !head.starts_with("HTTP/1.1 200") {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(body.trim())
        .ok()
        .map(|v| v["status"] == "ok" && v["version"] == version)
        .unwrap_or(false)
}

fn wait_healthy(child: &mut Child, listen: SocketAddr, version: &str) -> bool {
    let deadline = Instant::now() + HEALTH_WAIT;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            tracing::warn!("supervisor: {version} exited during its health check ({status})");
            return false;
        }
        if healthy(listen, version) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

fn db_files(state_db: &Path) -> [PathBuf; 3] {
    let s = state_db.display().to_string();
    [
        state_db.to_path_buf(),
        PathBuf::from(format!("{s}-wal")),
        PathBuf::from(format!("{s}-shm")),
    ]
}

fn snapshot_state(paths: &Paths, target: &str) -> Result<PathBuf> {
    let dir = paths
        .data
        .join("update-snapshots")
        .join(format!("pre-{target}-{}", now_ms()));
    std::fs::create_dir_all(&dir)?;
    for f in db_files(&paths.state_db) {
        if f.is_file() {
            std::fs::copy(&f, dir.join(f.file_name().context("name")?))?;
        }
    }
    // Keep the last five pre-update snapshots.
    let root = paths.data.join("update-snapshots");
    let mut all: Vec<_> = std::fs::read_dir(&root)?
        .flatten()
        .map(|e| e.path())
        .collect();
    all.sort();
    while all.len() > 5 {
        let _ = std::fs::remove_dir_all(all.remove(0));
    }
    Ok(dir)
}

fn restore_state(paths: &Paths, snap: &Path) -> Result<()> {
    for f in db_files(&paths.state_db) {
        let _ = std::fs::remove_file(&f);
        let src = snap.join(f.file_name().context("name")?);
        if src.is_file() {
            std::fs::copy(&src, &f)?;
        }
    }
    Ok(())
}

fn log(paths: &Paths, from: &str, to: &str, outcome: &str, detail: &str) {
    tracing::info!("supervisor: {from} -> {to}: {outcome} {detail}");
    append_history(
        &paths.update_log(),
        &UpdateEvent {
            at: now_ms(),
            from: from.into(),
            to: to.into(),
            outcome: outcome.into(),
            detail: detail.into(),
        },
    );
}

fn mark_bad(paths: &Paths, v: &str) {
    let mut bad = crate::updates::bad_versions(&paths.bad_versions());
    if !bad.iter().any(|b| b == v) {
        bad.push(v.to_string());
        let _ = std::fs::write(paths.bad_versions(), bad.join("\n"));
    }
}

/// A swap in progress, written before `current` changes and removed once the new version is
/// healthy or rolled back. Finding it at start means the swap was cut short (a power cut, say).
#[derive(serde::Serialize, serde::Deserialize)]
struct Trial {
    from: String,
    to: String,
    snapshot: PathBuf,
    /// "trying" (the new version may be running) or "rolling_back".
    phase: String,
}

fn trial_path(cfg: &Config) -> PathBuf {
    cfg.install.join("update-trial.json")
}

fn write_trial(cfg: &Config, t: &Trial) -> Result<()> {
    crate::fsutil::write_atomic(&trial_path(cfg), serde_json::to_string(t)?.as_bytes())
}

fn read_trial(cfg: &Config) -> Option<Trial> {
    serde_json::from_str(&std::fs::read_to_string(trial_path(cfg)).ok()?).ok()
}

/// Waits for the new version; keeps it if healthy, otherwise restores the state snapshot and goes
/// back to the previous version (and never offers this one again).
fn verify_or_roll_back(
    cfg: &Config,
    paths: &Paths,
    trial: Trial,
    mut child: Child,
    note: &str,
) -> Result<(Child, String)> {
    if wait_healthy(&mut child, cfg.listen, &trial.to) {
        log(paths, &trial.from, &trial.to, "installed", note);
        refresh_root_exe(cfg, &trial.to);
        let _ = std::fs::remove_file(trial_path(cfg));
        return Ok((child, trial.to));
    }
    stop(child);
    roll_back(
        cfg,
        paths,
        trial,
        &format!("the new version wasn't healthy within a minute{note}"),
    )
}

/// Goes back to the version that was running before the update, with its data, and starts it.
fn roll_back(cfg: &Config, paths: &Paths, mut trial: Trial, why: &str) -> Result<(Child, String)> {
    trial.phase = "rolling_back".into();
    // Even if this can't be written, the rollback goes on; only an interruption needs it.
    let _ = write_trial(cfg, &trial);
    finish_rollback(cfg, paths, &trial, why)?;
    Ok((spawn(cfg, &trial.from)?, trial.from))
}

fn finish_rollback(cfg: &Config, paths: &Paths, trial: &Trial, why: &str) -> Result<()> {
    restore_state(paths, &trial.snapshot)?;
    write_ptr(&cfg.install.join("current"), &trial.from)?;
    mark_bad(paths, &trial.to);
    log(
        paths,
        &trial.from,
        &trial.to,
        "rolled_back",
        &format!("{why}; the previous version and its data were restored"),
    );
    let _ = std::fs::remove_file(trial_path(cfg));
    Ok(())
}

/// At start: finish a swap that was interrupted, before running anything else.
fn resume_trial(cfg: &Config, paths: &Paths, version: &str) -> Result<Option<(Child, String)>> {
    let Some(trial) = read_trial(cfg) else {
        return Ok(None);
    };
    let note = " (finished after an interruption)";
    tracing::warn!(
        "supervisor: the update {} -> {} was interrupted; finishing it",
        trial.from,
        trial.to
    );
    if trial.phase == "rolling_back" {
        finish_rollback(
            cfg,
            paths,
            &trial,
            &format!("the new version wasn't healthy within a minute{note}"),
        )?;
        return Ok(Some((spawn(cfg, &trial.from)?, trial.from.clone())));
    }
    if version != trial.to {
        // Cut off before the switch: the old version never stopped being current.
        let _ = std::fs::remove_file(trial_path(cfg));
        return Ok(None);
    }
    match spawn(cfg, &trial.to) {
        Ok(child) => verify_or_roll_back(cfg, paths, trial, child, note).map(Some),
        // It can't even start (antivirus, a damaged file): back to the old one, or every boot
        // would try it again and stop.
        Err(e) => roll_back(
            cfg,
            paths,
            trial,
            &format!("the new version couldn't start ({e:#}){note}"),
        )
        .map(Some),
    }
}

/// Swaps to `target`: snapshot state, start it, wait for health; otherwise roll back to `from`.
/// Returns the running child and its version.
fn do_update(cfg: &Config, paths: &Paths, from: &str, target: &str) -> Result<(Child, String)> {
    if !cfg
        .install
        .join("versions")
        .join(target)
        .join(exe_name())
        .is_file()
    {
        log(
            paths,
            from,
            target,
            "failed",
            "the new version's files are missing",
        );
        return Ok((spawn(cfg, from)?, from.to_string()));
    }
    // Until the new version runs, any failure leaves the old one running: the server has already
    // stopped for the update, and nothing else would start it again.
    let snap = match snapshot_state(paths, target) {
        Ok(s) => s,
        Err(e) => {
            log(
                paths,
                from,
                target,
                "failed",
                &format!("couldn't save the state first ({e:#}); staying on this version"),
            );
            return Ok((spawn(cfg, from)?, from.to_string()));
        }
    };
    let trial = Trial {
        from: from.into(),
        to: target.into(),
        snapshot: snap,
        phase: "trying".into(),
    };
    let switched = write_trial(cfg, &trial)
        .and_then(|()| write_ptr(&cfg.install.join("previous"), from))
        .and_then(|()| write_ptr(&cfg.install.join("current"), target));
    if let Err(e) = switched {
        let _ = write_ptr(&cfg.install.join("current"), from);
        let _ = std::fs::remove_file(trial_path(cfg));
        log(
            paths,
            from,
            target,
            "failed",
            &format!("couldn't switch versions ({e:#}); staying on this version"),
        );
        return Ok((spawn(cfg, from)?, from.to_string()));
    }
    match spawn(cfg, target) {
        Ok(child) => verify_or_roll_back(cfg, paths, trial, child, ""),
        Err(e) => roll_back(
            cfg,
            paths,
            trial,
            &format!("the new version couldn't start ({e:#})"),
        ),
    }
}

/// The tray icon program; it runs from the install folder, next to the supervisor.
pub const TRAY_EXE: &str = "cloudform-tray.exe";

/// Puts `src` at `dst` even while `dst` runs: the running file is renamed aside (`<name>.old`),
/// and the old program keeps running until it next starts. On failure `dst` is left as it was.
fn swap_in(src: &Path, dst: &Path) -> std::io::Result<()> {
    if dst.is_file() {
        let old = dst.with_extension("exe.old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(dst, &old)?;
        if let Err(e) = std::fs::copy(src, dst) {
            let _ = std::fs::rename(&old, dst);
            return Err(e);
        }
        return Ok(());
    }
    std::fs::copy(src, dst).map(|_| ())
}

/// The supervisor exe and the tray icon only change through this copy, after a healthy update:
/// each runs the new program from its next start (the service's, the next sign-in).
fn refresh_root_exe(cfg: &Config, version: &str) {
    for name in [exe_name(), TRAY_EXE] {
        let src = cfg.install.join("versions").join(version).join(name);
        let dst = cfg.install.join(name);
        if dst.is_file() && src.is_file() {
            let _ = swap_in(&src, &dst);
        }
    }
}

/// Runs until `stop_flag` is set. Restarts crashes with backoff; a version that keeps crashing
/// right after an update is rolled back.
pub fn run(cfg: Config, stop_flag: Arc<AtomicBool>) -> Result<()> {
    let paths = Paths::new(&cfg.data, None, Some(cfg.install.clone()));
    std::fs::create_dir_all(&cfg.data)?;
    let mut version = current_version(&cfg.install)?;
    // A swap cut short (power cut, crash): finish it first. Then a request that never started.
    let mut child = match resume_trial(&cfg, &paths, &version)? {
        Some((c, v)) => {
            version = v;
            c
        }
        None => match pending_request(&cfg) {
            Some(t) if t != version => {
                let (c, v) = do_update(&cfg, &paths, &version, &t)?;
                version = v;
                c
            }
            _ => spawn(&cfg, &version)?,
        },
    };
    let mut started = Instant::now();
    let mut crashes: Vec<Instant> = vec![];
    let mut updated_at: Option<Instant> = None;
    loop {
        if stop_flag.load(Ordering::SeqCst) {
            stop(child);
            return Ok(());
        }
        match child.try_wait()? {
            None => {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            Some(status) => {
                let code = status.code().unwrap_or(-1);
                if code == EXIT_UPDATE
                    && let Some(target) = pending_request(&cfg)
                {
                    let from = version.clone();
                    let (c, v) = do_update(&cfg, &paths, &from, &target)?;
                    updated_at = (v == target).then(Instant::now);
                    child = c;
                    version = v;
                    started = Instant::now();
                    crashes.clear();
                    continue;
                }
                if code == 0 && stop_flag.load(Ordering::SeqCst) {
                    return Ok(());
                }
                if code == EXIT_RESTART && !stop_flag.load(Ordering::SeqCst) {
                    tracing::info!("supervisor: restarting {version} as asked");
                    child = spawn(&cfg, &version)?;
                    started = Instant::now();
                    continue;
                }
                tracing::warn!("supervisor: {version} exited with {status}; restarting");
                crashes.retain(|t| t.elapsed() < CRASH_WINDOW);
                crashes.push(Instant::now());
                let just_updated = updated_at.is_some_and(|t| t.elapsed() < CRASH_WINDOW);
                if just_updated
                    && crashes.len() >= 3
                    && let Some(prev) = read_ptr(&cfg.install.join("previous"))
                {
                    mark_bad(&paths, &version);
                    write_ptr(&cfg.install.join("current"), &prev)?;
                    log(
                        &paths,
                        &version,
                        &prev,
                        "rolled_back",
                        "the new version kept crashing after the update",
                    );
                    version = prev;
                    updated_at = None;
                    crashes.clear();
                }
                let backoff = match crashes.len() {
                    0 | 1 => 1,
                    2 => 5,
                    _ => 30,
                };
                if started.elapsed() < Duration::from_secs(backoff) {
                    std::thread::sleep(Duration::from_secs(backoff));
                }
                if stop_flag.load(Ordering::SeqCst) {
                    return Ok(());
                }
                child = spawn(&cfg, &version)?;
                started = Instant::now();
            }
        }
    }
}

fn pending_request(cfg: &Config) -> Option<String> {
    let p = cfg.install.join("update-request.json");
    let s = std::fs::read_to_string(&p).ok()?;
    let _ = std::fs::remove_file(&p);
    serde_json::from_str::<serde_json::Value>(&s).ok()?["version"]
        .as_str()
        .map(str::to_string)
}

/// Lays out an install folder for the current exe: `<install>\cloudform.exe` (supervisor), the
/// tray icon program, and `<install>\versions\<version>\` with this exe and what came next to it
/// (tray program, APK, ffmpeg).
pub fn lay_out(install: &Path, version: &str) -> Result<()> {
    let me = std::env::current_exe()?;
    let vdir = install.join("versions").join(version);
    std::fs::create_dir_all(&vdir)?;
    let target = vdir.join(exe_name());
    if me != target {
        std::fs::copy(&me, &target).with_context(|| format!("copy to {}", target.display()))?;
    }
    if let Some(dir) = me.parent() {
        for extra in [TRAY_EXE, "cloudform.apk", "cloudform.apk.json"] {
            let p = dir.join(extra);
            if p.is_file() && p != vdir.join(extra) {
                std::fs::copy(&p, vdir.join(extra))?;
            }
        }
        // The release zip's ffmpeg folder (ffmpeg, ffprobe and their DLLs).
        let ff = dir.join("ffmpeg");
        if ff.is_dir() && ff != vdir.join("ffmpeg") {
            std::fs::create_dir_all(vdir.join("ffmpeg"))?;
            for e in std::fs::read_dir(&ff)?.flatten() {
                if e.path().is_file() {
                    std::fs::copy(e.path(), vdir.join("ffmpeg").join(e.file_name()))?;
                }
            }
        }
    }
    let root = install.join(exe_name());
    if me != root {
        swap_in(&me, &root).with_context(|| format!("copy to {}", root.display()))?;
    }
    let tray = vdir.join(TRAY_EXE);
    if tray.is_file() {
        swap_in(&tray, &install.join(TRAY_EXE))
            .context("put the tray icon program in place (close the icon and try again)")?;
    }
    write_ptr(&install.join("current"), version)?;
    Ok(())
}

pub fn ensure_not_running_twice(listen: SocketAddr) -> Result<()> {
    if TcpStream::connect_timeout(&listen_loopback(listen), Duration::from_millis(300)).is_ok() {
        bail!("something is already listening on {listen}; is CloudForm already running?");
    }
    Ok(())
}

fn listen_loopback(listen: SocketAddr) -> SocketAddr {
    if listen.ip().is_unspecified() {
        SocketAddr::new(std::net::Ipv4Addr::LOCALHOST.into(), listen.port())
    } else {
        listen
    }
}
