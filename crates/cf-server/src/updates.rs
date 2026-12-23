//! Seamless signed updates. Releases carry `manifest.json` + `manifest.json.sig` (Ed25519 over the
//! manifest bytes); every asset is listed there with its BLAKE3. The public key is built in.
//! Download and verify happen here; the swap, health check and rollback belong to the supervisor.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use axum::extract::State;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine;
use cf_proto::*;
use serde::Deserialize;

use crate::app::{App, EXIT_UPDATE, VERSION, kv_get, kv_set};
use crate::auth::{Admin, Caller, Device};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::supervisor;

/// Hex Ed25519 public key that signs releases. Only manifests signed by it are installed.
pub const RELEASE_KEY: &str = include_str!("../release-key.pub");

#[derive(Default)]
struct Inner {
    state: Option<UpdateState>,
    latest: Option<ReleaseInfo>,
    last_check: Option<i64>,
    last_error: Option<String>,
    ready: Option<String>,
    /// When the private-repo token expires (GitHub reports it on every authenticated call).
    token_expires: Option<i64>,
}

pub struct Updater {
    inner: Mutex<Inner>,
    busy: tokio::sync::Mutex<()>,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            busy: tokio::sync::Mutex::new(()),
        }
    }
    fn set(&self, f: impl FnOnce(&mut Inner)) {
        f(&mut self.inner.lock().unwrap_or_else(|p| p.into_inner()))
    }
    pub fn ready_version(&self) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .ready
            .clone()
    }
    pub fn token_expires(&self) -> Option<i64> {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .token_expires
    }
    pub fn failed(&self) -> Option<String> {
        let g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        (g.state == Some(UpdateState::Failed)).then(|| g.last_error.clone().unwrap_or_default())
    }
}

impl Default for Updater {
    fn default() -> Self {
        Self::new()
    }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/updates", get(status))
        .route("/admin/updates/check", post(check))
        .route("/admin/updates/install", post(install))
        .route("/admin/updates/token", put(set_token))
        .route("/device/server-update", get(phone_status))
        .route("/device/server-update/check", post(phone_check))
        .route("/device/server-update/install", post(phone_install))
}

/// An admin's paired phone, which may update CloudForm on the PC from anywhere: only a signed
/// release installs, and a bad one rolls itself back.
fn admin_phone(c: &Caller) -> ApiResult<()> {
    if c.user.is_admin {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "Only an admin can update CloudForm on the PC.",
        ))
    }
}

async fn phone_status(
    State(app): State<Arc<App>>,
    Device(c): Device,
) -> ApiResult<Json<UpdateStatus>> {
    admin_phone(&c)?;
    Ok(Json(status_of(&app).await))
}

async fn phone_check(
    State(app): State<Arc<App>>,
    Device(c): Device,
) -> ApiResult<Json<UpdateStatus>> {
    admin_phone(&c)?;
    if let Err(e) = check_now(&app).await {
        tracing::warn!("update check: {e:#}");
    }
    Ok(Json(status_of(&app).await))
}

async fn phone_install(
    State(app): State<Arc<App>>,
    Device(c): Device,
) -> ApiResult<Json<UpdateStatus>> {
    admin_phone(&c)?;
    install_for(&app, &c).await
}

pub async fn status_of(app: &App) -> UpdateStatus {
    let token_set = token(app).await.is_some();
    let g = app.updater.inner.lock().unwrap_or_else(|p| p.into_inner());
    UpdateStatus {
        current: VERSION.into(),
        state: g.state.unwrap_or(UpdateState::Idle),
        latest: g.latest.clone(),
        last_check: g.last_check,
        last_error: g.last_error.clone(),
        supervised: app.supervised,
        history: history(app),
        token_set,
        token_expires_at: g.token_expires.filter(|_| token_set),
    }
}

async fn status(State(app): State<Arc<App>>, Admin(_c): Admin) -> Json<UpdateStatus> {
    Json(status_of(&app).await)
}

async fn check(State(app): State<Arc<App>>, Admin(_c): Admin) -> ApiResult<Json<UpdateStatus>> {
    if let Err(e) = check_now(&app).await {
        tracing::warn!("update check: {e:#}");
    }
    Ok(Json(status_of(&app).await))
}

async fn install(State(app): State<Arc<App>>, Admin(c): Admin) -> ApiResult<Json<UpdateStatus>> {
    install_for(&app, &c).await
}

async fn install_for(app: &Arc<App>, c: &Caller) -> ApiResult<Json<UpdateStatus>> {
    let app = app.clone();
    if app.updater.ready_version().is_none() {
        check_now(&app)
            .await
            .map_err(|e| AppError::bad(format!("No update is ready: {e:#}")))?;
    }
    if app.updater.ready_version().is_none() {
        return Err(AppError::bad("You're on the newest version."));
    }
    app.audit(
        Some(c.user.id),
        c.client.ip,
        "update_install",
        format!(
            "{}{}",
            app.updater.ready_version().unwrap_or_default(),
            if c.is_device() { " (from a phone)" } else { "" }
        ),
    )
    .await;
    install_now(&app).map_err(|e| AppError::bad(format!("{e:#}")))?;
    Ok(Json(status_of(&app).await))
}

#[derive(Deserialize)]
struct TokenBody {
    token: String,
}

/// Read-only GitHub token for a private release repo, encrypted for this machine (DPAPI).
async fn set_token(
    State(app): State<Arc<App>>,
    Admin(c): Admin,
    Json(b): Json<TokenBody>,
) -> ApiResult<Json<UpdateStatus>> {
    let t = b.token.trim().to_string();
    let stored = if t.is_empty() {
        None
    } else {
        Some(hex::encode(crate::fsutil::protect(t.as_bytes())?))
    };
    app.state
        .write(move |db| {
            match stored {
                Some(s) => kv_set(db, "github_token", &s)?,
                None => {
                    db.execute("DELETE FROM kv WHERE key = 'github_token'", [])?;
                }
            }
            Ok(())
        })
        .await?;
    app.updater.set(|g| g.token_expires = None);
    app.audit(
        Some(c.user.id),
        c.client.ip,
        "update_token_set",
        if t.is_empty() { "cleared" } else { "set" },
    )
    .await;
    Ok(Json(status_of(&app).await))
}

async fn token(app: &App) -> Option<String> {
    let hexs = app
        .state
        .read(|c| kv_get(c, "github_token"))
        .await
        .ok()
        .flatten()?;
    let bytes = crate::fsutil::unprotect(&hex::decode(hexs).ok()?).ok()?;
    String::from_utf8(bytes).ok()
}

fn history(app: &App) -> Vec<UpdateEvent> {
    let Ok(s) = std::fs::read_to_string(app.paths.update_log()) else {
        return vec![];
    };
    let mut v: Vec<UpdateEvent> = s
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    v.reverse();
    v.truncate(20);
    v
}

pub fn append_history(log: &Path, ev: &UpdateEvent) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        let _ = writeln!(f, "{}", serde_json::to_string(ev).unwrap_or_default());
    }
}

pub fn bad_versions(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Verifies `sig_b64` over `manifest` with the hex public key and parses the manifest.
pub fn verify_manifest(
    manifest: &[u8],
    sig_b64: &str,
    pubkey_hex: &str,
) -> Result<ReleaseManifest> {
    let key_bytes: [u8; 32] = hex::decode(pubkey_hex.trim())
        .context("release key")?
        .try_into()
        .map_err(|_| anyhow::anyhow!("release key must be 32 bytes"))?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key_bytes)?;
    let sig = base64::engine::general_purpose::STANDARD
        .decode(sig_b64.trim())
        .context("signature encoding")?;
    let sig = ed25519_dalek::Signature::from_slice(&sig)?;
    key.verify_strict(manifest, &sig)
        .context("release signature doesn't match the built-in key")?;
    Ok(serde_json::from_slice(manifest)?)
}

#[derive(Deserialize, Debug, Clone)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize, Debug, Clone)]
struct GhAsset {
    name: String,
    /// API URL (works with a token for private repos).
    url: String,
    browser_download_url: String,
}

fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(format!("CloudForm/{VERSION}"))
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("http client")
    })
}

fn feed_url(s: &UpdateSettings) -> String {
    s.feed_url
        .clone()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| {
            format!(
                "https://api.github.com/repos/{}/releases?per_page=20",
                s.github_repo
            )
        })
}

async fn get_bytes(app: &App, a: &GhAsset, from_github: bool) -> Result<Vec<u8>> {
    let mut rb = if from_github {
        http()
            .get(&a.url)
            .header("accept", "application/octet-stream")
    } else {
        http().get(&a.browser_download_url)
    };
    if from_github && let Some(t) = token(app).await {
        rb = rb.bearer_auth(t);
    }
    let r = rb
        .timeout(std::time::Duration::from_secs(1800))
        .send()
        .await?
        .error_for_status()?;
    Ok(r.bytes().await?.to_vec())
}

/// `GitHub-Authentication-Token-Expiration: 2027-01-31 12:00:00 UTC` (sent for tokens that expire).
fn token_expiry(h: &reqwest::header::HeaderMap) -> Option<i64> {
    let v = h
        .get("github-authentication-token-expiration")?
        .to_str()
        .ok()?;
    let t = chrono::NaiveDateTime::parse_from_str(v.get(..19)?, "%Y-%m-%d %H:%M:%S").ok()?;
    Some(t.and_utc().timestamp_millis())
}

/// Where downloaded versions go: next to the supervisor when supervised, else under the data dir.
fn versions_dir(app: &App) -> PathBuf {
    match &app.paths.install {
        Some(i) => i.join("versions"),
        None => app.paths.data.join("updates").join("versions"),
    }
}

/// Checks the feed; downloads and verifies a newer release so it's ready to install.
pub async fn check_now(app: &Arc<App>) -> Result<()> {
    let _busy = app.updater.busy.lock().await;
    app.updater.set(|g| g.state = Some(UpdateState::Checking));
    let r = check_inner(app).await;
    app.updater.set(|g| {
        g.last_check = Some(now_ms());
        match &r {
            Ok(()) => {
                g.last_error = None;
                g.state = Some(if g.ready.is_some() {
                    UpdateState::Ready
                } else {
                    UpdateState::Idle
                });
            }
            Err(e) => {
                g.last_error = Some(format!("{e:#}"));
                g.state = Some(UpdateState::Failed);
            }
        }
    });
    match &r {
        Ok(()) => app.resolve_alert("update-failed").await,
        Err(e) => {
            app.raise_alert(
                "update-failed",
                None,
                Level::Warn,
                "Update check failed",
                &format!("{e:#}"),
            )
            .await
        }
    }
    r
}

async fn check_inner(app: &Arc<App>) -> Result<()> {
    let s = app.settings().updates;
    let url = feed_url(&s);
    let from_github = s.feed_url.as_deref().is_none_or(|u| u.trim().is_empty());
    let mut rb = http()
        .get(&url)
        .header("accept", "application/vnd.github+json");
    if from_github && let Some(t) = token(app).await {
        rb = rb.bearer_auth(t);
    }
    let resp = rb
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await?
        .error_for_status()?;
    let expires = token_expiry(resp.headers());
    app.updater.set(|g| g.token_expires = expires);
    let releases: Vec<GhRelease> = resp.json().await?;
    let current = semver::Version::parse(VERSION)?;
    let bad = bad_versions(&app.paths.bad_versions());
    let best = releases
        .into_iter()
        .filter(|r| !r.draft && (s.beta || !r.prerelease))
        .filter_map(|r| {
            semver::Version::parse(r.tag_name.trim_start_matches('v'))
                .ok()
                .map(|v| (v, r))
        })
        .filter(|(v, _)| *v > current && !bad.contains(&v.to_string()))
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((version, rel)) = best else {
        app.updater.set(|g| {
            g.latest = None;
            g.ready = None;
        });
        return Ok(());
    };
    let vs = version.to_string();
    let find = |n: &str| rel.assets.iter().find(|a| a.name == n).cloned();
    let (Some(m), Some(sig)) = (find("manifest.json"), find("manifest.json.sig")) else {
        bail!("release {vs} has no signed manifest");
    };
    let manifest_bytes = get_bytes(app, &m, from_github).await?;
    let sig_text = String::from_utf8(get_bytes(app, &sig, from_github).await?)?;
    let manifest = verify_manifest(&manifest_bytes, &sig_text, RELEASE_KEY)?;
    if semver::Version::parse(manifest.version.trim_start_matches('v'))? != version {
        bail!(
            "manifest version {} doesn't match release {vs}",
            manifest.version
        );
    }
    app.updater.set(|g| {
        g.latest = Some(ReleaseInfo {
            version: vs.clone(),
            notes: manifest.notes.clone(),
            released_at: manifest.released_at,
        })
    });
    let dest = versions_dir(app).join(&vs);
    if dest.join(exe_name()).is_file() {
        app.updater.set(|g| g.ready = Some(vs.clone()));
        return Ok(());
    }
    let asset = manifest
        .assets
        .iter()
        .find(|a| a.kind == "server-windows-x64")
        .context("no Windows server in this release")?;
    let gh =
        find(&asset.name).with_context(|| format!("asset {} missing from release", asset.name))?;
    app.updater
        .set(|g| g.state = Some(UpdateState::Downloading));
    let zip_bytes = get_bytes(app, &gh, from_github).await?;
    if zip_bytes.len() as u64 != asset.size
        || blake3::hash(&zip_bytes).to_hex().as_str() != asset.blake3.to_ascii_lowercase()
    {
        bail!(
            "download of {} doesn't match the signed manifest",
            asset.name
        );
    }
    let staging = versions_dir(app).join(format!("{vs}.staging"));
    let dest2 = dest.clone();
    let manifest_json = manifest_bytes.clone();
    let android = manifest.android.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        if staging.exists() {
            std::fs::remove_dir_all(&staging)?;
        }
        std::fs::create_dir_all(&staging)?;
        extract_zip(&zip_bytes, &staging)?;
        if !staging.join(exe_name()).is_file() {
            bail!("release zip has no {}", exe_name());
        }
        crate::fsutil::write(&staging.join("manifest.json"), &manifest_json)?;
        if let (Some(a), true) = (android, staging.join("cloudform.apk").is_file()) {
            let meta = serde_json::json!({ "version_code": a.version_code, "version_name": a.version_name, "notes": "" });
            crate::fsutil::write(
                &staging.join("cloudform.apk.json"),
                meta.to_string().as_bytes(),
            )?;
        }
        if dest2.exists() {
            std::fs::remove_dir_all(&dest2)?;
        }
        std::fs::rename(&staging, &dest2)?;
        Ok(())
    })
    .await??;
    tracing::info!("update {vs} downloaded and verified");
    app.updater.set(|g| g.ready = Some(vs));
    Ok(())
}

pub fn exe_name() -> &'static str {
    if cfg!(windows) {
        "cloudform.exe"
    } else {
        "cloudform"
    }
}

fn extract_zip(bytes: &[u8], dest: &Path) -> Result<()> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(rel) = f.enclosed_name() else {
            bail!("unsafe path in release zip")
        };
        let out = dest.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut buf = vec![];
        f.read_to_end(&mut buf)?;
        crate::fsutil::write(&out, &buf)?;
    }
    Ok(())
}

/// Hands the downloaded version to the supervisor: write the request and exit with code 42.
pub fn install_now(app: &App) -> Result<()> {
    let Some(v) = app.updater.ready_version() else {
        bail!("no update is ready")
    };
    let Some(install) = &app.paths.install else {
        bail!(
            "CloudForm isn't running as the service, so it can't swap versions itself. The new version is in {}.",
            versions_dir(app).display()
        )
    };
    if !app.supervised {
        bail!("not supervised");
    }
    let req = serde_json::json!({ "version": v, "from": VERSION, "at": now_ms() });
    crate::fsutil::write_atomic(
        &install.join("update-request.json"),
        req.to_string().as_bytes(),
    )?;
    app.updater.set(|g| g.state = Some(UpdateState::Installing));
    tracing::info!("handing over to the supervisor to install {v}");
    app.request_exit(EXIT_UPDATE);
    Ok(())
}

/// Installs a ready update at the quiet hour, when no upload has run for 10 minutes.
pub async fn maybe_install_quietly(app: &Arc<App>) {
    let s = app.settings().updates;
    if !s.auto_install || !app.supervised || app.updater.ready_version().is_none() {
        return;
    }
    let hour = chrono::Timelike::hour(&chrono::Local::now()) as u8;
    let idle = now_ms()
        - app
            .last_upload_at
            .load(std::sync::atomic::Ordering::Relaxed)
        > 10 * 60_000;
    if hour == s.quiet_hour
        && idle
        && let Err(e) = install_now(app)
    {
        tracing::warn!("quiet-hour install: {e:#}");
    }
}

/// Clears out what past setups and updates left: versions nothing goes back to any more, an ffmpeg no
/// version needs, and old copies of the state. Runs from a minute after the start on, when the supervisor
/// has made up its mind about a new version.
pub fn clean_up(app: &App) {
    let (true, Some(install)) = (app.supervised, &app.paths.install) else {
        return;
    };
    let gone = supervisor::remove_old_versions(install, VERSION);
    if !gone.is_empty() {
        tracing::info!("removed old versions: {}", gone.join(", "));
    }
    let tools = cf_media::Tools::discover();
    let gone = supervisor::remove_spare_tools(install, &[tools.ffmpeg, tools.ffprobe]);
    if !gone.is_empty() {
        tracing::info!("removed unused copies: {}", gone.join(", "));
    }
    supervisor::prune_state_copies(&app.paths);
}

// ---------------------------------------------------------------------------
// The Android build this server carries
// ---------------------------------------------------------------------------

/// APK path -> (mtime, size, blake3), so the hash is computed once per file.
type ApkHashes = Mutex<Option<HashMap<PathBuf, (i64, u64, String)>>>;

#[derive(Deserialize)]
struct ApkMeta {
    version_code: i64,
    version_name: String,
    #[serde(default)]
    notes: String,
}

/// The APK to hand to phones: `<data>/app/cloudform.apk` (manual override) or the one shipped
/// next to this exe in its version folder, each with a `cloudform.apk.json` sidecar.
pub fn app_release(app: &App) -> Option<(PathBuf, AppRelease)> {
    let mut candidates = vec![app.paths.data.join("app").join("cloudform.apk")];
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        candidates.push(dir.join("cloudform.apk"));
    }
    for apk in candidates {
        let Ok(md) = std::fs::metadata(&apk) else {
            continue;
        };
        let Ok(meta) = std::fs::read_to_string(apk.with_extension("apk.json")) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<ApkMeta>(&meta) else {
            continue;
        };
        let mtime = crate::fsutil::mtime_ms(&md);
        static HASHES: ApkHashes = Mutex::new(None);
        let cached = HASHES
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_or_insert_with(HashMap::new)
            .get(&apk)
            .filter(|(m, s, _)| *m == mtime && *s == md.len())
            .map(|x| x.2.clone());
        let hash = match cached {
            Some(h) => h,
            None => {
                let h = crate::fsutil::hash_file(&apk).ok()?;
                HASHES
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get_or_insert_with(HashMap::new)
                    .insert(apk.clone(), (mtime, md.len(), h.clone()));
                h
            }
        };
        let url = format!("/app/cloudform-{}.apk", meta.version_name);
        return Some((
            apk,
            AppRelease {
                version_code: meta.version_code,
                version_name: meta.version_name,
                size: md.len(),
                blake3: hash,
                url,
                notes: meta.notes,
            },
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer;

    #[test]
    fn reads_token_expiry_header() {
        let mut h = reqwest::header::HeaderMap::new();
        assert_eq!(token_expiry(&h), None);
        h.insert(
            "github-authentication-token-expiration",
            "2027-01-31 12:00:00 UTC".parse().unwrap(),
        );
        assert_eq!(token_expiry(&h), Some(1_801_396_800_000));
    }

    /// A version counts as ready once its folder has its name. After a power cut it would still count,
    /// with zeros in any file that was only in memory.
    #[test]
    fn a_downloaded_version_is_on_the_disk() {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        let opts = zip::write::SimpleFileOptions::default();
        for f in ["cloudform.exe", "ffmpeg/ffmpeg.dll"] {
            z.start_file(f, opts).unwrap();
            std::io::Write::write_all(&mut z, f.as_bytes()).unwrap();
        }
        let zip = z.finish().unwrap().into_inner();
        let t = tempfile::tempdir().unwrap();
        extract_zip(&zip, t.path()).unwrap();
        for f in ["cloudform.exe", "ffmpeg/ffmpeg.dll"] {
            let out = t.path().join(f);
            assert_eq!(std::fs::read(&out).unwrap(), f.as_bytes());
            assert!(crate::fsutil::forced(&out), "{f}");
        }
    }

    #[test]
    fn manifest_signature_is_enforced() {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[5u8; 32]);
        let pk = hex::encode(sk.verifying_key().as_bytes());
        let m = serde_json::to_vec(&serde_json::json!({
            "version": "9.9.9", "released_at": 1, "notes": "n", "assets": [], "android": null
        }))
        .unwrap();
        let sig = base64::engine::general_purpose::STANDARD.encode(sk.sign(&m).to_bytes());
        assert_eq!(verify_manifest(&m, &sig, &pk).unwrap().version, "9.9.9");
        let mut tampered = m.clone();
        tampered[5] ^= 1;
        assert!(verify_manifest(&tampered, &sig, &pk).is_err());
        let other = hex::encode(
            ed25519_dalek::SigningKey::from_bytes(&[6u8; 32])
                .verifying_key()
                .as_bytes(),
        );
        assert!(verify_manifest(&m, &sig, &other).is_err());
    }
}
