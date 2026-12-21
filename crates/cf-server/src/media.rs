//! Thumbnails, previews and originals. All decoding happens in isolated worker processes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Request, Response, StatusCode, header};
use cf_media::pool::WorkerPool;
use cf_media::worker::{Request as WReq, Response as WResp};
use cf_media::{MediaMeta, ThumbSpec};
use cf_proto::ThumbFormat;
use tower::ServiceExt;

use crate::app::{App, Paths};
use crate::crypto;

pub const PREVIEW_SIZES: [u32; 4] = [1080, 1600, 2160, 4096];
const WORKER_MEM_MB: u64 = 1536;

pub struct Media {
    /// Background work (scanner backlog).
    bg: WorkerPool,
    /// Requests a person is waiting on (a thumbnail not made yet, a preview).
    fg: WorkerPool,
    thumbs: PathBuf,
    previews: PathBuf,
    /// Plaintext copies of encrypted originals while a worker reads them (deleted right after).
    tmp: PathBuf,
}

/// A file a worker reads (the original, or a plaintext copy of a sealed one) or writes (a picture in
/// its place in the cache, or the plaintext of one that's to be sealed). Plaintext of an encrypted
/// group's photos is removed on drop.
struct Plain {
    path: PathBuf,
    temp: bool,
    group: Option<i64>,
}

impl Drop for Plain {
    fn drop(&mut self) {
        if self.temp {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// `file` itself, or a stand-in for it in `tmp` when it's (to be) sealed for a group.
fn plain_for(tmp: &Path, file: &Path, group: Option<i64>) -> Plain {
    let ext = file
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    Plain {
        path: match group {
            Some(_) => tmp.join(format!("{}{ext}", hex::encode(crypto::random::<8>()))),
            None => file.to_path_buf(),
        },
        temp: group.is_some(),
        group,
    }
}

fn plain_copy(tmp: &Path, src: &Path) -> std::io::Result<Plain> {
    let Some(h) = crypto::sealed(src)? else {
        return Ok(plain_for(tmp, src, None));
    };
    crypto::key_for(src, &h)?;
    std::fs::create_dir_all(tmp)?;
    let plain = plain_for(tmp, src, Some(h.group));
    crypto::open_file(src, &plain.path)?;
    Ok(plain)
}

pub fn ext(f: ThumbFormat) -> &'static str {
    match f {
        ThumbFormat::Webp => "webp",
        ThumbFormat::Jpeg => "jpg",
    }
}

fn content_type(f: ThumbFormat) -> &'static str {
    match f {
        ThumbFormat::Webp => "image/webp",
        ThumbFormat::Jpeg => "image/jpeg",
    }
}

impl Media {
    pub fn new(paths: &Paths, program: PathBuf) -> Self {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let bg_workers = (cores / 2).saturating_sub(1).clamp(1, 4);
        let args = vec!["worker".to_string()];
        Self {
            bg: WorkerPool::new(
                program.clone(),
                args.clone(),
                bg_workers,
                WORKER_MEM_MB,
                Duration::from_secs(120),
            ),
            fg: WorkerPool::new(program, args, 2, WORKER_MEM_MB, Duration::from_secs(60)),
            thumbs: paths.thumbs(),
            previews: paths.previews(),
            tmp: {
                let t = paths.cache.join("crypt-tmp");
                let _ = std::fs::remove_dir_all(&t);
                t
            },
        }
    }

    async fn plain(&self, src: &Path) -> Result<Plain> {
        let (tmp, src) = (self.tmp.clone(), src.to_path_buf());
        Ok(tokio::task::spawn_blocking(move || plain_copy(&tmp, &src)).await??)
    }

    /// Has a worker make a picture of `path` at `out`. `ask` words the request, given the files to
    /// read and to write.
    ///
    /// Pictures of sealed originals are sealed too, and never lie in the cache any other way: the
    /// worker writes to a stand-in, and once begun all of it is seen through, even when whoever
    /// asked is gone, so none of the plaintext stays behind.
    async fn make(
        &self,
        pool: &WorkerPool,
        path: &Path,
        out: &Path,
        ask: impl FnOnce(PathBuf, PathBuf) -> WReq,
    ) -> Result<WResp> {
        if let Some(d) = out.parent() {
            tokio::fs::create_dir_all(d).await?;
        }
        let src = self.plain(path).await?;
        let made = plain_for(&self.tmp, out, src.group);
        let req = ask(src.path.clone(), made.path.clone());
        let Some(g) = src.group else {
            return pool.call(req).await;
        };
        let (pool, out) = (pool.clone(), out.to_path_buf());
        tokio::spawn(async move {
            let r = pool.call(req).await;
            drop(src);
            let r = r?;
            if !matches!(r, WResp::Error { .. }) {
                tokio::task::spawn_blocking(move || {
                    crate::private::seal_output(&made.path, &out, g)
                })
                .await??;
            }
            Ok(r)
        })
        .await?
    }

    pub fn thumb_path(&self, uid: &str, f: ThumbFormat) -> PathBuf {
        self.thumbs
            .join(&uid[..2.min(uid.len())])
            .join(format!("{uid}.{}", ext(f)))
    }

    pub fn preview_path(&self, uid: &str, size: u32, v: u32, f: ThumbFormat) -> PathBuf {
        self.previews
            .join(size.to_string())
            .join(&uid[..2.min(uid.len())])
            .join(format!("{uid}-{v}.{}", ext(f)))
    }

    /// Metadata of a file (used at backup commit to pick the year folder). `None` if unreadable.
    pub async fn probe(&self, path: &Path) -> Option<MediaMeta> {
        let src = self.plain(path).await.ok()?;
        match self
            .fg
            .call(WReq::Probe {
                path: src.path.clone(),
            })
            .await
        {
            Ok(WResp::Probed { meta }) => Some(meta),
            Ok(WResp::Error { message }) => {
                tracing::debug!("probe {}: {message}", path.display());
                None
            }
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("probe {}: {e:#}", path.display());
                None
            }
        }
    }

    /// Metadata + grid thumbnail + thumbhash.
    pub async fn process(
        &self,
        path: &Path,
        spec: ThumbSpec,
        out: &Path,
        interactive: bool,
    ) -> Result<(MediaMeta, Option<String>)> {
        let pool = if interactive { &self.fg } else { &self.bg };
        let ask = |path, out| WReq::Process {
            path,
            grid: spec,
            out,
        };
        match self.make(pool, path, out, ask).await? {
            WResp::Processed { meta, thumbhash } => Ok((meta, thumbhash)),
            WResp::Error { message } => bail!(message),
            other => bail!("unexpected worker reply {other:?}"),
        }
    }

    pub async fn render(&self, path: &Path, spec: ThumbSpec, out: &Path) -> Result<()> {
        let ask = |path, out| WReq::Render { path, spec, out };
        match self.make(&self.fg, path, out, ask).await? {
            WResp::Rendered => Ok(()),
            WResp::Error { message } => bail!(message),
            other => bail!("unexpected worker reply {other:?}"),
        }
    }
}

/// Serves a cached thumbnail or preview file: immutable, since its URL carries the version.
pub async fn serve_cached(path: &Path, f: ThumbFormat) -> Response<Body> {
    cached(path, f)
        .await
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response_body())
}

/// Like [`serve_cached`]; None when there's no such file yet.
pub async fn cached(path: &Path, f: ThumbFormat) -> Option<Response<Body>> {
    let p = path.to_path_buf();
    let r = match tokio::task::spawn_blocking(move || crypto::read(&p))
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)))
    {
        Err(e) if crypto::is_locked(&e) => locked_image(),
        Ok(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, content_type(f))
            .header(
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            )
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(Body::from(bytes))
            .unwrap(),
        Err(_) => return None,
    };
    Some(r)
}

/// Stands in for a thumbnail whose group is locked (not cached, so the real one shows later).
pub fn locked_image() -> Response<Body> {
    // A PNG (phones can't show SVG): a padlock on a dark tile.
    const PNG: &[u8] = include_bytes!("../assets/locked.png");
    Response::builder()
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header("x-cloudform-locked", "1")
        .body(Body::from(PNG))
        .unwrap()
}

trait IntoBodyResponse {
    fn into_response_body(self) -> Response<Body>;
}

impl IntoBodyResponse for StatusCode {
    fn into_response_body(self) -> Response<Body> {
        Response::builder()
            .status(self)
            .body(Body::empty())
            .unwrap()
    }
}

/// Serves an original with Range support. Never rendered as HTML: nosniff, media types only,
/// attachment unless it is an image or video.
pub async fn serve_original(
    path: &Path,
    req_headers: &HeaderMap,
    download: bool,
    file_name: &str,
) -> Response<Body> {
    let p = path.to_path_buf();
    match tokio::task::spawn_blocking(move || crypto::opener(&p)).await {
        Ok(Ok(Some((f, o)))) => {
            return serve_sealed(path, f, o, vec![], req_headers, download, file_name);
        }
        Ok(Err(e)) if crypto::is_locked(&e) => return locked_original(),
        _ => {}
    }
    let mut req = Request::builder().uri("/").body(Body::empty()).unwrap();
    for h in [
        header::RANGE,
        header::IF_RANGE,
        header::IF_NONE_MATCH,
        header::IF_MODIFIED_SINCE,
    ] {
        if let Some(v) = req_headers.get(&h) {
            req.headers_mut().insert(h, v.clone());
        }
    }
    let (mime, inline_ok) = served_type(path);
    let svc = tower_http::services::ServeFile::new_with_mime(
        path,
        &mime
            .parse()
            .unwrap_or(mime_guess::mime::APPLICATION_OCTET_STREAM),
    );
    let resp = match svc.oneshot(req).await {
        Ok(r) => r.map(Body::new),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response_body(),
    };
    let mut resp = resp;
    let h = resp.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        disposition(download || !inline_ok, file_name),
    );
    if !download && inline_ok {
        sandbox(h, &mime);
    }
    resp
}

/// What to send a file as, and whether a browser may show it in a tab. Pictures (not SVG, which
/// can carry scripts), video, audio and PDF show as they are, and text kinds as plain text;
/// anything else, HTML included, only ever downloads.
pub fn served_type(path: &Path) -> (String, bool) {
    let mime = match cf_media::mime_for(path) {
        "application/octet-stream" => mime_guess::from_path(path)
            .first_or_octet_stream()
            .essence_str()
            .to_string(),
        m => m.to_string(),
    };
    match mime.as_str() {
        "image/svg+xml" => (mime, false),
        m if m.starts_with("image/")
            || m.starts_with("video/")
            || m.starts_with("audio/")
            || m == "application/pdf" =>
        {
            (mime, true)
        }
        m if (m.starts_with("text/") && m != "text/html") || m == "application/json" => {
            ("text/plain; charset=utf-8".into(), true)
        }
        _ => (mime, false),
    }
}

/// A file shown in a tab never runs as one of CloudForm's pages: no scripts, no forms, its own
/// origin. PDFs are left out (browsers won't show a PDF in a sandbox); their viewers don't run a
/// document's scripts with the site's rights.
fn sandbox(h: &mut HeaderMap, mime: &str) {
    if mime != "application/pdf" {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "sandbox; default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'",
            ),
        );
    }
}

fn locked_original() -> Response<Body> {
    Response::builder()
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(crypto::Locked.to_string()))
        .unwrap()
}

/// An original without its location (share links that hide it), encrypted or not.
pub async fn serve_without_location(
    path: &Path,
    req_headers: &HeaderMap,
    download: bool,
    name: &str,
) -> Response<Body> {
    type Sealed = Option<(std::fs::File, crypto::Opener, Vec<cf_media::Patch>)>;
    let p = path.to_path_buf();
    let r = tokio::task::spawn_blocking(move || -> std::io::Result<Sealed> {
        let Some((f, o)) = crypto::opener(&p)? else {
            return Ok(None);
        };
        let patches =
            cf_media::gps_patches_from(&mut crypto::PlainReader::new(f, o)).unwrap_or_default();
        let (f, o) = crypto::opener(&p)?.ok_or_else(|| std::io::Error::other("changed"))?;
        Ok(Some((f, o, patches)))
    })
    .await
    .unwrap_or_else(|e| Err(std::io::Error::other(e)));
    match r {
        Ok(Some((f, o, patches))) => serve_sealed(path, f, o, patches, req_headers, download, name),
        Ok(None) => {
            let p2 = path.to_path_buf();
            let patches =
                tokio::task::spawn_blocking(move || cf_media::gps_patches(&p2).unwrap_or_default())
                    .await
                    .unwrap_or_default();
            serve_patched(path, patches, req_headers, download, name).await
        }
        Err(e) if crypto::is_locked(&e) => locked_original(),
        Err(_) => StatusCode::NOT_FOUND.into_response_body(),
    }
}

/// An encrypted original, decrypted chunk by chunk as it's sent; Range requests (video seeking)
/// read only the chunks they need. `patches` (location removal) apply to the plaintext.
fn serve_sealed(
    path: &Path,
    f: std::fs::File,
    o: crypto::Opener,
    patches: Vec<cf_media::Patch>,
    req_headers: &HeaderMap,
    download: bool,
    name: &str,
) -> Response<Body> {
    let len = o.header().len;
    let (start, end, partial) = match parse_range(req_headers.get(header::RANGE), len) {
        Some(Ok((s, e))) => (s, e, true),
        Some(Err(())) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(Body::empty())
                .unwrap();
        }
        None => (0, len.saturating_sub(1), false),
    };
    let total = if len == 0 { 0 } else { end - start + 1 };
    let (mime, inline_ok) = served_type(path);
    let o = Arc::new(o);
    let patches = Arc::new(patches);
    let cs = crypto::CHUNK as u64;
    let stream = futures::stream::unfold((Some(f), start), move |(f, pos)| {
        let (o, patches) = (o.clone(), patches.clone());
        async move {
            let mut f = f?;
            if total == 0 || pos > end {
                return None;
            }
            let to = ((pos / cs + 1) * cs - 1).min(end);
            let r = tokio::task::spawn_blocking(move || {
                let mut out = Vec::with_capacity((to - pos + 1) as usize);
                o.range(&mut f, pos, to, |b| {
                    out.extend_from_slice(b);
                    Ok(())
                })
                .map(|_| (f, out))
            })
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)));
            Some(match r {
                Ok((f, mut out)) => {
                    for p in patches.iter() {
                        p.apply(&mut out, pos);
                    }
                    (Ok(bytes::Bytes::from(out)), (Some(f), to + 1))
                }
                Err(e) => (Err(e), (None, end + 1)),
            })
        }
    });
    let mut b = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, &mime)
        .header(header::CONTENT_LENGTH, total)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .header(
            header::CONTENT_DISPOSITION,
            disposition(download || !inline_ok, name),
        );
    if partial {
        b = b.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    let mut r = b.body(Body::from_stream(stream)).unwrap();
    if !download && inline_ok {
        sandbox(r.headers_mut(), &mime);
    }
    r
}

pub fn disposition(attachment: bool, name: &str) -> HeaderValue {
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || ".-_ ()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let enc = url::form_urlencoded::byte_serialize(name.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let kind = if attachment { "attachment" } else { "inline" };
    HeaderValue::from_str(&format!(
        "{kind}; filename=\"{ascii}\"; filename*=UTF-8''{enc}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

/// Streams a file with location patches applied (share links without "show location").
pub async fn serve_patched(
    path: &Path,
    patches: Vec<cf_media::Patch>,
    req_headers: &HeaderMap,
    download: bool,
    name: &str,
) -> Response<Body> {
    use tokio::io::AsyncSeekExt;
    let Ok(mut f) = tokio::fs::File::open(path).await else {
        return StatusCode::NOT_FOUND.into_response_body();
    };
    let len = match f.metadata().await {
        Ok(m) => m.len(),
        Err(_) => return StatusCode::NOT_FOUND.into_response_body(),
    };
    let (start, end, partial) = match parse_range(req_headers.get(header::RANGE), len) {
        Some(Ok((s, e))) => (s, e, true),
        Some(Err(())) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(Body::empty())
                .unwrap();
        }
        None => (0, len.saturating_sub(1), false),
    };
    if len > 0 && f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response_body();
    }
    let total = if len == 0 { 0 } else { end - start + 1 };
    let patches = Arc::new(patches);
    let stream = async_stream(f, start, total, patches);
    let mime = cf_media::mime_for(path);
    let mut b = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, total)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .header(header::CONTENT_DISPOSITION, disposition(download, name));
    if partial {
        b = b.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    b.body(Body::from_stream(stream)).unwrap()
}

fn async_stream(
    f: tokio::fs::File,
    start: u64,
    total: u64,
    patches: Arc<Vec<cf_media::Patch>>,
) -> impl futures::Stream<Item = std::io::Result<bytes::Bytes>> {
    use tokio::io::AsyncReadExt;
    futures::stream::unfold((f, start, total), move |(mut f, pos, left)| {
        let patches = patches.clone();
        async move {
            if left == 0 {
                return None;
            }
            let n = left.min(256 * 1024) as usize;
            let mut buf = vec![0u8; n];
            match f.read_exact(&mut buf).await {
                Ok(_) => {
                    for p in patches.iter() {
                        p.apply(&mut buf, pos);
                    }
                    Some((
                        Ok(bytes::Bytes::from(buf)),
                        (f, pos + n as u64, left - n as u64),
                    ))
                }
                Err(e) => Some((Err(e), (f, pos, 0))),
            }
        }
    })
}

/// Parses a single `bytes=a-b` range. `None` = no/ignored header, `Err` = unsatisfiable.
pub fn parse_range(h: Option<&HeaderValue>, len: u64) -> Option<Result<(u64, u64), ()>> {
    let s = h?.to_str().ok()?.strip_prefix("bytes=")?;
    if s.contains(',') {
        return None;
    }
    let (a, b) = s.split_once('-')?;
    if len == 0 {
        return Some(Err(()));
    }
    let r = match (a.trim(), b.trim()) {
        ("", suffix) => {
            let n: u64 = suffix.parse().ok()?;
            if n == 0 {
                return Some(Err(()));
            }
            (len.saturating_sub(n), len - 1)
        }
        (a, "") => (a.parse().ok()?, len - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(len - 1)),
    };
    if r.0 > r.1 || r.0 >= len {
        Some(Err(()))
    } else {
        Some(Ok(r))
    }
}

/// Thumbnail version: changes when the file or the thumbnail settings change.
pub fn thumb_version(uid: &str, size: u64, mtime: i64, generation: u32) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(uid.as_bytes());
    h.update(&size.to_le_bytes());
    h.update(&mtime.to_le_bytes());
    h.update(&generation.to_le_bytes());
    (h.finalize() & 0x7fff_ffff).max(1)
}

/// Picks the smallest standard preview at least `want` px (capped at the largest).
pub fn preview_size(want: u32) -> u32 {
    *PREVIEW_SIZES.iter().find(|s| **s >= want).unwrap_or(&4096)
}

pub fn spec(app: &Arc<App>, max_px: u32) -> ThumbSpec {
    let t = app.settings().thumbs;
    ThumbSpec {
        max_px,
        format: t.format,
        quality: t.quality,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_safe_kinds_show_in_a_tab() {
        let t = |n: &str| super::served_type(std::path::Path::new(n));
        assert_eq!(t("a.jpg"), ("image/jpeg".to_string(), true));
        assert!(t("a.mp4").1 && t("a.mp3").1 && t("a.pdf").1);
        // Scripts can ride in these: they only ever download.
        assert!(!t("a.svg").1);
        assert!(!t("a.html").1 && !t("a.htm").1);
        assert!(!t("a.exe").1 && !t("a.docx").1);
        // Text kinds show as plain text, so nothing in them runs.
        assert_eq!(
            t("notes.txt"),
            ("text/plain; charset=utf-8".to_string(), true)
        );
        assert_eq!(t("data.json").0, "text/plain; charset=utf-8");
        assert_eq!(t("page.css").0, "text/plain; charset=utf-8");
    }

    use super::*;

    #[test]
    fn ranges_parse() {
        let h = |s: &'static str| HeaderValue::from_static(s);
        assert_eq!(parse_range(Some(&h("bytes=0-99")), 1000), Some(Ok((0, 99))));
        assert_eq!(
            parse_range(Some(&h("bytes=900-")), 1000),
            Some(Ok((900, 999)))
        );
        assert_eq!(
            parse_range(Some(&h("bytes=-100")), 1000),
            Some(Ok((900, 999)))
        );
        assert_eq!(
            parse_range(Some(&h("bytes=990-2000")), 1000),
            Some(Ok((990, 999)))
        );
        assert_eq!(parse_range(Some(&h("bytes=2000-")), 1000), Some(Err(())));
        assert_eq!(parse_range(None, 1000), None);
        assert_eq!(preview_size(1200), 1600);
        assert_eq!(preview_size(9000), 4096);
    }
}
