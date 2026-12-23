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

/// Does the version in this folder bring its own `file` (ffmpeg or ffprobe)? It finds that by itself.
pub fn ships(version_dir: &Path, file: &str) -> bool {
    version_dir.join("ffmpeg").join(file).is_file()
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
        let shipped = exe.parent().is_some_and(|d| ships(d, &file));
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

/// Copies the state database, to go back to if the update to `target` fails.
fn snapshot_state(paths: &Paths, target: &str) -> Result<PathBuf> {
    let dir = paths
        .data
        .join("update-snapshots")
        .join(format!("pre-{target}-{}", now_ms()));
    std::fs::create_dir_all(&dir)?;
    for f in db_files(&paths.state_db) {
        if f.is_file() {
            crate::fsutil::copy(&f, &dir.join(f.file_name().context("name")?))?;
        }
    }
    Ok(dir)
}

/// Keeps the newest four of the copies [`snapshot_state`] makes, by their time: by name,
/// "pre-0.1.100-..." comes before "pre-0.1.99-...". Supervisors up to 0.1.81 did go by name, and removed
/// the first of six right after making one: at 0.1.100, the one just made. Such a supervisor runs on
/// after an update until the service restarts, so the server leaves it no more than four to add to.
pub fn prune_state_copies(paths: &Paths) {
    let made = |p: &PathBuf| -> i64 {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.rsplit('-')
            .next()
            .and_then(|t| t.parse().ok())
            .unwrap_or(0)
    };
    let mut all: Vec<_> = std::fs::read_dir(paths.data.join("update-snapshots"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    all.sort_by_key(|p| std::cmp::Reverse(made(p)));
    for old in all.iter().skip(4) {
        let _ = std::fs::remove_dir_all(old);
    }
}

fn restore_state(paths: &Paths, snap: &Path) -> Result<()> {
    if !snap.is_dir() {
        // The data as the new version left it beats none at all.
        tracing::error!(
            "supervisor: {} is gone; the data stays as it is",
            snap.display()
        );
        return Ok(());
    }
    for f in db_files(&paths.state_db) {
        let _ = std::fs::remove_file(&f);
        let src = snap.join(f.file_name().context("name")?);
        if src.is_file() {
            crate::fsutil::copy(&src, &f)?;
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
        let _ = crate::fsutil::write_atomic(&paths.bad_versions(), bad.join("\n").as_bytes());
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

/// Removes the versions nothing needs any more: older than the `running` one, and not the one before
/// it, which a bad update goes back to. (A newer one is an update waiting for its hour.) Removes none
/// unless that one is there: `previous` names no other version after a first install or a rollback.
/// Returns what went.
pub fn remove_old_versions(install: &Path, running: &str) -> Vec<String> {
    let dir = install.join("versions");
    let current = read_ptr(&install.join("current"));
    let before = read_ptr(&install.join("previous"))
        .filter(|v| v != running && dir.join(v).join(exe_name()).is_file());
    let (true, Some(before), Ok(running)) = (
        current.as_deref() == Some(running),
        before,
        semver::Version::parse(running),
    ) else {
        return vec![];
    };
    let mut gone = vec![];
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let old = name != before
            && semver::Version::parse(&name).is_ok_and(|v| v < running)
            && e.file_type().is_ok_and(|t| t.is_dir());
        if !old {
            continue;
        }
        match std::fs::remove_dir_all(e.path()) {
            Ok(()) => gone.push(name),
            // Something still has a file of it open: the next round gets it.
            Err(e) => tracing::info!("version {name} can't be removed yet: {e}"),
        }
    }
    gone
}

/// Removes the ffmpeg and ffprobe next to the supervisor, which setups up to 0.1.82 copied from the PC's
/// own. Only a version that brings none is given those ([`spawn`]), so each goes once every version
/// there has its own, unless the server uses it all the same (`used`; a setting can name it).
/// Returns what went.
pub fn remove_spare_tools(install: &Path, used: &[Option<PathBuf>]) -> Vec<String> {
    let versions: Vec<_> = std::fs::read_dir(install.join("versions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(exe_name()).is_file())
        .collect();
    let mut gone = vec![];
    for tool in ["ffmpeg", "ffprobe"] {
        let file = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
        let spare = install.join(&file);
        let Ok(real) = spare.canonicalize() else {
            continue; // not there
        };
        let in_use = used
            .iter()
            .flatten()
            .any(|u| u.canonicalize().is_ok_and(|u| u == real));
        let all_have_it = !versions.is_empty() && versions.iter().all(|v| ships(v, &file));
        // (`spare`, not `real`: of a link only the link goes, never the PC's own program.)
        if all_have_it && !in_use && std::fs::remove_file(&spare).is_ok() {
            gone.push(file);
        }
    }
    gone
}

/// The tray icon program; it runs from the install folder, next to the supervisor.
pub const TRAY_EXE: &str = "cloudform-tray.exe";

/// Puts `src` at `dst` even while `dst` runs: a running program is renamed aside (`<name>.old`) and
/// keeps running until it next starts. On failure `dst` is left as it was. The new program is whole and
/// on the disk before it gets the name: Windows starts the service from there, so a power cut must
/// leave the old one or the new one.
fn swap_in(src: &Path, dst: &Path) -> std::io::Result<()> {
    let (new, old) = (dst.with_extension("exe.new"), dst.with_extension("exe.old"));
    let put = || {
        crate::fsutil::copy(src, &new)?;
        // In one step, unless it runs. After two updates without a restart it doesn't: what runs is the
        // program the first of them renamed aside.
        if std::fs::rename(&new, dst).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&old);
        std::fs::rename(dst, &old)?;
        std::fs::rename(&new, dst)
            // Something holds the new file (a virus scanner, say): a copy will do.
            .or_else(|_| crate::fsutil::copy(src, dst))
            .inspect_err(|_| {
                let _ = std::fs::rename(&old, dst);
            })
    };
    let done = put();
    let _ = std::fs::remove_file(&new);
    done
}

/// The supervisor exe and the tray icon only change through this copy, after a healthy update:
/// each runs the new program from its next start (the service's, the next sign-in).
fn refresh_root_exe(cfg: &Config, version: &str) {
    for name in [exe_name(), TRAY_EXE] {
        let src = cfg.install.join("versions").join(version).join(name);
        let dst = cfg.install.join(name);
        if dst.is_file()
            && src.is_file()
            && let Err(e) = swap_in(&src, &dst)
        {
            tracing::warn!("supervisor: {} stays as it was: {e}", dst.display());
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
        crate::fsutil::copy(&me, &target)
            .with_context(|| format!("copy to {}", target.display()))?;
    }
    if let Some(dir) = me.parent() {
        for extra in [TRAY_EXE, "cloudform.apk", "cloudform.apk.json"] {
            let p = dir.join(extra);
            if p.is_file() && p != vdir.join(extra) {
                crate::fsutil::copy(&p, &vdir.join(extra))?;
            }
        }
        // The release zip's ffmpeg folder (ffmpeg, ffprobe and their DLLs).
        let ff = dir.join("ffmpeg");
        if ff.is_dir() && ff != vdir.join("ffmpeg") {
            std::fs::create_dir_all(vdir.join("ffmpeg"))?;
            for e in std::fs::read_dir(&ff)?.flatten() {
                if e.path().is_file() {
                    crate::fsutil::copy(&e.path(), &vdir.join("ffmpeg").join(e.file_name()))?;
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
    // What ran until now is the one before it, as after an update.
    if let Some(before) = read_ptr(&install.join("current")).filter(|v| v != version) {
        write_ptr(&install.join("previous"), &before)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsutil::forced;

    /// An install folder with these versions, and the names in `current` and `previous`.
    fn install(versions: &[&str], current: &str, previous: &str) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        for v in versions {
            let d = t.path().join("versions").join(v);
            std::fs::create_dir_all(d.join("ffmpeg")).unwrap();
            std::fs::write(d.join(exe_name()), v).unwrap();
            std::fs::write(d.join("ffmpeg").join("ffmpeg.dll"), v).unwrap();
        }
        for (name, v) in [("current", current), ("previous", previous)] {
            if !v.is_empty() {
                write_ptr(&t.path().join(name), v).unwrap();
            }
        }
        t
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        all.sort();
        all
    }

    /// The running version and the one that ran before it stay (0.1.79 was downloaded but never ran), and so
    /// does whatever isn't an older version: an update that waits, one being unpacked, other files.
    #[test]
    fn the_last_two_versions_stay() {
        let all = [
            "0.1.9", "0.1.10", "0.1.27", "0.1.78", "0.1.79", "0.1.80", "0.1.81",
        ];
        let t = install(&all, "0.1.80", "0.1.78");
        let dir = t.path().join("versions");
        std::fs::create_dir_all(dir.join("0.1.82.staging")).unwrap();
        std::fs::create_dir_all(dir.join("notes")).unwrap();
        std::fs::write(dir.join("0.1.5"), b"a file").unwrap();
        let mut gone = remove_old_versions(t.path(), "0.1.80");
        gone.sort();
        assert_eq!(gone, ["0.1.10", "0.1.27", "0.1.79", "0.1.9"]);
        assert_eq!(
            names(&dir),
            [
                "0.1.5",
                "0.1.78",
                "0.1.80",
                "0.1.81",
                "0.1.82.staging",
                "notes"
            ]
        );
        assert!(remove_old_versions(t.path(), "0.1.80").is_empty());
        // The numbers count, not the letters: 0.1.100 is newer than 0.1.99.
        let t = install(&["0.1.98", "0.1.99", "0.1.100"], "0.1.100", "0.1.99");
        assert_eq!(remove_old_versions(t.path(), "0.1.100"), ["0.1.98"]);
        assert_eq!(names(&t.path().join("versions")), ["0.1.100", "0.1.99"]);
    }

    #[test]
    fn no_version_goes_without_one_to_go_back_to() {
        let all = ["0.1.1", "0.1.2", "0.1.3"];
        for (current, previous, why) in [
            ("0.1.3", "", "a first install"),
            ("0.1.3", "0.1.3", "just after a rollback"),
            ("0.1.3", "0.1.0", "the one before is missing"),
            ("0.1.2", "0.1.1", "another version is the current one"),
            ("", "0.1.2", "nothing says which is current"),
        ] {
            let t = install(&all, current, previous);
            assert!(remove_old_versions(t.path(), "0.1.3").is_empty(), "{why}");
            assert_eq!(names(&t.path().join("versions")), all, "{why}");
        }
        // Its folder is there, but not its program.
        let t = install(&all, "0.1.3", "0.1.2");
        std::fs::remove_file(t.path().join("versions/0.1.2").join(exe_name())).unwrap();
        assert!(remove_old_versions(t.path(), "0.1.3").is_empty());
    }

    /// Setups used to copy the PC's own ffmpeg next to the supervisor. Each program goes once nothing may
    /// need it, and the versions' own stay.
    #[test]
    fn spare_ffmpeg_copies_go_once_nothing_needs_them() {
        let [ffmpeg, ffprobe] =
            ["ffmpeg", "ffprobe"].map(|t| format!("{t}{}", std::env::consts::EXE_SUFFIX));
        let t = install(&["0.1.80", "0.1.82"], "0.1.82", "0.1.80");
        let spare = |f: &str| t.path().join(f);
        let own = |v: &str, f: &str| t.path().join("versions").join(v).join("ffmpeg").join(f);
        for f in [&ffmpeg, &ffprobe] {
            std::fs::write(spare(f), b"the PC's").unwrap();
            std::fs::write(own("0.1.82", f), b"its own").unwrap();
        }
        assert!(
            remove_spare_tools(t.path(), &[]).is_empty(),
            "the version to go back to has none"
        );
        std::fs::write(own("0.1.80", &ffmpeg), b"its own").unwrap();
        assert_eq!(remove_spare_tools(t.path(), &[]), [ffmpeg.as_str()]);
        assert!(!spare(&ffmpeg).exists() && spare(&ffprobe).is_file());

        std::fs::write(own("0.1.80", &ffprobe), b"its own").unwrap();
        let set = [None, Some(spare(&ffprobe))];
        assert!(
            remove_spare_tools(t.path(), &set).is_empty(),
            "a setting names it"
        );
        let usual = [Some(own("0.1.82", &ffmpeg)), Some(own("0.1.82", &ffprobe))];
        assert_eq!(remove_spare_tools(t.path(), &usual), [ffprobe.as_str()]);
        assert!(!spare(&ffprobe).exists());
        for (v, f) in [
            ("0.1.80", &ffmpeg),
            ("0.1.80", &ffprobe),
            ("0.1.82", &ffmpeg),
            ("0.1.82", &ffprobe),
        ] {
            assert!(own(v, f).is_file(), "{v} keeps its {f}");
        }

        // Of a link only the link goes (making one takes a right not every account has).
        #[cfg(windows)]
        {
            let real = t.path().join("the PC's.exe");
            std::fs::write(&real, b"the PC's").unwrap();
            if std::os::windows::fs::symlink_file(&real, spare(&ffmpeg)).is_ok() {
                assert_eq!(remove_spare_tools(t.path(), &usual), [ffmpeg.as_str()]);
                assert!(!spare(&ffmpeg).exists() && real.is_file());
            }
        }

        // No version to ask: nothing says they aren't needed.
        let empty = tempfile::tempdir().unwrap();
        std::fs::write(empty.path().join(&ffmpeg), b"the PC's").unwrap();
        assert!(remove_spare_tools(empty.path(), &[]).is_empty());
    }

    /// Data as it was when an update to `target` starts, with the copies earlier updates made.
    fn data(copies: &[&str]) -> (tempfile::TempDir, Paths) {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::new(t.path(), None, None);
        std::fs::create_dir_all(paths.state_db.parent().unwrap()).unwrap();
        std::fs::write(&paths.state_db, b"accounts").unwrap();
        for c in copies {
            std::fs::create_dir_all(t.path().join("update-snapshots").join(c)).unwrap();
        }
        (t, paths)
    }

    /// "pre-0.1.100" sorts before "pre-0.1.99": the copy just made must never be the one that goes, or a
    /// rollback has nothing to put back.
    #[test]
    fn the_copy_made_for_an_update_is_there_to_go_back_to() {
        let copies = [
            "pre-0.1.95-1000",
            "pre-0.1.96-2000",
            "pre-0.1.97-3000",
            "pre-0.1.98-4000",
            "pre-0.1.99-5000",
        ];
        let (t, paths) = data(&copies);
        let copy = snapshot_state(&paths, "0.1.100").unwrap();
        assert!(forced(&copy.join(paths.state_db.file_name().unwrap())));
        std::fs::write(&paths.state_db, b"changed by 0.1.100").unwrap();
        prune_state_copies(&paths);
        restore_state(&paths, &copy).unwrap();
        assert_eq!(std::fs::read(&paths.state_db).unwrap(), b"accounts");
        assert!(forced(&paths.state_db));
        let left = names(&t.path().join("update-snapshots"));
        assert_eq!(left.len(), 4, "{left:?}");
        assert!(left.contains(&"pre-0.1.97-3000".into()), "{left:?}");
        assert!(!left.contains(&"pre-0.1.96-2000".into()), "{left:?}");
    }

    /// The program Windows starts: whole and on the disk before it gets the name, so a power cut leaves
    /// the old one or the new one.
    #[test]
    fn a_new_program_is_on_the_disk_before_it_takes_its_place() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("new"), t.path().join("cloudform.exe"));
        std::fs::write(&src, b"0.1.85").unwrap();
        for before in [None, Some(b"0.1.84")] {
            let _ = std::fs::remove_file(&dst);
            if let Some(b) = before {
                std::fs::write(&dst, b).unwrap();
            }
            swap_in(&src, &dst).unwrap();
            assert_eq!(std::fs::read(&dst).unwrap(), b"0.1.85");
            assert!(forced(&dst.with_extension("exe.new")));
            assert!(!dst.with_extension("exe.new").exists());
        }
        // Nothing to put there: the old one stays, and nothing is left behind.
        assert!(swap_in(&t.path().join("missing"), &dst).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"0.1.85");
        assert!(!dst.with_extension("exe.new").exists());
    }

    /// Two updates without a restart in between: the program that runs was renamed aside by the first,
    /// and is still in use at the second.
    #[cfg(windows)]
    #[test]
    fn a_second_update_in_a_row_replaces_the_program_too() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("new"), t.path().join("cloudform.exe"));
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        std::fs::copy(windows.join("System32").join("PING.EXE"), &dst).unwrap();
        let mut runs = Command::new(&dst)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let swapped = ["0.1.85", "0.1.86"].map(|v| {
            std::fs::write(&src, v).unwrap();
            let r = swap_in(&src, &dst);
            (r.is_ok(), std::fs::read_to_string(&dst).unwrap_or_default())
        });
        let running = runs.try_wait().unwrap().is_none();
        let _ = runs.kill();
        let _ = runs.wait();
        assert!(running, "the first program ended too early for this test");
        assert_eq!(swapped[0], (true, "0.1.85".into()));
        assert_eq!(swapped[1], (true, "0.1.86".into()));
    }

    #[test]
    fn a_rollback_without_its_copy_keeps_the_data() {
        let (t, paths) = data(&[]);
        restore_state(&paths, &t.path().join("update-snapshots/pre-0.1.100-6000")).unwrap();
        assert_eq!(std::fs::read(&paths.state_db).unwrap(), b"accounts");
    }
}
