//! The SvelteKit web app, embedded in the binary so server and web app always match.

use std::sync::OnceLock;

use axum::body::Body;
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use rust_embed::RustEmbed;
use sha2::{Digest, Sha256};

#[derive(RustEmbed)]
#[folder = "../../web/build"]
#[allow_missing = true]
struct Assets;

/// Strict CSP: scripts only from this server plus the hashes of the app's own inline bootstrap.
fn csp() -> &'static str {
    static CSP: OnceLock<String> = OnceLock::new();
    CSP.get_or_init(|| {
        let mut hashes = String::new();
        if let Some(f) = Assets::get("index.html") {
            let html = String::from_utf8_lossy(&f.data);
            let mut rest = html.as_ref();
            while let Some(i) = rest.find("<script") {
                let after = &rest[i..];
                let Some(open_end) = after.find('>') else { break };
                let tag = &after[..open_end];
                let body_start = &after[open_end + 1..];
                let Some(close) = body_start.find("</script>") else { break };
                if !tag.contains("src=") {
                    let digest = Sha256::digest(&body_start.as_bytes()[..close]);
                    hashes.push_str(&format!(" 'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(digest)));
                }
                rest = &body_start[close..];
            }
        }
        format!(
            "default-src 'self'; script-src 'self'{hashes}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
             media-src 'self' blob:; connect-src 'self'; font-src 'self' data:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'"
        )
    })
}

pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(cf_proto::ApiError {
                error: "not_found".into(),
                message: "No such API route.".into(),
                detail: None,
            }),
        )
            .into_response();
    }
    let (file, name, fallback) = match Assets::get(path).filter(|_| !path.is_empty()) {
        Some(f) => (Some(f), path.to_string(), false),
        None => (Assets::get("index.html"), "index.html".to_string(), true),
    };
    let Some(file) = file else {
        return (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            "<!doctype html><title>CloudForm</title><p style=\"font-family:sans-serif\">The web app isn't built into this binary. Run <code>npm run build</code> in <code>web/</code> and rebuild.</p>",
        )
            .into_response();
    };
    let mime = mime_guess::from_path(&name).first_or_octet_stream();
    // Release builds embed the files: sent straight from the binary, never copied.
    let mut r = Response::new(Body::from(file.data));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime.as_ref())
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    let cache = if name.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if (fallback || name.ends_with(".html"))
        && let Ok(v) = HeaderValue::from_str(csp())
    {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    r
}
