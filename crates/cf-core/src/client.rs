//! Typed HTTP client for the Cloudform API.

use std::path::Path;
use std::time::Duration;

use cf_proto::*;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::error::{CoreError, Result};

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    token: Option<String>,
    /// App version name and code, reported on every request (heartbeat shows it in the web app).
    app: Option<(String, i64)>,
}

impl Client {
    pub fn new(base_url: &str, token: Option<String>) -> Result<Self> {
        let mut base = Url::parse(base_url.trim()).map_err(|e| {
            CoreError::Other(format!("That server address doesn't look right ({e})."))
        })?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(CoreError::Other(
                "Server address must start with http:// or https://".into(),
            ));
        }
        base.set_path("/");
        base.set_query(None);
        base.set_fragment(None);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "x-cloudform",
            reqwest::header::HeaderValue::from_static("1"),
        );
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(120))
            .user_agent(concat!("cloudform-core/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base,
            token,
            app: None,
        })
    }

    pub fn with_app(mut self, version: &str, code: i64) -> Self {
        self.app = Some((version.to_string(), code));
        self
    }

    pub fn base_url(&self) -> String {
        self.base.as_str().trim_end_matches('/').to_string()
    }

    pub fn with_token(&self, token: Option<String>) -> Self {
        Self {
            http: self.http.clone(),
            base: self.base.clone(),
            token,
            app: self.app.clone(),
        }
    }

    fn url(&self, path: &str) -> Result<Url> {
        self.base
            .join(path.trim_start_matches('/'))
            .map_err(|e| CoreError::Other(e.to_string()))
    }

    fn req(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let mut rb = self.http.request(method, self.url(path)?);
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

    async fn send(rb: RequestBuilder) -> Result<reqwest::Response> {
        let resp = rb.send().await?;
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

    async fn json<T: DeserializeOwned>(rb: RequestBuilder) -> Result<T> {
        let resp = Self::send(rb.timeout(Duration::from_secs(60))).await?;
        Ok(resp.json::<T>().await?)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Self::json(self.req(Method::GET, path)?).await
    }

    async fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> Result<T> {
        Self::json(self.req(Method::POST, path)?.json(body)).await
    }

    async fn post_empty(&self, path: &str) -> Result<()> {
        Self::send(self.req(Method::POST, path)?).await.map(|_| ())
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
        let rb = self
            .req(
                Method::PUT,
                &format!("/api/v1/backup/uploads/{upload_id}?offset={offset}"),
            )?
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .timeout(Duration::from_secs(300))
            .body(bytes);
        Ok(Self::send(rb).await?.json().await?)
    }

    pub async fn upload_commit(&self, upload_id: &str) -> Result<CommitResult> {
        let rb = self
            .req(
                Method::POST,
                &format!("/api/v1/backup/uploads/{upload_id}/commit"),
            )?
            .timeout(Duration::from_secs(600));
        Ok(Self::send(rb).await?.json().await?)
    }

    pub async fn verify(&self, items: Vec<VerifyItem>) -> Result<VerifyResponse> {
        let rb = self
            .req(Method::POST, "/api/v1/backup/verify")?
            .json(&VerifyRequest { items })
            .timeout(Duration::from_secs(900));
        Ok(Self::send(rb).await?.json().await?)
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
        Self::send(self.req(m, &format!("/api/v1/favorites/{}", url_escape(uid)))?)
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

    /// Streams `path` (absolute URL path on this server) to `dest`, then checks its BLAKE3.
    /// Writes to `dest.part` first, so a half download is never mistaken for a whole one.
    pub async fn download_verified(
        &self,
        path: &str,
        dest: &Path,
        expected_blake3: &str,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<()> {
        let rb = self
            .req(Method::GET, path)?
            .timeout(Duration::from_secs(3600));
        let mut resp = Self::send(rb).await?;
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

/// Percent-encodes a query or path component.
pub fn url_escape(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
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
    use super::*;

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
