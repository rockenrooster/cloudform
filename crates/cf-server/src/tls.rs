//! Built-in HTTPS, when Settings → Network says CloudForm (not a reverse proxy) handles the
//! certificate: a free Let's Encrypt certificate, validated with TLS-ALPN-01 on the HTTPS port
//! itself (so only that one port needs forwarding) and renewed by itself. The plain-HTTP listener
//! keeps serving the home network (and a reverse proxy, in the other setup) as before.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use cf_proto::{HttpsProvider, HttpsSettings, Level};
use futures::StreamExt;
use rustls_acme::caches::DirCache;
use rustls_acme::{AcmeConfig, EventOk};
use tokio_util::sync::CancellationToken;

use crate::app::App;
use crate::db::now_ms;

/// Marks requests that arrived over the built-in HTTPS listener.
#[derive(Clone, Copy)]
pub struct DirectTls;

#[derive(Debug, Default, Clone)]
pub struct TlsStatus {
    /// When a certificate was last put in service (from the cache or freshly issued).
    pub cert_at: Option<i64>,
    pub error: Option<(i64, String)>,
}

/// Runs the HTTPS listener while it's turned on, restarting it when its settings change.
pub fn start(app: &Arc<App>) {
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            let cfg = app.settings().https;
            let stop = app.shutdown.child_token();
            *app.tls.lock().unwrap_or_else(|p| p.into_inner()) = TlsStatus::default();
            if builtin(&cfg) {
                run(&app, &cfg, stop.clone());
            } else {
                app.resolve_alert("https").await;
            }
            loop {
                // Register before checking, so a save between the check and the wait isn't missed.
                let changed = app.settings_changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if app.settings().https != cfg {
                    break;
                }
                tokio::select! {
                    _ = changed => {}
                    _ = app.shutdown.cancelled() => return,
                }
            }
            stop.cancel();
            // Give the old listener a moment to let go of the port.
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

fn fail(app: &Arc<App>, msg: String) {
    tracing::warn!("HTTPS: {msg}");
    app.tls.lock().unwrap_or_else(|p| p.into_inner()).error = Some((now_ms(), msg));
}

fn run(app: &Arc<App>, cfg: &HttpsSettings, stop: CancellationToken) {
    let domain = cfg.domain.trim().to_ascii_lowercase();
    let contact: Vec<String> = Some(cfg.email.trim())
        .filter(|e| !e.is_empty())
        .map(|e| format!("mailto:{e}"))
        .into_iter()
        .collect();
    let acme = AcmeConfig::new([domain.clone()])
        .contact(contact)
        .cache(DirCache::new(app.paths.data.join("acme")));
    let acme = match cfg
        .acme_directory
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        Some(d) => acme.directory(d),
        None => acme.directory_lets_encrypt(true),
    };
    let mut state = acme.state();
    let mut tls = (*state.default_rustls_config()).clone();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let acceptor = state.axum_acceptor(Arc::new(tls));

    // The certificate work happens while this stream is polled.
    let (a, s, d) = (app.clone(), stop.clone(), domain.clone());
    tokio::spawn(async move {
        loop {
            let ev = tokio::select! {
                ev = state.next() => ev,
                _ = s.cancelled() => break,
            };
            match ev {
                Some(Ok(EventOk::DeployedCachedCert | EventOk::DeployedNewCert)) => {
                    tracing::info!("HTTPS: certificate for {d} in service");
                    {
                        let mut t = a.tls.lock().unwrap_or_else(|p| p.into_inner());
                        t.cert_at = Some(now_ms());
                        t.error = None;
                    }
                    a.resolve_alert("https").await;
                }
                Some(Ok(ok)) => tracing::debug!("HTTPS: {ok:?}"),
                Some(Err(e)) => {
                    fail(&a, format!("{e}"));
                    a.raise_alert(
                        "https",
                        None,
                        Level::Error,
                        "HTTPS certificate",
                        &format!("Couldn't get or renew the certificate for {d}: {e}. Check that {d} points at your home's public address and that port 443 is forwarded to this PC. CloudForm keeps retrying."),
                    )
                    .await;
                }
                None => break,
            }
        }
    });

    // A test server on 127.0.0.1 keeps to this PC here too (no question from Windows Firewall).
    let ip = match cfg!(debug_assertions) && app.listen.ip().is_loopback() {
        true => Ipv4Addr::LOCALHOST,
        false => Ipv4Addr::UNSPECIFIED,
    };
    let addr = SocketAddr::from((ip, cfg.port));
    let handle = axum_server::Handle::new();
    let h = handle.clone();
    tokio::spawn(async move {
        stop.cancelled().await;
        h.graceful_shutdown(Some(Duration::from_secs(10)));
    });
    let router = crate::api::router(app.clone()).layer(Extension(DirectTls));
    let a = app.clone();
    tokio::spawn(async move {
        tracing::info!(
            "HTTPS: listening on https://{domain} (port {})",
            addr.port()
        );
        let r = axum_server::bind(addr)
            .acceptor(acceptor)
            .handle(handle)
            .serve(router.into_make_service_with_connect_info::<SocketAddr>())
            .await;
        if let Err(e) = r {
            fail(&a, format!("can't listen on port {}: {e}", addr.port()));
            a.raise_alert(
                "https",
                None,
                Level::Error,
                "HTTPS certificate",
                &format!(
                    "CloudForm can't listen on port {}: {e}. Another program may be using it.",
                    addr.port()
                ),
            )
            .await;
        }
    });
}

/// CloudForm serves HTTPS itself.
pub fn builtin(h: &HttpsSettings) -> bool {
    h.provider == HttpsProvider::Cloudform && !h.domain.trim().is_empty()
}

/// The address people outside use: the public address, else the built-in HTTPS domain.
pub fn public_url(s: &cf_proto::Settings) -> Option<String> {
    if let Some(u) = s
        .public_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        return Some(u.trim_end_matches('/').to_string());
    }
    let h = &s.https;
    let domain = h.domain.trim();
    builtin(h).then(|| match h.port {
        443 => format!("https://{domain}"),
        p => format!("https://{domain}:{p}"),
    })
}

/// A host name Let's Encrypt can issue for: letters, digits and hyphens, with at least one dot.
pub fn valid_domain(d: &str) -> bool {
    let d = d.trim();
    d.len() <= 253
        && d.contains('.')
        && d.parse::<std::net::IpAddr>().is_err()
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_and_public_url() {
        assert!(valid_domain("photos.example.com"));
        assert!(!valid_domain("localhost"));
        assert!(!valid_domain("192.168.1.2"));
        assert!(!valid_domain("bad_name.example.com"));
        assert!(!valid_domain("-x.example.com"));
        let mut s = cf_proto::Settings::default();
        assert_eq!(public_url(&s), None);
        s.https.domain = "photos.example.com".into();
        assert_eq!(public_url(&s), None, "a reverse proxy is the default");
        s.https.provider = HttpsProvider::Cloudform;
        assert_eq!(
            public_url(&s).as_deref(),
            Some("https://photos.example.com")
        );
        s.https.port = 8443;
        assert_eq!(
            public_url(&s).as_deref(),
            Some("https://photos.example.com:8443")
        );
        s.public_url = Some("https://proxy.example.com/".into());
        assert_eq!(public_url(&s).as_deref(), Some("https://proxy.example.com"));
    }
}
