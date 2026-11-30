//! On Android, the phone trusts what Android trusts: its certificate store, including CAs the user
//! installed (the app's network security config allows them), checked by Android's own verifier.
//! The public roots built into the app are accepted too, so a certificate that works without the
//! platform check (Let's Encrypt behind a reverse proxy, say) keeps working if that check isn't
//! available. Other platforms (the CLI) use the built-in public roots only.

use std::sync::atomic::{AtomicBool, Ordering};

/// Set once Android has handed the platform verifier its context (see `cf-ffi`).
static PLATFORM_READY: AtomicBool = AtomicBool::new(false);

pub fn platform_ready() {
    PLATFORM_READY.store(true, Ordering::SeqCst);
}

#[cfg(not(target_os = "android"))]
pub fn configure(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    b
}

#[cfg(target_os = "android")]
pub fn configure(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    match PLATFORM_READY
        .load(Ordering::SeqCst)
        .then(android::config)
        .flatten()
    {
        Some(c) => b.use_preconfigured_tls(c),
        None => b,
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;

    use rustls::client::WebPkiServerVerifier;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};

    /// Trusted if Android's verifier or the built-in public roots say so.
    #[derive(Debug)]
    struct Either {
        platform: rustls_platform_verifier::Verifier,
        public: Arc<WebPkiServerVerifier>,
    }

    impl ServerCertVerifier for Either {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            intermediates: &[CertificateDer<'_>],
            server_name: &ServerName<'_>,
            ocsp: &[u8],
            now: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            let platform = catch_unwind(AssertUnwindSafe(|| {
                self.platform
                    .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            }));
            match platform {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(e)) => self
                    .public
                    .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
                    .map_err(|_| e),
                Err(_) => self.public.verify_server_cert(
                    end_entity,
                    intermediates,
                    server_name,
                    ocsp,
                    now,
                ),
            }
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            self.public.verify_tls12_signature(message, cert, dss)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            self.public.verify_tls13_signature(message, cert, dss)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.public.supported_verify_schemes()
        }
    }

    pub fn config() -> Option<ClientConfig> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let platform = rustls_platform_verifier::Verifier::new(provider.clone()).ok()?;
        let roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let public = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .ok()?;
        let mut c = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .ok()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Either { platform, public }))
            .with_no_client_auth();
        c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Some(c)
    }
}
