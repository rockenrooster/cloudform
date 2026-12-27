//! Typed HTTP client for the CloudForm API.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cf_proto::*;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::error::{CoreError, Result};

/// How long the PC has to answer "are you there?".
const REACH_WAIT: Duration = Duration::from_secs(10);

/// A request body that can be sent again to another address of the server.
enum Payload {
    None,
    Json(serde_json::Value),
    Bytes(bytes::Bytes),
}

/// API client. A server can have several addresses (home network, public HTTPS); when the current
/// one can't be reached, requests fail over to the next and stay there while it works.
///
/// The token goes to a plain-HTTP address only once that address has proved it's the paired
/// server on the network the phone is on now (`/api/v1/device/home-proof`): away from home, the
/// same home address can be someone else's machine. HTTPS addresses are vouched for by their
/// certificate.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    bases: Arc<Vec<Url>>,
    active: Arc<AtomicUsize>,
    token: Option<String>,
    /// App version name and code, reported on every request (heartbeat shows it in the web app).
    app: Option<(String, i64)>,
    /// Bumped when the phone changes network: plain-HTTP addresses are checked again after it.
    epoch: Arc<AtomicU64>,
    /// Address index → the network epoch it last proved it's the paired server in.
    checked: Arc<Mutex<HashMap<usize, u64>>>,
    /// One check at a time (a screenful of thumbnails asks at once). Holds each address's last
    /// failed check (when, and whether anything answered) for the callers that waited on it.
    tries: Arc<tokio::sync::Mutex<HashMap<usize, (Instant, bool)>>>,
}

fn parse_base(s: &str) -> Result<Url> {
    let mut base = Url::parse(s.trim())
        .map_err(|e| CoreError::Other(format!("That server address doesn't look right ({e}).")))?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err(CoreError::Other(
            "Server address must start with http:// or https://".into(),
        ));
    }
    base.set_path("/");
    base.set_query(None);
    base.set_fragment(None);
    Ok(base)
}

impl Client {
    pub fn new(base_url: &str, token: Option<String>) -> Result<Self> {
        let base = parse_base(base_url)?;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "x-cloudform",
            reqwest::header::HeaderValue::from_static("1"),
        );
        let http = crate::tls::configure(reqwest::Client::builder())
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(120))
            .user_agent(concat!("cloudform-core/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            bases: Arc::new(vec![base]),
            active: Arc::new(AtomicUsize::new(0)),
            token,
            app: None,
            epoch: Arc::new(AtomicU64::new(0)),
            checked: Arc::new(Mutex::new(HashMap::new())),
            tries: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        })
    }

    /// The phone is on another network now: plain-HTTP addresses are checked again before use.
    pub fn network_changed(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Whether address `i` must prove it's the paired server before the token goes to it: a
    /// plain-HTTP address not yet checked on this network.
    fn needs_check(&self, i: usize) -> bool {
        self.token.is_some()
            && self.bases[i].scheme() == "http"
            && self
                .checked
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&i)
                != Some(&self.epoch.load(Ordering::Relaxed))
    }

    /// Asks address `i` to prove it's the paired server, without the token: a new random question
    /// that only a server keeping the token's hash can answer, and that the real server answers
    /// only on its home network (so a stranger answering at the home address elsewhere can't
    /// fetch the answer from it). Ok(false): something answered, but not this server; Err:
    /// nothing answered (unreachable).
    async fn confirm(&self, i: usize) -> Result<bool> {
        let asked = Instant::now();
        let mut tries = self.tries.lock().await;
        if !self.needs_check(i) {
            return Ok(true); // another caller checked it meanwhile
        }
        if let Some(&(at, answered)) = tries.get(&i)
            && at >= asked
        {
            // It failed while this caller waited: the same answer, without waiting again.
            return if answered {
                Ok(false)
            } else {
                Err(CoreError::Network(format!(
                    "{} can't be reached",
                    self.bases[i]
                )))
            };
        }
        let epoch = self.epoch.load(Ordering::Relaxed);
        let Some(token) = self.token.as_deref() else {
            return Ok(true); // nothing to protect
        };
        let key = home_proof::token_hash(token);
        let nonce: [u8; 32] = rand::random();
        let ask = HomeProofRequest {
            handle: home_proof::handle(&key),
            nonce: nonce.iter().map(|b| format!("{b:02x}")).collect(),
        };
        let url = self.bases[i]
            .join("api/v1/device/home-proof")
            .map_err(|e| CoreError::Other(e.to_string()))?;
        let resp = match self
            .http
            .post(url)
            .json(&ask)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) if e.is_connect() || e.is_timeout() => {
                tries.insert(i, (Instant::now(), false));
                return Err(e.into());
            }
            Err(_) => {
                tries.insert(i, (Instant::now(), true));
                return Ok(false);
            }
        };
        let ours = match resp.json::<HomeProof>().await {
            Ok(p) => blake3::Hash::from_hex(p.proof.as_bytes())
                .is_ok_and(|h| h == home_proof::answer(&key, &nonce)),
            Err(_) => false, // refused, or not CloudForm at all
        };
        if ours {
            self.checked
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(i, epoch);
        } else {
            tries.insert(i, (Instant::now(), true));
        }
        Ok(ours)
    }

    /// The address in use, when the token may go there now (HTTPS, or checked on this network).
    pub fn verified_base_url(&self) -> Option<String> {
        let i = self.active.load(Ordering::Relaxed) % self.bases.len();
        (!self.needs_check(i)).then(|| self.base_url())
    }

    /// Like [`Self::verified_base_url`], checking (and failing over) first when it has to.
    pub async fn ensure_verified_base_url(&self) -> Option<String> {
        let n = self.bases.len();
        let start = self.active.load(Ordering::Relaxed) % n;
        for k in 0..n {
            let i = (start + k) % n;
            if !self.needs_check(i) || matches!(self.confirm(i).await, Ok(true)) {
                self.active.store(i, Ordering::Relaxed);
                return Some(self.base_url());
            }
        }
        None
    }

    /// Other addresses of the same server, tried when the current one can't be reached.
    pub fn with_alternates(mut self, alternates: &[String]) -> Self {
        let mut v = (*self.bases).clone();
        for a in alternates {
            if let Ok(u) = parse_base(a)
                && !v.contains(&u)
            {
                v.push(u);
            }
        }
        self.bases = Arc::new(v);
        self
    }

    pub fn with_app(mut self, version: &str, code: i64) -> Self {
        self.app = Some((version.to_string(), code));
        self
    }

    /// The address currently in use.
    pub fn base_url(&self) -> String {
        let i = self.active.load(Ordering::Relaxed) % self.bases.len();
        self.bases[i].as_str().trim_end_matches('/').to_string()
    }

    /// Every known address, the paired one first.
    pub fn base_urls(&self) -> Vec<String> {
        self.bases
            .iter()
            .map(|u| u.as_str().trim_end_matches('/').to_string())
            .collect()
    }

    pub fn with_token(&self, token: Option<String>) -> Self {
        Self {
            token,
            ..self.clone()
        }
    }

    fn request(&self, base: &Url, method: Method, path: &str) -> Result<RequestBuilder> {
        let url = base
            .join(path.trim_start_matches('/'))
            .map_err(|e| CoreError::Other(e.to_string()))?;
        let mut rb = self.http.request(method, url);
        if let Some(t) = &self.token {
            rb = rb.bearer_auth(t);
        }
        if let Some((v, c)) = &self.app {
            rb = rb
                .header("x-cloudform-app-version", v.as_str())
                .header("x-cloudform-app-code", c.to_string());
        }
        Ok(rb)
    }

    /// Sends to the current address; if it can't be reached, tries the others in turn.
    async fn exec(
        &self,
        method: Method,
        path: &str,
        body: &Payload,
        timeout: Duration,
    ) -> Result<reqwest::Response> {
        let n = self.bases.len();
        let start = self.active.load(Ordering::Relaxed) % n;
        let mut last = None;
        let mut strangers = 0;
        for k in 0..n {
            let i = (start + k) % n;
            if self.needs_check(i) {
                match self.confirm(i).await {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(
                            "{} answers, but isn't this server here; skipping it",
                            self.bases[i]
                        );
                        strangers += 1;
                        continue;
                    }
                    Err(e) => {
                        tracing::info!(
                            "{} unreachable ({e}); trying the next address",
                            self.bases[i]
                        );
                        last = Some(e);
                        continue;
                    }
                }
            }
            let mut rb = self
                .request(&self.bases[i], method.clone(), path)?
                .timeout(timeout);
            rb = match body {
                Payload::None => rb,
                Payload::Json(v) => rb.json(v),
                Payload::Bytes(b) => rb
                    .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                    .body(b.clone()),
            };
            match rb.send().await {
                Ok(resp) => {
                    self.active.store(i, Ordering::Relaxed);
                    return Self::ensure_ok(resp).await;
                }
                Err(e) if k + 1 < n && (e.is_connect() || e.is_timeout()) => {
                    tracing::info!(
                        "{} unreachable ({e}); trying the next address",
                        self.bases[i]
                    );
                    last = Some(e.into());
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(last.unwrap_or_else(|| {
            CoreError::Network(if strangers > 0 {
                "CloudForm can't be reached from this network.".into()
            } else {
                "no server address".into()
            })
        }))
    }

    async fn ensure_ok(resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let text = resp.text().await.unwrap_or_default();
        Err(match serde_json::from_str::<ApiError>(&text) {
            Ok(e) => CoreError::Api {
                status: status.as_u16(),
                code: e.error,
                message: e.message,
                detail: e.detail,
            },
            Err(_) => CoreError::Api {
                status: status.as_u16(),
                code: if status == StatusCode::UNAUTHORIZED {
                    codes::UNAUTHORIZED
                } else {
                    codes::INTERNAL
                }
                .into(),
                message: format!("Server answered {status}"),
                detail: None,
            },
        })
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Payload,
        timeout: Duration,
    ) -> Result<T> {
        Ok(self
            .exec(method, path, &body, timeout)
            .await?
            .json::<T>()
            .await?)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.call(Method::GET, path, Payload::None, Duration::from_secs(60))
            .await
    }

    async fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> Result<T> {
        self.call(
            Method::POST,
            path,
            Payload::Json(serde_json::to_value(body)?),
            Duration::from_secs(60),
        )
        .await
    }

    /// A POST whose answer only matters for being a yes.
    async fn post_unit<B: Serialize>(&self, path: &str, body: &B) -> Result<()> {
        self.exec(
            Method::POST,
            path,
            &Payload::Json(serde_json::to_value(body)?),
            Duration::from_secs(60),
        )
        .await
        .map(|_| ())
    }

    async fn post_empty(&self, path: &str) -> Result<()> {
        self.exec(Method::POST, path, &Payload::None, Duration::from_secs(60))
            .await
            .map(|_| ())
    }

    // --- server and pairing -------------------------------------------------

    pub async fn info(&self) -> Result<ServerInfo> {
        self.get("/api/v1/info").await
    }

    pub async fn pair(&self, code: &str, device: DeviceHello) -> Result<PairResponse> {
        self.post(
            "/api/v1/pair",
            &PairRequest {
                code: code.to_string(),
                device,
            },
        )
        .await
    }

    pub async fn login(&self, req: &LoginRequest) -> Result<LoginResponse> {
        self.post("/api/v1/auth/login", req).await
    }

    pub async fn mfa(&self, req: &MfaRequest) -> Result<LoginResponse> {
        self.post("/api/v1/auth/mfa", req).await
    }

    pub async fn device_status(&self) -> Result<DeviceStatus> {
        self.get("/api/v1/device/me").await
    }

    /// Whether the server answers this phone, signed in, and how long that takes. Asks for the
    /// alerts: a small answer from the database that wakes no drive, unlike [`Self::device_status`].
    pub async fn reach(&self) -> Result<Duration> {
        let took = self.reach_once().await?;
        if took < Duration::from_millis(100) {
            return Ok(took);
        }
        // That may have been the time to connect, or to try another address first: once more.
        Ok(self.reach_once().await.map_or(took, |t| t.min(took)))
    }

    async fn reach_once(&self) -> Result<Duration> {
        let asked = Instant::now();
        self.call::<Vec<Alert>>(Method::GET, "/api/v1/alerts", Payload::None, REACH_WAIT)
            .await?;
        Ok(asked.elapsed())
    }

    pub async fn me(&self) -> Result<Me> {
        self.get("/api/v1/me").await
    }

    // --- backup -------------------------------------------------------------

    pub async fn check(&self, items: Vec<CheckItem>) -> Result<CheckResponse> {
        self.post("/api/v1/backup/check", &CheckRequest { items })
            .await
    }

    pub async fn upload_start(&self, start: &UploadStart) -> Result<UploadState> {
        self.post("/api/v1/backup/uploads", start).await
    }

    pub async fn upload_chunk(
        &self,
        upload_id: &str,
        offset: u64,
        bytes: bytes::Bytes,
    ) -> Result<UploadState> {
        let path = format!("/api/v1/backup/uploads/{upload_id}?offset={offset}");
        self.call(
            Method::PUT,
            &path,
            Payload::Bytes(bytes),
            Duration::from_secs(300),
        )
        .await
    }

    pub async fn upload_commit(&self, upload_id: &str) -> Result<CommitResult> {
        let path = format!("/api/v1/backup/uploads/{upload_id}/commit");
        self.call(Method::POST, &path, Payload::None, Duration::from_secs(600))
            .await
    }

    pub async fn verify(&self, items: Vec<VerifyItem>) -> Result<VerifyResponse> {
        let body = Payload::Json(serde_json::to_value(VerifyRequest { items })?);
        self.call(
            Method::POST,
            "/api/v1/backup/verify",
            body,
            Duration::from_secs(900),
        )
        .await
    }

    // --- library ------------------------------------------------------------

    pub async fn changes(&self, cache_id: &str, since: i64, limit: u32) -> Result<ChangesResponse> {
        let cache = url_escape(cache_id);
        self.get(&format!(
            "/api/v1/library/changes?cache_id={cache}&since={since}&limit={limit}"
        ))
        .await
    }

    pub async fn folders(&self, library_id: Option<i64>, dir: &str) -> Result<FolderListing> {
        let mut q = format!("/api/v1/folders?dir={}", url_escape(dir));
        if let Some(l) = library_id {
            q.push_str(&format!("&library_id={l}"));
        }
        self.get(&q).await
    }

    pub async fn item(&self, uid: &str) -> Result<ItemDetail> {
        self.get(&format!("/api/v1/items/{}", url_escape(uid)))
            .await
    }

    /// The newest [`SEARCH_LIMIT`] photos that fit, and folders.
    pub async fn search(&self, q: &str) -> Result<SearchResults> {
        let q = url_escape(q);
        self.get(&format!("/api/v1/search?q={q}&limit={SEARCH_LIMIT}"))
            .await
    }

    /// Turns a photo or video on the PC `degrees` clockwise; the item as it is now. `op` is new for
    /// each turn, so a copy of this request sent again (failing over) doesn't turn it twice. A big
    /// video is read whole on the PC to check it, so this can take a while.
    pub async fn rotate(&self, uid: &str, degrees: i32, op: &str) -> Result<ItemSummary> {
        let path = format!("/api/v1/items/{}/rotate", url_escape(uid));
        let body = RotateRequest {
            degrees,
            op: Some(op.to_string()),
        };
        self.call(
            Method::POST,
            &path,
            Payload::Json(serde_json::to_value(body)?),
            Duration::from_secs(600),
        )
        .await
    }

    pub async fn set_favorite(&self, uid: &str, on: bool) -> Result<()> {
        let m = if on { Method::PUT } else { Method::DELETE };
        let path = format!("/api/v1/favorites/{}", url_escape(uid));
        self.exec(m, &path, &Payload::None, Duration::from_secs(60))
            .await
            .map(|_| ())
    }

    /// Moves photos this phone backed up (in the last 30 days) to the Trash on the PC; `dry_run`
    /// only says which of them it may.
    pub async fn trash(&self, uids: Vec<String>, dry_run: bool) -> Result<PhoneTrashResult> {
        self.post("/api/v1/backup/trash", &PhoneTrash { uids, dry_run })
            .await
    }

    /// What this account deleted, waiting in the Trash.
    pub async fn trash_list(&self) -> Result<Vec<TrashEntry>> {
        self.get("/api/v1/trash").await
    }

    pub async fn restore(&self, id: i64) -> Result<()> {
        let path = format!("/api/v1/trash/{id}/restore");
        self.exec(
            Method::POST,
            &path,
            &Payload::None,
            Duration::from_secs(120),
        )
        .await
        .map(|_| ())
    }

    pub async fn albums(&self) -> Result<Vec<AlbumSummary>> {
        self.get("/api/v1/albums").await
    }

    pub async fn album(&self, id: &str) -> Result<AlbumDetail> {
        self.get(&format!("/api/v1/albums/{}", url_escape(id)))
            .await
    }

    /// Shows a folder in Albums as it is (its subfolders become sub-albums).
    pub async fn link_folder(&self, req: &FolderLink) -> Result<AlbumSummary> {
        self.post("/api/v1/albums/folders", req).await
    }

    /// Removes an album; for a folder shown in Albums, only takes it out of Albums.
    pub async fn remove_album(&self, id: &str) -> Result<()> {
        let path = format!("/api/v1/albums/{}", url_escape(id));
        self.exec(
            Method::DELETE,
            &path,
            &Payload::None,
            Duration::from_secs(60),
        )
        .await
        .map(|_| ())
    }

    pub async fn create_album(&self, req: &AlbumCreate) -> Result<AlbumSummary> {
        self.post("/api/v1/albums", req).await
    }

    /// The account's own settings: whether its albums show to everyone who sees photos in them,
    /// and whether those people may change them too.
    pub async fn patch_account(&self, patch: &AccountPatch) -> Result<UserInfo> {
        self.call(
            Method::PATCH,
            "/api/v1/account",
            Payload::Json(serde_json::to_value(patch)?),
            Duration::from_secs(30),
        )
        .await
    }

    /// Renames an album or sets its cover (phones: curated albums their own account made).
    pub async fn patch_album(&self, id: &str, patch: &AlbumPatch) -> Result<AlbumSummary> {
        self.call(
            Method::PATCH,
            &format!("/api/v1/albums/{}", url_escape(id)),
            Payload::Json(serde_json::to_value(patch)?),
            Duration::from_secs(60),
        )
        .await
    }

    pub async fn change_album_items(
        &self,
        id: &str,
        change: &AlbumItemsChange,
    ) -> Result<AlbumSummary> {
        self.post(&format!("/api/v1/albums/{}/items", url_escape(id)), change)
            .await
    }

    pub async fn create_share(&self, req: &ShareCreate) -> Result<ShareInfo> {
        self.post("/api/v1/shares", req).await
    }

    pub async fn alerts(&self) -> Result<Vec<Alert>> {
        self.get("/api/v1/alerts").await
    }

    pub async fn dismiss_alert(&self, id: i64) -> Result<()> {
        self.post_empty(&format!("/api/v1/alerts/{id}/dismiss"))
            .await
    }

    // --- Files: any library, folder by folder ----------------------------------

    /// A folder in a library: its subfolders and files, as the PC has them now.
    pub async fn files(&self, library_id: i64, path: &str) -> Result<FileListing> {
        self.get(&format!(
            "/api/v1/files?library_id={library_id}&path={}",
            url_escape(path)
        ))
        .await
    }

    pub async fn make_folder(&self, req: &MkdirRequest) -> Result<()> {
        self.post_unit("/api/v1/files/mkdir", req).await
    }

    pub async fn rename_file(&self, req: &RenameRequest) -> Result<()> {
        self.post_unit("/api/v1/files/rename", req).await
    }

    pub async fn move_files(&self, req: &MoveRequest) -> Result<()> {
        self.post_unit("/api/v1/files/move", req).await
    }

    /// Moves files to the Trash (from a phone, only what this account added); `dry_run` only says
    /// which of them it may not.
    pub async fn delete_files(&self, req: &DeleteRequest) -> Result<DeleteResult> {
        self.post("/api/v1/files/delete", req).await
    }

    /// Streams a file of a library to `dest`, written to `dest` + `.part` first so a half file is
    /// never taken for a whole one.
    pub async fn download_file(
        &self,
        library_id: i64,
        path: &str,
        dest: &Path,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<()> {
        let url = format!(
            "/api/v1/files/download?library_id={library_id}&path={}",
            url_escape(path)
        );
        // A big video over a slow link can take hours: no real limit on the whole; the client's
        // read timeout ends one that stalls.
        let mut resp = self
            .exec(
                Method::GET,
                &url,
                &Payload::None,
                Duration::from_secs(24 * 3600),
            )
            .await?;
        let total = resp.content_length();
        if let Some(dir) = dest.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let mut part = dest.as_os_str().to_owned();
        part.push(".part");
        let part = std::path::PathBuf::from(part);
        let mut file = tokio::fs::File::create(&part).await?;
        let mut done = 0u64;
        while let Some(chunk) = resp.chunk().await? {
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            progress(done, total);
        }
        file.flush().await?;
        drop(file);
        let _ = tokio::fs::remove_file(dest).await;
        tokio::fs::rename(&part, dest).await?;
        Ok(())
    }

    /// Starts sending a file from the phone into a folder (chunks and commit like backups).
    pub async fn file_upload_start(&self, start: &FileUploadStart) -> Result<UploadState> {
        self.post("/api/v1/files/uploads", start).await
    }

    /// Sends one chunk; returns where the server is now. A chunk from the wrong place isn't an
    /// error: the answer is where the server really is, to go on from.
    pub async fn file_upload_chunk(
        &self,
        upload_id: &str,
        offset: u64,
        bytes: Vec<u8>,
    ) -> Result<u64> {
        let path = format!(
            "/api/v1/files/uploads/{}?offset={offset}",
            url_escape(upload_id)
        );
        match self
            .call::<UploadState>(
                Method::PUT,
                &path,
                Payload::Bytes(bytes.into()),
                Duration::from_secs(300),
            )
            .await
        {
            Ok(s) => Ok(s.offset),
            Err(e) => e.server_offset().ok_or(e),
        }
    }

    /// Finishes a file upload: where it landed (a name already taken gets a new one).
    pub async fn file_upload_commit(&self, upload_id: &str) -> Result<FileUploadDone> {
        let path = format!("/api/v1/files/uploads/{}/commit", url_escape(upload_id));
        self.call(Method::POST, &path, Payload::None, Duration::from_secs(600))
            .await
    }

    // --- casting ------------------------------------------------------------

    /// A key the TV reads this phone's photos and videos with while it casts (`?cast=` on their
    /// URLs), and when it stops working.
    pub async fn cast_key(&self) -> Result<CastKey> {
        self.post("/api/v1/cast", &serde_json::json!({})).await
    }

    /// Stopped casting: the keys stop working now.
    pub async fn end_cast(&self) -> Result<()> {
        self.exec(
            Method::DELETE,
            "/api/v1/cast",
            &Payload::None,
            Duration::from_secs(60),
        )
        .await
        .map(|_| ())
    }

    // --- app updates --------------------------------------------------------

    pub async fn app_latest(&self) -> Result<AppRelease> {
        self.get("/api/v1/app/latest").await
    }

    // --- server updates (admins' phones) -------------------------------------

    /// The PC's cache folder: its parts and the room on its drive (admins' phones).
    pub async fn cache_usage(&self) -> Result<CacheUsage> {
        self.get("/api/v1/device/storage").await
    }

    pub async fn server_update(&self) -> Result<UpdateStatus> {
        self.get("/api/v1/device/server-update").await
    }

    pub async fn server_update_check(&self) -> Result<UpdateStatus> {
        self.post("/api/v1/device/server-update/check", &serde_json::json!({}))
            .await
    }

    pub async fn server_update_install(&self) -> Result<UpdateStatus> {
        self.post(
            "/api/v1/device/server-update/install",
            &serde_json::json!({}),
        )
        .await
    }

    /// Streams `path` (absolute URL path on this server) to `dest`, then checks its BLAKE3.
    /// Writes to `dest.part` first, so a half download is never mistaken for a whole one.
    pub async fn download_verified(
        &self,
        path: &str,
        dest: &Path,
        expected_blake3: &str,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<()> {
        let mut resp = self
            .exec(Method::GET, path, &Payload::None, Duration::from_secs(3600))
            .await?;
        let total = resp.content_length();
        let part = dest.with_extension("part");
        let mut file = tokio::fs::File::create(&part).await?;
        let mut hasher = blake3::Hasher::new();
        let mut done = 0u64;
        while let Some(chunk) = resp.chunk().await? {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            progress(done, total);
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        let got = hasher.finalize().to_hex().to_string();
        if !got.eq_ignore_ascii_case(expected_blake3) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(CoreError::Other(
                "The download was damaged (hash mismatch). It will retry later.".into(),
            ));
        }
        tokio::fs::rename(&part, dest).await?;
        Ok(())
    }
}

/// Percent-encodes a query or path component. A space is `%20`: `+` means a space only in query
/// strings, so in a path (`/albums/f1:Ski Trip`) it would arrive as a plus sign.
pub fn url_escape(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

/// Where the web app shows the pairing link, for messages about the wrong kind of link.
/// The most photos one search on a phone gives: the newest that fit. The server's own limit is higher.
pub const SEARCH_LIMIT: usize = 500;

const WHERE_PAIRING_LINKS_ARE: &str = "In the web app, open Settings → Devices → Pair a phone: the pairing link is under the QR code.";

/// Parses a pairing link into (server url, code). Two forms: the page link the web app shows and
/// its QR code holds, `https://<server>/pair/<code>` (http at home), and the app link that page
/// opens, `cloudform://pair?server=<url>&code=<code>`. Other links say what they are instead.
pub fn parse_pair_url(link: &str) -> Result<(String, String)> {
    let not_pairing = |what: &str| CoreError::Other(format!("{what} {WHERE_PAIRING_LINKS_ARE}"));
    let u =
        Url::parse(link.trim()).map_err(|_| not_pairing("That isn't a CloudForm pairing link."))?;
    match u.scheme() {
        "cloudform" => {}
        "http" | "https" => return parse_pair_page(&u),
        "trueform" => {
            return Err(not_pairing(
                "That code is for TrueForm, the music app, not CloudForm.",
            ));
        }
        _ => return Err(not_pairing("That isn't a CloudForm pairing link.")),
    }
    let mut server = None;
    let mut code = None;
    for (k, v) in u.query_pairs() {
        match k.as_ref() {
            "server" => server = Some(v.into_owned()),
            "code" => code = Some(v.into_owned()),
            _ => {}
        }
    }
    match (server, code) {
        (Some(s), Some(c)) if !s.is_empty() && !c.is_empty() => Ok((s, c)),
        _ => Err(CoreError::Other(
            "The pairing code is incomplete. Make a new one in the web app.".into(),
        )),
    }
}

/// `https://<server>/pair/<code>`: the server is the link's origin (the client talks to a server's
/// root only).
fn parse_pair_page(u: &Url) -> Result<(String, String)> {
    let not_pairing = |what: &str| CoreError::Other(format!("{what} {WHERE_PAIRING_LINKS_ARE}"));
    let segs: Vec<&str> = u.path_segments().map(|s| s.collect()).unwrap_or_default();
    let segs: Vec<&str> = segs.into_iter().filter(|s| !s.is_empty()).collect();
    if let ["pair", code] = segs[..] {
        let code = percent_decode(code);
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(CoreError::Other(
                "The pairing code in that link is damaged. Make a new one in the web app.".into(),
            ));
        }
        return Ok((u.origin().ascii_serialization(), code));
    }
    Err(match segs.first().copied() {
        Some("app") => not_pairing("That's the link for downloading the app, not a pairing link."),
        Some("welcome") => not_pairing(
            "That's a setup link, for signing in from a web browser, not a pairing link.",
        ),
        Some("s") => not_pairing("That's a share link, not a pairing link."),
        Some("pair") => CoreError::Other(
            "That pairing link has no code in it. Copy the whole link from the web app.".into(),
        ),
        _ => not_pairing("That isn't a CloudForm pairing link."),
    })
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("c={s}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes_spaces_for_paths() {
        assert_eq!(
            url_escape("f1:Mission pics/Trip A"),
            "f1%3AMission%20pics%2FTrip%20A"
        );
        assert_eq!(url_escape("a+b"), "a%2Bb");
    }

    use super::*;

    #[tokio::test]
    async fn fails_over_to_a_reachable_address() {
        // A tiny HTTP server that answers /api/v1/info.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let body = r#"{"server_id":"s","name":"n","version":"0","api":1,"needs_setup":false,"home":true,"min_app_version_code":0}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        // Port 9 on loopback refuses connections: the paired (home) address is "unreachable".
        let c = Client::new("http://127.0.0.1:9", None)
            .unwrap()
            .with_alternates(&[format!("http://127.0.0.1:{port}")]);
        assert_eq!(c.info().await.unwrap().server_id, "s");
        assert_eq!(c.base_url(), format!("http://127.0.0.1:{port}"));
        assert_eq!(c.base_urls().len(), 2);
    }

    /// A fake server for a phone whose token is "t": `/api/v1/device/home-proof` answers as the
    /// paired server would when `id` is "s" (it knows the token's hash), and as a stranger would
    /// otherwise (it says the server's id, but can't know the hash); every other request gets
    /// the server's info. Counts requests with a token, and all connections.
    async fn fake(id: &'static str) -> (u16, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let tokens = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(AtomicUsize::new(0));
        let (seen, all) = (tokens.clone(), asked.clone());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut s, _)) = listener.accept().await {
                all.fetch_add(1, Ordering::Relaxed);
                // The head, then as much body as it says.
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                let body_at = loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    req.extend_from_slice(&buf[..n]);
                    if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    if n == 0 {
                        break req.len();
                    }
                };
                let head = String::from_utf8_lossy(&req[..body_at]).to_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                while req.len() < body_at + len {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                if head.contains("authorization:") {
                    seen.fetch_add(1, Ordering::Relaxed);
                }
                let body = if head.starts_with("post /api/v1/device/home-proof") {
                    let ask: HomeProofRequest = serde_json::from_slice(&req[body_at..]).unwrap();
                    let nonce: Vec<u8> = (0..ask.nonce.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&ask.nonce[i..i + 2], 16).unwrap())
                        .collect();
                    let known = home_proof::token_hash(if id == "s" { "t" } else { "guess" });
                    format!(
                        r#"{{"proof":"{}"}}"#,
                        home_proof::answer(&known, &nonce).to_hex()
                    )
                } else {
                    format!(
                        r#"{{"server_id":"{id}","name":"n","version":"0","api":1,"needs_setup":false,"home":true,"min_app_version_code":0}}"#
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        (port, tokens, asked)
    }

    #[tokio::test]
    async fn the_token_skips_a_plain_http_address_that_isnt_this_server() {
        let (stranger, stranger_tokens, _) = fake("someone-else").await;
        let (ours, our_tokens, _) = fake("s").await;
        let c = Client::new(&format!("http://127.0.0.1:{stranger}"), Some("t".into()))
            .unwrap()
            .with_alternates(&[format!("http://127.0.0.1:{ours}")]);
        assert_eq!(c.info().await.unwrap().server_id, "s");
        assert_eq!(
            stranger_tokens.load(Ordering::Relaxed),
            0,
            "the token went to a stranger"
        );
        assert_eq!(our_tokens.load(Ordering::Relaxed), 1);
        assert_eq!(c.base_url(), format!("http://127.0.0.1:{ours}"));
        // Checked once per network: no new question until the phone moves.
        assert_eq!(c.verified_base_url(), Some(c.base_url()));
        c.network_changed();
        assert_eq!(c.verified_base_url(), None);
        assert_eq!(
            c.ensure_verified_base_url().await,
            Some(format!("http://127.0.0.1:{ours}"))
        );
    }

    #[tokio::test]
    async fn reaching_the_server_needs_a_real_signed_in_answer() {
        let (url, seen) = scripted(|req| {
            if req.starts_with("GET /api/v1/alerts ") {
                (200, b"[]".to_vec())
            } else {
                (404, Vec::new())
            }
        })
        .await;
        // The first address refuses connections: the one that answered is the one in use after.
        let c = Client::new("http://127.0.0.1:9", Some("t".into()))
            .unwrap()
            .with_alternates(std::slice::from_ref(&url));
        assert!(c.reach().await.unwrap() < REACH_WAIT);
        assert_eq!(c.base_url(), url);
        assert!(
            seen.lock().unwrap()[0]
                .to_lowercase()
                .contains("authorization: bearer t")
        );

        // Something that answers but isn't well (a proxy whose server is down), a page that isn't
        // the server's answer (a hotel's sign-in page), a signed-out phone, nobody at all.
        let (down, _) = scripted(|_| (502, b"Bad Gateway".to_vec())).await;
        let c = Client::new(&down, Some("t".into())).unwrap();
        assert!(c.reach().await.is_err());
        let (page, _) = scripted(|_| (200, b"<html>Welcome</html>".to_vec())).await;
        let c = Client::new(&page, Some("t".into())).unwrap();
        assert!(c.reach().await.is_err());
        let (out, _) =
            scripted(|_| (401, br#"{"error":"unauthorized","message":"m"}"#.to_vec())).await;
        let c = Client::new(&out, Some("t".into())).unwrap();
        assert!(matches!(
            c.reach().await,
            Err(CoreError::Api { status: 401, .. })
        ));
        let c = Client::new("http://127.0.0.1:9", Some("t".into())).unwrap();
        assert!(matches!(c.reach().await, Err(CoreError::Network(_))));
    }

    #[tokio::test]
    async fn callers_waiting_on_a_check_share_its_answer() {
        let (stranger, _, asked) = fake("someone-else").await;
        let c = Client::new(&format!("http://127.0.0.1:{stranger}"), Some("t".into())).unwrap();
        let (a, b, d) = tokio::join!(
            c.ensure_verified_base_url(),
            c.ensure_verified_base_url(),
            c.ensure_verified_base_url()
        );
        assert_eq!((a, b, d), (None, None, None));
        assert_eq!(asked.load(Ordering::Relaxed), 1, "asked once for all three");
    }

    /// A server that answers each request with `reply(request)`: a status and a body. Keeps
    /// every request it was sent (head and body). It proves it's the server of a phone whose
    /// token is "t" (plain-HTTP addresses must, before the token goes there) without bothering
    /// `reply` or the log with it.
    async fn scripted(reply: fn(&str) -> (u16, Vec<u8>)) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut s, _)) = listener.accept().await {
                // One request: its head, then as much body as it says.
                let mut req = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    req.extend_from_slice(&buf[..n]);
                    if let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&req[..end]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if req.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&req).to_string();
                let (status, body) = if text.starts_with("POST /api/v1/device/home-proof ") {
                    let at = text.find("\r\n\r\n").map(|i| i + 4).unwrap_or(text.len());
                    let ask: HomeProofRequest = serde_json::from_str(&text[at..]).unwrap();
                    let nonce: Vec<u8> = (0..ask.nonce.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&ask.nonce[i..i + 2], 16).unwrap())
                        .collect();
                    let proof = home_proof::answer(&home_proof::token_hash("t"), &nonce);
                    json(200, &format!(r#"{{"proof":"{}"}}"#, proof.to_hex()))
                } else {
                    log.lock().unwrap().push(text.clone());
                    reply(&text)
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            }
        });
        (url, seen)
    }

    fn json(status: u16, body: &str) -> (u16, Vec<u8>) {
        (status, body.as_bytes().to_vec())
    }

    #[tokio::test]
    async fn files_are_listed_and_changed() {
        let (url, seen) = scripted(|req| {
            let line = req.lines().next().unwrap_or("");
            if line.starts_with("GET /api/v1/files?library_id=2&path=Trip%20One ") {
                json(200, r#"{"library_id":2,"path":"Trip One","writable":true,"entries":[
                    {"name":"Day 1","is_dir":true,"size":0,"modified_at":5,"uid":null,"thumb_v":null,"items":3},
                    {"name":"b.jpg","is_dir":false,"size":20,"modified_at":6,"uid":null,"thumb_v":null}]}"#)
            } else if line.starts_with("POST /api/v1/files/delete ") && req.contains(r#""dry_run":true"#) {
                json(200, r#"{"trash_ids":[],"refused":["Trip One/b.jpg"]}"#)
            } else if line.starts_with("POST /api/v1/files/delete ") {
                json(200, r#"{"trash_ids":[7]}"#)
            } else if line.starts_with("POST /api/v1/files/mkdir ") {
                json(200, "{}")
            } else {
                json(404, r#"{"error":"not_found","message":"No such thing."}"#)
            }
        })
        .await;
        let c = Client::new(&url, Some("t".into())).unwrap();
        let l = c.files(2, "Trip One").await.unwrap();
        assert!(l.writable);
        assert_eq!(l.entries.len(), 2);
        assert_eq!(l.entries[0].items, Some(3));
        assert_eq!(l.entries[1].items, None);
        c.make_folder(&MkdirRequest {
            library_id: 2,
            path: "Trip One".into(),
            name: "Day 2".into(),
        })
        .await
        .unwrap();
        let ask = DeleteRequest {
            library_id: 2,
            paths: vec!["Trip One/b.jpg".into()],
            dry_run: true,
        };
        assert_eq!(
            c.delete_files(&ask).await.unwrap().refused,
            vec!["Trip One/b.jpg".to_string()]
        );
        let done = c
            .delete_files(&DeleteRequest {
                dry_run: false,
                ..ask
            })
            .await
            .unwrap();
        assert_eq!(done.trash_ids, vec![7]);
        // The server's own words come back for a refusal.
        let e = c
            .rename_file(&RenameRequest {
                library_id: 2,
                path: "x".into(),
                new_name: "y".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "No such thing.");
        let log = seen.lock().unwrap();
        assert!(
            log.iter().any(|r| r.contains(r#""name":"Day 2""#)),
            "mkdir sent its name"
        );
        assert!(
            log.iter()
                .all(|r| r.to_lowercase().contains("authorization: bearer t"))
        );
    }

    #[tokio::test]
    async fn a_download_lands_whole() {
        let (url, _) = scripted(|req| {
            if req.starts_with("GET /api/v1/files/download?library_id=1&path=a%20b.bin ") {
                (200, (0..100_000u32).map(|i| (i % 251) as u8).collect())
            } else {
                json(404, r#"{"error":"not_found","message":"No such file."}"#)
            }
        })
        .await;
        let c = Client::new(&url, Some("t".into())).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sub").join("a b.bin");
        let mut last = (0, None);
        c.download_file(1, "a b.bin", &dest, |d, t| last = (d, t))
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap().len(), 100_000);
        assert_eq!(last, (100_000, Some(100_000)));
        assert!(!dir.path().join("sub").join("a b.bin.part").exists());
        assert!(
            c.download_file(1, "gone", &dir.path().join("gone"), |_, _| {})
                .await
                .is_err()
        );
        assert!(!dir.path().join("gone").exists());
    }

    #[tokio::test]
    async fn an_upload_chunk_sent_from_the_wrong_place_goes_on_from_the_server() {
        let (url, _) = scripted(|req| {
            let line = req.lines().next().unwrap_or("");
            if line.contains("?offset=10 ") {
                json(
                    409,
                    r#"{"error":"offset_mismatch","message":"Wrong place.","detail":{"offset":4}}"#,
                )
            } else if line.contains("?offset=4 ") {
                json(200, r#"{"upload_id":"u 1","offset":8,"chunk_size":8}"#)
            } else if line.starts_with("POST /api/v1/files/uploads/u%201/commit ") {
                json(200, r#"{"library_id":2,"path":"Trip/a (1).jpg"}"#)
            } else {
                json(
                    403,
                    r#"{"error":"read_only","message":"This library is read-only."}"#,
                )
            }
        })
        .await;
        let c = Client::new(&url, Some("t".into())).unwrap();
        assert_eq!(c.file_upload_chunk("u 1", 10, vec![1; 4]).await.unwrap(), 4);
        assert_eq!(c.file_upload_chunk("u 1", 4, vec![1; 4]).await.unwrap(), 8);
        assert!(c.file_upload_chunk("u 1", 99, vec![1; 4]).await.is_err());
        assert_eq!(
            c.file_upload_commit("u 1").await.unwrap().path,
            "Trip/a (1).jpg"
        );
    }

    #[tokio::test]
    async fn casting_gets_a_key_and_ends_it() {
        let (url, seen) = scripted(|req| {
            if req.starts_with("POST /api/v1/cast ") {
                json(200, r#"{"key":"k1","expires_at":86400}"#)
            } else if req.starts_with("DELETE /api/v1/cast ") {
                (204, Vec::new())
            } else {
                json(404, r#"{"error":"not_found","message":"No."}"#)
            }
        })
        .await;
        let c = Client::new(&url, Some("t".into())).unwrap();
        let k = c.cast_key().await.unwrap();
        assert_eq!((k.key.as_str(), k.expires_at), ("k1", 86400));
        c.end_cast().await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn pair_url_parses() {
        let (s, c) = parse_pair_url(
            "cloudform://pair?server=http%3A%2F%2F192.168.1.5%3A8420&code=ABCD-1234",
        )
        .unwrap();
        assert_eq!(s, "http://192.168.1.5:8420");
        assert_eq!(c, "ABCD-1234");
        assert!(parse_pair_url("https://example.com/?server=x&code=y").is_err());
        assert!(parse_pair_url("cloudform://pair?server=x").is_err());
    }

    #[test]
    fn pair_page_links_parse() {
        let ok = |link: &str| parse_pair_url(link).unwrap();
        assert_eq!(
            ok("http://192.168.1.5:8420/pair/ABCD-1234"),
            ("http://192.168.1.5:8420".into(), "ABCD-1234".into())
        );
        // Pasted with a space, a slash at the end, or something a chat app added.
        assert_eq!(
            ok(" https://photos.example.com/pair/ABCD-1234/?utm=x#y "),
            ("https://photos.example.com".into(), "ABCD-1234".into())
        );
        // The default port drops out, as the server's own address has it.
        assert_eq!(
            ok("https://example.com:443/pair/ABCD1234"),
            ("https://example.com".into(), "ABCD1234".into())
        );
    }

    #[test]
    fn other_links_say_what_they_are() {
        let msg = |link: &str| parse_pair_url(link).unwrap_err().to_string();
        assert!(msg("http://192.168.1.5:8420/app").contains("downloading the app"));
        assert!(msg("https://example.com/welcome/abc").contains("setup link"));
        assert!(msg("https://example.com/s/abc").contains("share link"));
        assert!(msg("https://example.com/pair").contains("no code"));
        assert!(msg("https://example.com/pair/AB%20CD").contains("damaged"));
        assert!(msg("trueform://pair?server=x&code=y").contains("TrueForm"));
        for bad in ["https://example.com/", "hello", "", "ABCD-1234"] {
            assert!(msg(bad).contains("Pair a phone"), "{bad}");
        }
    }
}
