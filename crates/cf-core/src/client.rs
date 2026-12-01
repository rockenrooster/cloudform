//! Typed HTTP client for the Cloudform API.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cf_proto::*;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::error::{CoreError, Result};

/// A request body that can be sent again to another address of the server.
enum Payload {
    None,
    Json(serde_json::Value),
    Bytes(bytes::Bytes),
}

/// API client. A server can have several addresses (home network, public HTTPS); when the current
/// one can't be reached, requests fail over to the next and stay there while it works.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    bases: Arc<Vec<Url>>,
    active: Arc<AtomicUsize>,
    token: Option<String>,
    /// App version name and code, reported on every request (heartbeat shows it in the web app).
    app: Option<(String, i64)>,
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
        })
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
        for k in 0..n {
            let i = (start + k) % n;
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
                    last = Some(e);
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(last
            .map(CoreError::from)
            .unwrap_or_else(|| CoreError::Network("no server address".into())))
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
        bytes: Vec<u8>,
    ) -> Result<UploadState> {
        let path = format!("/api/v1/backup/uploads/{upload_id}?offset={offset}");
        self.call(
            Method::PUT,
            &path,
            Payload::Bytes(bytes.into()),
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

    pub async fn search(&self, q: &str) -> Result<SearchResults> {
        self.get(&format!("/api/v1/search?q={}", url_escape(q)))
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

/// Parses `cloudform://pair?server=<url>&code=<code>` into (server url, code).
pub fn parse_pair_url(link: &str) -> Result<(String, String)> {
    let u = Url::parse(link.trim())
        .map_err(|_| CoreError::Other("That isn't a Cloudform pairing code.".into()))?;
    if u.scheme() != "cloudform" {
        return Err(CoreError::Other(
            "That isn't a Cloudform pairing code.".into(),
        ));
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
}
