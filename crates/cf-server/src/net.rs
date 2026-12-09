//! Who is calling: real client IP behind a trusted reverse proxy, and whether that counts as home.

use std::net::{IpAddr, SocketAddr};

use axum::extract::ConnectInfo;
use axum::http::HeaderMap;
use axum::http::request::Parts;
use ipnet::IpNet;

use crate::app::App;
use crate::db::now_ms;

#[derive(Debug, Clone, Copy)]
pub struct Client {
    pub ip: IpAddr,
    /// On a home network / VPN range.
    pub home: bool,
    /// The connection is HTTPS (directly or at the trusted proxy).
    pub https: bool,
}

fn nets(list: &[String]) -> Vec<IpNet> {
    list.iter()
        .filter_map(|s| {
            let s = s.trim();
            s.parse::<IpNet>()
                .ok()
                .or_else(|| s.parse::<IpAddr>().ok().map(IpNet::from))
        })
        .collect()
}

/// Whether `ip` is in any of these addresses or ranges (like `trusted_proxies`).
pub fn listed(list: &[String], ip: IpAddr) -> bool {
    let ip = canonical(ip);
    nets(list).iter().any(|n| n.contains(&ip))
}

fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

/// Resolves the caller. Forwarding headers are believed only from `trusted_proxies`; a request that
/// carries them from anyone else is treated as coming from outside (fail closed).
pub fn resolve(
    peer: IpAddr,
    headers: &HeaderMap,
    home_networks: &[String],
    trusted_proxies: &[String],
) -> (Client, bool) {
    let peer = canonical(peer);
    let trusted = nets(trusted_proxies);
    let home = nets(home_networks);
    let is_trusted = |ip: &IpAddr| trusted.iter().any(|n| n.contains(ip));
    let forwarded = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let has_fwd = forwarded.is_some()
        || headers.contains_key("forwarded")
        || headers.contains_key("x-real-ip");

    if is_trusted(&peer) {
        // Walk X-Forwarded-For right to left, skipping our own proxies.
        let mut ip = peer;
        if let Some(f) = forwarded {
            for hop in f.split(',').rev() {
                match hop.trim().parse::<IpAddr>() {
                    Ok(h) => {
                        ip = canonical(h);
                        if !is_trusted(&ip) {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        let https = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|p| p.eq_ignore_ascii_case("https"))
            .unwrap_or(false);
        let home = home.iter().any(|n| n.contains(&ip));
        return (Client { ip, home, https }, false);
    }
    if has_fwd {
        // An unknown proxy: we can't see the real client, so never treat it as home.
        return (
            Client {
                ip: peer,
                home: false,
                https: false,
            },
            true,
        );
    }
    (
        Client {
            ip: peer,
            home: home.iter().any(|n| n.contains(&peer)),
            https: false,
        },
        false,
    )
}

pub fn client(app: &App, parts: &Parts) -> Client {
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::from([127, 0, 0, 1]));
    let mut c = client_from(app, peer, &parts.headers);
    if parts.extensions.get::<crate::tls::DirectTls>().is_some() {
        c.https = true;
    }
    c
}

pub fn client_from(app: &App, peer: IpAddr, headers: &HeaderMap) -> Client {
    let s = app.settings.read().unwrap_or_else(|p| p.into_inner());
    let (c, untrusted) = resolve(peer, headers, &s.home_networks, &s.trusted_proxies);
    drop(s);
    if untrusted {
        *app.untrusted_proxy
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some((canonical(peer), now_ms()));
    }
    c
}

/// The address people use from outside (Settings → Network, or CloudForm's own HTTPS domain),
/// without a trailing slash.
pub fn public_url(app: &App) -> Option<String> {
    crate::tls::public_url(&app.settings())
}

/// Base URL for links (share links, QR codes): the configured public URL, else the request's host.
pub fn base_url(app: &App, headers: &HeaderMap, client: &Client) -> String {
    if let Some(u) = public_url(app) {
        return u;
    }
    let host = headers
        .get("x-forwarded-host")
        .filter(|_| client.https)
        .or_else(|| headers.get(axum::http::header::HOST))
        .and_then(|h| h.to_str().ok())
        .unwrap_or("localhost");
    format!("{}://{}", if client.https { "https" } else { "http" }, host)
}

/// Base URL for links other devices open (pairing QR codes, the app download, share links).
/// When no public address is set and the browser used `localhost`, phones can't reach that, so the
/// PC's LAN address is used instead.
pub fn link_base_url(app: &App, headers: &HeaderMap, client: &Client) -> String {
    let base = base_url(app, headers, client);
    let Ok(mut u) = url::Url::parse(&base) else {
        return base;
    };
    let loopback = match u.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    // Only offer the LAN address when the server actually listens on it.
    if !loopback || !app.listen.ip().is_unspecified() {
        return base;
    }
    match lan_ip() {
        Some(ip) if u.set_ip_host(ip).is_ok() => u.as_str().trim_end_matches('/').to_string(),
        _ => base,
    }
}

/// Every address phones can try: the public address (if set) and the home-network address.
pub fn alt_urls(app: &App) -> Vec<String> {
    let mut v = vec![];
    if let Some(u) = public_url(app) {
        v.push(u);
    }
    if app.listen.ip().is_unspecified()
        && let Some(ip) = lan_ip()
    {
        v.push(format!(
            "http://{}",
            std::net::SocketAddr::new(ip, app.listen.port())
        ));
    }
    v
}

/// Addresses that reach this server directly, without the reverse proxy: on the home network, then
/// on this PC itself. Admin pages open only from home, so the web app links here.
pub fn home_urls(app: &App) -> Vec<String> {
    let (ip, port) = (app.listen.ip(), app.listen.port());
    let mut v = vec![];
    if ip.is_unspecified() {
        if let Some(lan) = lan_ip() {
            v.push(format!("http://{}", std::net::SocketAddr::new(lan, port)));
        }
        v.push(format!("http://localhost:{port}"));
    } else if ip.is_loopback() {
        v.push(format!("http://localhost:{port}"));
    } else {
        v.push(format!("http://{}", std::net::SocketAddr::new(ip, port)));
    }
    v
}

/// This PC's address on the local network (the interface the default route uses). Nothing is sent:
/// connecting a UDP socket only asks the OS which source address it would use.
fn lan_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn defaults() -> Vec<String> {
        cf_proto::Settings::default().home_networks
    }

    #[test]
    fn listed_takes_addresses_ranges_and_mapped_v4() {
        let l = vec!["192.168.1.10".to_string(), "10.0.0.0/8".to_string()];
        assert!(listed(&l, "192.168.1.10".parse().unwrap()));
        assert!(listed(&l, "10.2.3.4".parse().unwrap()));
        assert!(listed(&l, "::ffff:192.168.1.10".parse().unwrap()));
        assert!(!listed(&l, "192.168.1.11".parse().unwrap()));
    }

    #[test]
    fn direct_lan_is_home() {
        let (c, u) = resolve(
            "192.168.1.20".parse().unwrap(),
            &HeaderMap::new(),
            &defaults(),
            &[],
        );
        assert!(c.home && !u);
        let (c, _) = resolve(
            "203.0.113.9".parse().unwrap(),
            &HeaderMap::new(),
            &defaults(),
            &[],
        );
        assert!(!c.home);
    }

    #[test]
    fn untrusted_proxy_fails_closed() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", HeaderValue::from_static("192.168.1.30"));
        let (c, u) = resolve("192.168.1.2".parse().unwrap(), &h, &defaults(), &[]);
        assert!(!c.home && u);
    }

    #[test]
    fn trusted_proxy_reveals_internet_client() {
        let mut h = HeaderMap::new();
        h.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 192.168.1.2"),
        );
        h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        let (c, u) = resolve(
            "192.168.1.2".parse().unwrap(),
            &h,
            &defaults(),
            &["192.168.1.2".into()],
        );
        assert_eq!(c.ip, "203.0.113.9".parse::<IpAddr>().unwrap());
        assert!(!c.home && c.https && !u);
        // Spoofed left-most entries don't matter: the right-most untrusted hop wins.
        let mut h = HeaderMap::new();
        h.insert(
            "x-forwarded-for",
            HeaderValue::from_static("192.168.1.50, 203.0.113.9"),
        );
        let (c, _) = resolve(
            "192.168.1.2".parse().unwrap(),
            &h,
            &defaults(),
            &["192.168.1.2".into()],
        );
        assert!(!c.home);
    }
}
