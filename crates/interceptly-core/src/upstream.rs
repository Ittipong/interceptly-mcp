//! Sending traffic on through another proxy, such as a company proxy that is the
//! only way to reach staging servers behind a VPN.
//!
//! Every connection goes through the upstream proxy as a `CONNECT` tunnel, plain
//! HTTP included, so the proxy's credentials are only ever sent to the proxy.
//! This computer's own services (`localhost`, loopback addresses) are always
//! reached directly.

use std::error::Error as StdError;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};

use hudsucker::hyper::Uri;
use hudsucker::hyper::header::HeaderValue;
use hudsucker::hyper_util::client::legacy::connect::HttpConnector;
use hudsucker::hyper_util::rt::TokioIo;
use hyper_util::client::legacy::connect::proxy::Tunnel;
use tokio::net::TcpStream;

use crate::decrypt::{host_matches, normalize_host};
use crate::guard::{GuardedResolver, LanHosts};

/// The upstream proxy, if any. The app changes it while the proxy runs; it applies
/// to connections opened afterwards.
pub type SharedUpstream = Arc<RwLock<Option<Upstream>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    uri: Uri,
    authorization: Option<String>,
    /// Hosts reached directly; each covers its subdomains.
    bypass: Vec<String>,
}

impl Upstream {
    /// `http://host:port`, optionally with `user:password@`. HTTPS proxies and SOCKS
    /// are not supported.
    pub fn parse(url: &str, bypass: &[String]) -> Result<Self, String> {
        let url = url.trim();
        let with_scheme = if url.contains("://") {
            url.to_owned()
        } else {
            format!("http://{url}")
        };
        let (scheme, rest) = with_scheme
            .split_once("://")
            .ok_or_else(|| format!("{url} is not a proxy address"))?;
        if !scheme.eq_ignore_ascii_case("http") {
            return Err(format!(
                "only http:// proxies are supported, not {scheme}://"
            ));
        }
        let rest = rest.trim_end_matches('/');
        let (user, host_port) = match rest.rsplit_once('@') {
            Some((user, hp)) => (Some(user), hp),
            None => (None, rest),
        };
        let uri: Uri = format!("http://{host_port}")
            .parse()
            .map_err(|e| format!("{url} is not a proxy address: {e}"))?;
        if uri.host().is_none_or(str::is_empty) || uri.port_u16().is_none() {
            return Err(format!(
                "{url} needs a host and a port, like http://proxy.example.com:8080"
            ));
        }
        let authorization = user.map(|u| {
            let (name, password) = u.split_once(':').unwrap_or((u, ""));
            format!(
                "Basic {}",
                base64(format!("{}:{}", percent_decode(name), percent_decode(password)).as_bytes())
            )
        });
        Ok(Self {
            uri,
            authorization,
            bypass: bypass
                .iter()
                .map(|h| normalize_host(h))
                .filter(|h| !h.is_empty())
                .collect(),
        })
    }

    /// The proxy's address without credentials, safe to show.
    pub fn address(&self) -> String {
        self.uri
            .authority()
            .map(|a| a.to_string())
            .unwrap_or_default()
    }

    pub fn has_credentials(&self) -> bool {
        self.authorization.is_some()
    }

    pub fn bypass(&self) -> &[String] {
        &self.bypass
    }

    /// Whether a connection to `host` goes through this proxy.
    pub fn applies_to(&self, host: &str) -> bool {
        let host = normalize_host(host);
        let local = host == "localhost"
            || host.ends_with(".localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
        !local && !self.bypass.iter().any(|b| host_matches(b, &host))
    }

    fn is_on_this_computer(&self) -> bool {
        let host = normalize_host(self.uri.host().unwrap_or_default());
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
    }

    pub(crate) fn authorization(&self) -> Option<HeaderValue> {
        self.authorization
            .as_deref()
            .and_then(|a| HeaderValue::from_str(a).ok())
    }
}

/// The plain TCP connector, tunnelling through the upstream proxy when one applies.
#[derive(Clone)]
pub(crate) struct UpstreamConnector {
    direct: HttpConnector<GuardedResolver>,
    upstream: SharedUpstream,
    lan_hosts: LanHosts,
}

impl UpstreamConnector {
    pub(crate) fn new(
        direct: HttpConnector<GuardedResolver>,
        upstream: SharedUpstream,
        lan_hosts: LanHosts,
    ) -> Self {
        Self {
            direct,
            upstream,
            lan_hosts,
        }
    }
}

type BoxError = Box<dyn StdError + Send + Sync>;

impl tower_service::Service<Uri> for UpstreamConnector {
    type Response = TokioIo<TcpStream>;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, BoxError>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, dst: Uri) -> Self::Future {
        let host = dst.host().unwrap_or_default();
        // An upstream proxy on this computer would resolve names itself and could
        // reach local services, so names other devices asked for go direct, where
        // the guarded resolver checks them.
        let upstream = self
            .upstream
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|u| u.applies_to(host))
            .filter(|u| !(u.is_on_this_computer() && self.lan_hosts.covers(host)));
        let mut direct = self.direct.clone();
        Box::pin(async move {
            let Some(up) = upstream else {
                return Ok(direct.call(dst).await?);
            };
            // Plain HTTP is tunnelled too, so the proxy's credentials only ever go
            // to the proxy, never into a request a server could see.
            let mut tunnel = Tunnel::new(up.uri.clone(), direct);
            if let Some(auth) = up.authorization() {
                tunnel = tunnel.with_auth(auth);
            }
            let dst = with_port(dst);
            tunnel
                .call(dst)
                .await
                .map_err(|e| format!("upstream proxy {}: {}", up.address(), error_chain(&e)).into())
        })
    }
}

/// CONNECT needs a port; fill in the scheme's default.
fn with_port(dst: Uri) -> Uri {
    if dst.port_u16().is_some() {
        return dst;
    }
    let port = if dst.scheme_str() == Some("https") {
        443
    } else {
        80
    };
    let host = dst.host().unwrap_or_default().to_owned();
    let mut parts = dst.into_parts();
    parts.authority = format!("{host}:{port}").parse().ok();
    Uri::from_parts(parts).unwrap_or_else(|_| Uri::from_static("http://invalid:80"))
}

fn error_chain(err: &dyn StdError) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(e) = source {
        text.push_str(": ");
        text.push_str(&e.to_string());
        source = e.source();
    }
    text
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.trim().bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addresses_and_credentials() {
        let u = Upstream::parse("http://alice:p%40ss@proxy.corp.example:3128", &[]).unwrap();
        assert_eq!(u.address(), "proxy.corp.example:3128");
        assert_eq!(
            u.authorization.as_deref(),
            Some(format!("Basic {}", base64(b"alice:p@ss")).as_str())
        );
        assert!(Upstream::parse("proxy.corp.example:8080", &[]).is_ok());
        assert!(Upstream::parse("socks5://proxy:1080", &[]).is_err());
        assert!(Upstream::parse("http://proxy", &[]).is_err());
    }

    #[test]
    fn local_and_bypassed_hosts_go_direct() {
        let u = Upstream::parse("proxy:8080", &["internal.example".into()]).unwrap();
        assert!(u.applies_to("staging.example.com"));
        assert!(!u.applies_to("localhost"));
        assert!(!u.applies_to("127.0.0.1"));
        assert!(!u.applies_to("api.localhost"));
        assert!(!u.applies_to("internal.example"));
        assert!(!u.applies_to("git.internal.example"));
    }

    #[test]
    fn knows_when_the_proxy_runs_on_this_computer() {
        assert!(
            Upstream::parse("127.0.0.1:3128", &[])
                .unwrap()
                .is_on_this_computer()
        );
        assert!(
            Upstream::parse("localhost:3128", &[])
                .unwrap()
                .is_on_this_computer()
        );
        assert!(
            !Upstream::parse("proxy.corp.example:3128", &[])
                .unwrap()
                .is_on_this_computer()
        );
    }

    #[test]
    fn base64_round_trips() {
        for s in ["", "a", "ab", "abc", "orders:", "user:pässword"] {
            assert_eq!(base64_decode(&base64(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(base64(b"orders:"), "b3JkZXJzOg==");
    }
}
