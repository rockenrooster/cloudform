//! Shared server state.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use anyhow::{Context, Result};
use cf_proto::{Level, Settings};
use rand::RngCore;
use rusqlite::{OptionalExtension, params};
use tokio_util::sync::CancellationToken;

use crate::db::{Db, now_ms};
use crate::schema;

/// The release version: `CLOUDFORM_VERSION` at build time (CI sets it from the tag), else the crate's.
pub const VERSION: &str = match option_env!("CLOUDFORM_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};
/// The oldest Android build this server still accepts (the previous release keeps working).
pub const MIN_APP_VERSION_CODE: i64 = 100;
/// Exit code that asks the supervisor to swap to the downloaded version.
pub const EXIT_UPDATE: i32 = 42;
/// Exit code asking the supervisor to start the same version again right away (settings that
/// apply on restart).
pub const EXIT_RESTART: i32 = 43;

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub state_db: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    pub default_snapshots: PathBuf,
    /// Supervisor install dir (`versions\`, `current`), when supervised.
    pub install: Option<PathBuf>,
}

impl Paths {
    pub fn new(data: &Path, cache: Option<&Path>, install: Option<PathBuf>) -> Self {
        let cache = cache
            .map(Path::to_path_buf)
            .unwrap_or_else(|| data.join("cache"));
        Self {
            data: data.to_path_buf(),
            state_db: data.join("state").join("cloudform.db"),
            logs: data.join("logs"),
            default_snapshots: data.join("snapshots"),
            install,
            cache,
        }
    }
    pub fn cache_db(&self) -> PathBuf {
        self.cache.join("metadata.db")
    }
    pub fn thumbs(&self) -> PathBuf {
        self.cache.join("thumbs")
    }
    pub fn previews(&self) -> PathBuf {
        self.cache.join("previews")
    }
    pub fn update_log(&self) -> PathBuf {
        self.data.join("updates.jsonl")
    }
    pub fn bad_versions(&self) -> PathBuf {
        self.data.join("bad-versions.txt")
    }
}

pub struct PendingMfa {
    pub user_id: i64,
    pub device: Option<cf_proto::DeviceHello>,
    pub created_at: i64,
    pub attempts: u32,
    pub webauthn_challenge: Option<Vec<u8>>,
}

/// Photos an account asked for as one zip, until it's fetched (`library_api::zip`).
pub struct PendingZip {
    pub user_id: i64,
    pub uids: Vec<cf_proto::Uid>,
    pub name: Option<String>,
    pub created_at: i64,
}

pub struct App {
    pub paths: Paths,
    pub state: Arc<Db>,
    pub cache: Arc<Db>,
    pub settings: RwLock<Settings>,
    pub server_id: String,
    /// Key for signing share-unlock cookies.
    pub secret: [u8; 32],
    pub supervised: bool,
    /// Address the server listens on (decides whether a home-network address can be offered).
    pub listen: std::net::SocketAddr,
    pub limiter: crate::auth::Limiter,
    pub pending_mfa: Mutex<HashMap<String, PendingMfa>>,
    /// Authenticator-app secrets waiting for their first code: user -> (hex secret, started at).
    pub pending_totp: Mutex<HashMap<i64, (String, i64)>>,
    pub passkey_challenges: Mutex<HashMap<i64, (Vec<u8>, i64)>>,
    pub pending_zips: Mutex<HashMap<String, PendingZip>>,
    pub media: crate::media::Media,
    pub scanner: crate::scanner::Scanner,
    pub music: crate::music::Music,
    pub updater: crate::updates::Updater,
    /// Monotonic change counter for the metadata cache (phone listing sync).
    pub seq: AtomicI64,
    pub cache_id: String,
    /// Last request that carried forwarding headers from an untrusted peer.
    pub untrusted_proxy: Mutex<Option<(IpAddr, i64)>>,
    /// Woken whenever settings are saved.
    pub settings_changed: tokio::sync::Notify,
    pub tls: Mutex<crate::tls::TlsStatus>,
    pub last_upload_at: AtomicI64,
    pub shutdown: CancellationToken,
    pub exit_code: AtomicI32,
}

pub struct AppConfig {
    pub data_dir: PathBuf,
    pub cache_dir: Option<PathBuf>,
    pub install_dir: Option<PathBuf>,
    pub supervised: bool,
    pub listen: std::net::SocketAddr,
    pub worker_program: PathBuf,
}

impl App {
    pub async fn open(cfg: AppConfig) -> Result<Arc<App>> {
        let data_dir = std::path::absolute(&cfg.data_dir)?;
        let cache_dir = cfg
            .cache_dir
            .as_deref()
            .map(std::path::absolute)
            .transpose()?;
        let mut paths = Paths::new(&data_dir, cache_dir.as_deref(), cfg.install_dir.clone());
        let state = Db::open(&paths.state_db, schema::STATE, 3, true, None)?;
        let state_path = paths.state_db.clone();
        let settings = state.read_blocking(load_settings)?;
        if cache_dir.is_none()
            && let Some(dir) = settings
                .thumbs
                .cache_dir
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
        {
            paths = Paths::new(&data_dir, Some(Path::new(dir)), cfg.install_dir.clone());
        }
        let cache = open_cache(&paths, &state_path)?;

        let (server_id, secret) = state.write_blocking(|c| {
            let id = kv_get(c, "server_id")?.unwrap_or_else(|| random_hex(16));
            kv_set(c, "server_id", &id)?;
            let secret = match kv_get(c, "secret")? {
                Some(s) => hex::decode(s)?,
                None => {
                    let mut b = vec![0u8; 32];
                    rand::thread_rng().fill_bytes(&mut b);
                    kv_set(c, "secret", &hex::encode(&b))?;
                    b
                }
            };
            Ok((id, secret))
        })?;
        let mut sec = [0u8; 32];
        sec.copy_from_slice(&secret);

        let (cache_id, seq, music_seq) = cache.write_blocking(|c| {
            let id = match c.query_row("SELECT value FROM meta WHERE key='cache_id'", [], |r| r.get::<_, String>(0)).optional()? {
                Some(v) => v,
                None => {
                    let v = random_hex(8);
                    c.execute("INSERT INTO meta(key, value) VALUES ('cache_id', ?1)", [&v])?;
                    v
                }
            };
            let seq: i64 = c.query_row(
                "SELECT MAX(COALESCE((SELECT MAX(seq) FROM items), 0), COALESCE((SELECT MAX(seq) FROM tombstones), 0))",
                [],
                |r| r.get(0),
            )?;
            let music_seq: i64 =
                c.query_row("SELECT COALESCE(MAX(seq), 0) FROM music", [], |r| r.get(0))?;
            Ok((id, seq, music_seq))
        })?;

        let media = crate::media::Media::new(&paths, cfg.worker_program.clone());
        let app = Arc::new(App {
            scanner: crate::scanner::Scanner::new(),
            music: crate::music::Music::new(music_seq),
            updater: crate::updates::Updater::new(),
            media,
            paths,
            state,
            cache,
            settings: RwLock::new(settings),
            server_id,
            secret: sec,
            supervised: cfg.supervised,
            listen: cfg.listen,
            limiter: crate::auth::Limiter::default(),
            pending_mfa: Mutex::new(HashMap::new()),
            pending_totp: Mutex::new(HashMap::new()),
            passkey_challenges: Mutex::new(HashMap::new()),
            pending_zips: Mutex::new(HashMap::new()),
            seq: AtomicI64::new(seq),
            cache_id,
            untrusted_proxy: Mutex::new(None),
            settings_changed: tokio::sync::Notify::new(),
            tls: Mutex::new(Default::default()),
            last_upload_at: AtomicI64::new(0),
            shutdown: CancellationToken::new(),
            exit_code: AtomicI32::new(0),
        });
        Ok(app)
    }

    pub fn settings(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub async fn save_settings(&self, s: Settings) -> Result<()> {
        let json = serde_json::to_string(&s)?;
        self.state
            .write(move |c| kv_set(c, "settings", &json))
            .await?;
        *self.settings.write().unwrap_or_else(|p| p.into_inner()) = s;
        self.settings_changed.notify_waiters();
        Ok(())
    }

    pub fn next_seq(&self) -> i64 {
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub async fn audit(
        &self,
        user_id: Option<i64>,
        ip: IpAddr,
        action: &str,
        detail: impl Into<String>,
    ) {
        let (action, detail, ip) = (action.to_string(), detail.into(), ip.to_string());
        let r = self
            .state
            .write(move |c| {
                c.execute(
                    "INSERT INTO audit(at, user_id, ip, action, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![now_ms(), user_id, ip, action, detail],
                )?;
                Ok(())
            })
            .await;
        if let Err(e) = r {
            tracing::warn!("audit write failed: {e:#}");
        }
    }

    /// Raises (or refreshes) an alert. `user_id = None` means a server alert for admins.
    pub async fn raise_alert(
        &self,
        key: &str,
        user_id: Option<i64>,
        level: Level,
        title: &str,
        detail: &str,
    ) {
        let (key, title, detail) = (key.to_string(), title.to_string(), detail.to_string());
        let level = level_str(level).to_string();
        let r = self
            .state
            .write(move |c| {
                let open: Option<i64> = c
                    .query_row("SELECT id FROM alerts WHERE key = ?1 AND resolved_at IS NULL", [&key], |r| r.get(0))
                    .optional()?;
                match open {
                    Some(id) => {
                        c.execute(
                            "UPDATE alerts SET level = ?2, title = ?3, detail = ?4 WHERE id = ?1",
                            params![id, level, title, detail],
                        )?;
                    }
                    None => {
                        c.execute(
                            "INSERT INTO alerts(key, user_id, level, title, detail, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                            params![key, user_id, level, title, detail, now_ms()],
                        )?;
                        tracing::warn!("alert: {title}: {detail}");
                    }
                }
                Ok(())
            })
            .await;
        if let Err(e) = r {
            tracing::warn!("alert write failed: {e:#}");
        }
    }

    pub async fn resolve_alert(&self, key: &str) {
        let key = key.to_string();
        let _ = self
            .state
            .write(move |c| {
                c.execute(
                    "UPDATE alerts SET resolved_at = ?2 WHERE key = ?1 AND resolved_at IS NULL",
                    params![key, now_ms()],
                )?;
                Ok(())
            })
            .await;
    }

    /// Stops the server; the supervisor reads the exit code.
    pub fn request_exit(&self, code: i32) {
        self.exit_code.store(code, Ordering::SeqCst);
        self.shutdown.cancel();
    }
}

fn open_cache(paths: &Paths, state_path: &Path) -> Result<Arc<Db>> {
    // The cache attaches the state DB read-only so queries can join favorites, grants and albums.
    let uri = state_uri(state_path);
    let attach = move |c: &rusqlite::Connection| -> Result<()> {
        c.execute("ATTACH DATABASE ?1 AS st", [&uri])?;
        Ok(())
    };
    let path = paths.cache_db();
    match Db::open(&path, schema::CACHE, 4, false, Some(&attach)) {
        Ok(db) => Ok(db),
        Err(e) => {
            // The cache is disposable: if it's damaged, start a fresh one.
            tracing::error!("metadata cache unusable ({e:#}); rebuilding it");
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
            }
            Db::open(&path, schema::CACHE, 4, false, Some(&attach))
                .context("open fresh metadata cache")
        }
    }
}

fn state_uri(p: &Path) -> String {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = p
        .to_string_lossy()
        .replace('\\', "/")
        .replace('?', "%3f")
        .replace('#', "%23")
        .replace(' ', "%20");
    let s = if s.starts_with('/') {
        s
    } else {
        format!("/{s}")
    };
    format!("file:{s}?mode=ro")
}

pub fn level_str(l: Level) -> &'static str {
    match l {
        Level::Ok => "ok",
        Level::Warn => "warn",
        Level::Error => "error",
    }
}

pub fn level_from(s: &str) -> Level {
    match s {
        "error" => Level::Error,
        "warn" => Level::Warn,
        _ => Level::Ok,
    }
}

pub fn kv_get(c: &rusqlite::Connection, key: &str) -> Result<Option<String>> {
    Ok(
        c.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?,
    )
}

pub fn kv_set(c: &rusqlite::Connection, key: &str, value: &str) -> Result<()> {
    c.execute(
        "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn load_settings(c: &rusqlite::Connection) -> Result<Settings> {
    Ok(match kv_get(c, "settings")? {
        Some(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            tracing::error!("settings unreadable ({e}); using defaults");
            Settings::default()
        }),
        None => Settings::default(),
    })
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

/// URL-safe random token with `bytes` of entropy.
pub fn random_token(bytes: usize) -> String {
    use base64::Engine;
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn hash_token(t: &str) -> String {
    blake3::hash(t.as_bytes()).to_hex().to_string()
}
