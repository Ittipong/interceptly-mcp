//! Keeps other devices on the network away from this computer's own services.
//!
//! In network mode a phone can ask the proxy for any URL. A request for
//! `localhost` or `127.0.0.1` is refused up front, but a name can resolve to a
//! public address when it is checked and to `127.0.0.1` a moment later, when the
//! proxy connects (DNS rebinding). So the check is repeated where the connection
//! is made:
//!
//! - Plain HTTP and HTTPS go through [`GuardedResolver`], which refuses to hand
//!   out a local address for any name a network device has asked for.
//! - `ws://` connections are made by a library with its own DNS lookup, so the
//!   request is pointed at the exact address that was checked ([`pin_to_checked_address`]).
//! - `https://` and `wss://` are also protected by certificate checks: a service on
//!   this computer cannot show a trusted certificate for someone else's domain.

use std::collections::HashSet;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use hudsucker::hyper::Uri;
use hudsucker::hyper_util::client::legacy::connect::HttpConnector;
use hudsucker::hyper_util::client::legacy::connect::dns::Name;
use hudsucker::rustls::ClientConfig;
use hudsucker::rustls::crypto::aws_lc_rs;
use hyper_rustls::{ConfigBuilderExt, HttpsConnector};

use crate::upstream::{SharedUpstream, UpstreamConnector};

/// After this many names, every name is treated as one a device asked for,
/// so flooding the list cannot push older names out of it.
const MAX_REMEMBERED: usize = 50_000;

/// Host names that devices other than this computer have asked the proxy for.
#[derive(Clone, Default)]
pub(crate) struct LanHosts(Arc<Mutex<LanHostsInner>>);

#[derive(Default)]
struct LanHostsInner {
    names: HashSet<String>,
    all: bool,
}

impl LanHosts {
    pub(crate) fn remember(&self, host: &str) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if inner.all {
            return;
        }
        if inner.names.len() >= MAX_REMEMBERED {
            inner.all = true;
            inner.names = HashSet::new();
            return;
        }
        inner.names.insert(normalize(host));
    }

    pub(crate) fn covers(&self, host: &str) -> bool {
        let inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.all || inner.names.contains(&normalize(host))
    }
}

fn normalize(host: &str) -> String {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

/// DNS for the proxy's upstream connections. Names a network device asked for
/// never resolve to this computer; other names resolve as usual, so apps in a
/// simulator on this Mac can still reach `myapp.test` → 127.0.0.1.
#[derive(Clone)]
pub(crate) struct GuardedResolver {
    lan_hosts: LanHosts,
}

impl tower_service::Service<Name> for GuardedResolver {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = std::io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let guarded = self.lan_hosts.covers(name.as_str());
        Box::pin(async move {
            // Port 0: the connector puts in the URL's port.
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if guarded && addrs.iter().any(|a| is_local_ip(a.ip())) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "{} now points to this computer; requests from other devices may not go there",
                        name.as_str()
                    ),
                ));
            }
            Ok(addrs.into_iter())
        })
    }
}

/// The TLS settings for upstream servers: public roots, safe protocol versions.
pub(crate) fn client_tls() -> Result<ClientConfig, hudsucker::rustls::Error> {
    Ok(
        ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_webpki_roots()
            .with_no_client_auth(),
    )
}

/// The connector to servers, using [`GuardedResolver`], and the upstream proxy when set.
pub(crate) fn https_connector(
    tls: ClientConfig,
    lan_hosts: LanHosts,
    upstream: SharedUpstream,
) -> HttpsConnector<UpstreamConnector> {
    let mut http = HttpConnector::new_with_resolver(GuardedResolver {
        lan_hosts: lan_hosts.clone(),
    });
    http.enforce_http(false);
    hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .wrap_connector(UpstreamConnector::new(http, upstream, lan_hosts))
}

/// True if the request goes to a loopback, unspecified or link-local address,
/// directly or through a name that resolves to one (`localhost`, `*.localhost`, DNS).
pub(crate) async fn targets_this_computer(uri: &Uri) -> bool {
    let Some(host) = uri.host() else { return false };
    let host = normalize(host);
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_local_ip(ip);
    }
    let port = uri.port_u16().unwrap_or(80);
    match tokio::net::lookup_host((host.as_str(), port)).await {
        Ok(mut addrs) => addrs.any(|a| is_local_ip(a.ip())),
        // Unresolvable: the upstream connection will fail on its own.
        Err(_) => false,
    }
}

/// Resolves the host once and points the URL at that address, so the connection
/// goes exactly where was checked (the `Host` header keeps the name). `None` if
/// the name does not resolve, or resolves to this computer.
pub(crate) async fn pin_to_checked_address(uri: &Uri) -> Option<Uri> {
    let host = normalize(uri.host()?);
    if let Ok(ip) = host.parse::<IpAddr>() {
        return (!is_local_ip(ip)).then(|| uri.clone());
    }
    let port = uri.port_u16().unwrap_or(80);
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .ok()?
        .collect();
    if addrs.iter().any(|a| is_local_ip(a.ip())) {
        return None;
    }
    let first = addrs.first()?;
    let mut parts = uri.clone().into_parts();
    parts.authority = Some(first.to_string().parse().ok()?);
    Uri::from_parts(parts).ok()
}

pub(crate) fn is_local_ip(ip: IpAddr) -> bool {
    let v4_local = |v4: Ipv4Addr| {
        // 0.0.0.0/8 ("this network") is answered by this computer on some systems.
        v4.is_loopback() || v4.is_link_local() || v4.octets()[0] == 0
    };
    match ip {
        IpAddr::V4(v4) => v4_local(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            // ::ffff:a.b.c.d is the IPv4 address a.b.c.d: apply the same checks.
            Some(v4) => v4_local(v4),
            None => {
                v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower_service::Service;

    #[test]
    fn local_addresses_are_recognised() {
        for ip in [
            "127.0.0.1",
            "127.9.9.9",
            "0.0.0.0",
            "169.254.169.254",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "fe80::1",
        ] {
            assert!(is_local_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["192.168.1.5", "8.8.8.8", "2001:db8::1"] {
            assert!(!is_local_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn remembered_names_are_matched_loosely() {
        let hosts = LanHosts::default();
        hosts.remember("Rebind.Example.com.");
        assert!(hosts.covers("rebind.example.com"));
        assert!(!hosts.covers("other.example.com"));
    }

    #[tokio::test]
    async fn names_from_other_devices_never_resolve_to_this_computer() {
        let lan_hosts = LanHosts::default();
        let mut resolver = GuardedResolver {
            lan_hosts: lan_hosts.clone(),
        };
        // `localhost` stands in for a name an attacker re-pointed at 127.0.0.1.
        let name: Name = "localhost".parse().unwrap();
        assert!(
            resolver.call(name.clone()).await.is_ok(),
            "this computer's own apps"
        );
        lan_hosts.remember("localhost");
        let err = resolver.call(name).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn websocket_urls_are_pinned_to_the_checked_address() {
        let uri: Uri = "http://203.0.113.7:8080/socket".parse().unwrap();
        assert_eq!(pin_to_checked_address(&uri).await, Some(uri));
        let local: Uri = "http://localhost:8080/socket".parse().unwrap();
        assert_eq!(pin_to_checked_address(&local).await, None);
        let mapped: Uri = "http://[::ffff:127.0.0.1]/".parse().unwrap();
        assert_eq!(pin_to_checked_address(&mapped).await, None);
    }
}
