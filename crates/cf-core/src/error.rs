use cf_proto::codes;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("This phone isn't paired with a Cloudform server yet.")]
    NotPaired,
    /// The server answered with an error body.
    #[error("{message}")]
    Api {
        status: u16,
        code: String,
        message: String,
        detail: Option<serde_json::Value>,
    },
    #[error("Can't reach the server: {0}")]
    Network(String),
    #[error("{0}")]
    Io(String),
    #[error("{0}")]
    Other(String),
    #[error("Stopped.")]
    Cancelled,
    /// The local file disappeared before it could be read (deleted on the phone).
    #[error("File is gone: {0}")]
    Gone(String),
}

impl CoreError {
    pub fn code(&self) -> Option<&str> {
        match self {
            CoreError::Api { code, .. } => Some(code.as_str()),
            _ => None,
        }
    }

    pub fn is(&self, c: &str) -> bool {
        self.code() == Some(c)
    }

    /// Errors that pause the whole backup run until something on the PC changes.
    pub fn pauses_backup(&self) -> bool {
        self.is(codes::LIBRARY_OFFLINE) || self.is(codes::DISK_FULL) || self.is(codes::READ_ONLY)
    }

    pub fn is_unauthorized(&self) -> bool {
        matches!(self, CoreError::Api { status: 401, .. })
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::NotFound {
            CoreError::Gone(e.to_string())
        } else {
            CoreError::Io(e.to_string())
        }
    }
}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        CoreError::Other(format!("local database: {e}"))
    }
}

impl From<reqwest::Error> for CoreError {
    fn from(e: reqwest::Error) -> Self {
        CoreError::Network(e.to_string())
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Other(format!("unexpected server reply: {e}"))
    }
}

pub type Result<T, E = CoreError> = std::result::Result<T, E>;
