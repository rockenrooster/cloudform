use cf_proto::codes;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("This phone isn't paired with a CloudForm server yet.")]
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
    /// The server's HTTPS certificate isn't trusted here; retrying won't help.
    #[error(
        "This phone doesn't trust the HTTPS certificate of {0}. Use one from a public authority \
         such as Let's Encrypt, or install your CA certificate on the phone."
    )]
    Untrusted(String),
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

    /// An upload chunk sent from the wrong place: where the server really is.
    pub fn server_offset(&self) -> Option<u64> {
        match self {
            CoreError::Api {
                code,
                detail: Some(d),
                ..
            } if code == codes::OFFSET_MISMATCH => d.get("offset").and_then(|v| v.as_u64()),
            _ => None,
        }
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
        match untrusted_certificate(&e) {
            Some(why) => CoreError::Untrusted(match e.url() {
                Some(u) => format!("{} ({why})", u.origin().ascii_serialization()),
                None => why,
            }),
            None => CoreError::Network(e.to_string()),
        }
    }
}

/// The certificate problem behind a failed request, if that's what it was.
fn untrusted_certificate(e: &(dyn std::error::Error + 'static)) -> Option<String> {
    let mut cur = Some(e);
    while let Some(err) = cur {
        if let Some(
            t @ (rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented),
        ) = err.downcast_ref::<rustls::Error>()
        {
            return Some(t.to_string());
        }
        // `io::Error::source` skips the error it wraps, so step into that instead.
        cur = match err.downcast_ref::<std::io::Error>() {
            Some(io) => io
                .get_ref()
                .map(|inner| inner as &(dyn std::error::Error + 'static)),
            None => err.source(),
        };
    }
    None
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Other(format!("unexpected server reply: {e}"))
    }
}

pub type Result<T, E = CoreError> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::untrusted_certificate;

    #[derive(Debug)]
    struct Outer(std::io::Error);
    impl std::fmt::Display for Outer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("request failed")
        }
    }
    impl std::error::Error for Outer {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn finds_certificate_errors_inside_io_errors() {
        // As reqwest reports it: io::Error(Other) around io::Error(InvalidData) around rustls.
        let tls = rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer);
        let e = Outer(std::io::Error::other(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            tls,
        )));
        assert!(untrusted_certificate(&e).unwrap().contains("UnknownIssuer"));
        let refused = Outer(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "refused",
        ));
        assert!(untrusted_certificate(&refused).is_none());
    }
}
