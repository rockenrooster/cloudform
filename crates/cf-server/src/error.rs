use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use cf_proto::{ApiError, codes};

/// An API error: HTTP status + stable code + plain-words message.
#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub detail: Option<serde_json::Value>,
}

pub type ApiResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            detail: None,
        }
    }
    pub fn with_detail(mut self, d: serde_json::Value) -> Self {
        self.detail = Some(d);
        self
    }
    pub fn bad(m: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, codes::BAD_REQUEST, m)
    }
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            codes::UNAUTHORIZED,
            "Please sign in.",
        )
    }
    pub fn forbidden(m: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, codes::FORBIDDEN, m)
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, codes::NOT_FOUND, m)
    }
    pub fn conflict(m: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, codes::CONFLICT, m)
    }
    /// Something on the PC that `what` names can't be moved or changed now: Windows keeps it as it is
    /// while another program has it open.
    pub fn open_elsewhere(what: &str) -> Self {
        Self::conflict(format!(
            "{what} is open in another program. Close it there, then try again."
        ))
    }
    pub fn home_only() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            codes::HOME_ONLY,
            "This page only works at home (on your home network or VPN).",
        )
    }
    pub fn read_only() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            codes::READ_ONLY,
            "That folder is read-only in CloudForm.",
        )
    }
    /// Files of an encrypted group that nobody in it has unlocked since the server started.
    pub fn locked() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            codes::READ_ONLY,
            crate::crypto::Locked.to_string(),
        )
    }
    pub fn rate_limited(secs: u64) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            codes::RATE_LIMITED,
            format!("Too many attempts. Try again in {}.", human_secs(secs)),
        )
        .with_detail(serde_json::json!({ "retry_after": secs }))
    }
    pub fn internal(m: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, codes::INTERNAL, m)
    }
}

fn human_secs(s: u64) -> String {
    if s < 90 {
        format!("{s} seconds")
    } else {
        format!("{} minutes", s.div_ceil(60))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = ApiError {
            error: self.code.to_string(),
            message: self.message,
            detail: self.detail,
        };
        (self.status, Json(body)).into_response()
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        // Typed errors raised deep inside blocking code travel through anyhow.
        match e.downcast::<AppError>() {
            Ok(a) => a,
            Err(e)
                if e.chain()
                    .filter_map(|x| x.downcast_ref::<std::io::Error>())
                    .any(crate::fsutil::in_use) =>
            {
                tracing::warn!("open in another program: {e:#}");
                AppError::open_elsewhere("That file")
            }
            Err(e) => {
                tracing::error!("internal error: {e:#}");
                AppError::internal(
                    "Something went wrong on the server. Details are in the server log.",
                )
            }
        }
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        anyhow::Error::from(e).into()
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        anyhow::Error::from(e).into()
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}
