//! Pages the proxy serves itself, so a phone can download the root CA:
//! open `http://<this computer's IP>:<port>/` without a proxy, or
//! `http://cert.debugproxy/` once the phone already uses the proxy.

use std::net::IpAddr;

use hudsucker::Body;
use hudsucker::hyper::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use hudsucker::hyper::{Response, StatusCode, Uri};

/// Hostname that always reaches the proxy's own pages through the proxy.
pub const CERT_HOST: &str = "cert.debugproxy";

/// The computer's IPv4 addresses that a phone on the same network can likely reach,
/// best first: Wi-Fi/Ethernet with a private address before VPN, tunnel and
/// virtual-machine interfaces. Loopback and link-local addresses are left out.
pub fn lan_addresses() -> Vec<IpAddr> {
    let mut found: Vec<(u8, IpAddr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => {
                Some((reachability_rank(&i.name, v4), IpAddr::V4(v4)))
            }
            _ => None,
        })
        .collect();
    found.sort();
    let mut ips: Vec<IpAddr> = found.into_iter().map(|(_, ip)| ip).collect();
    ips.dedup();
    ips
}

/// Lower is more likely to be the address a phone on the same Wi-Fi can reach.
fn reachability_rank(interface: &str, ip: std::net::Ipv4Addr) -> u8 {
    let name = interface.to_ascii_lowercase();
    let virtual_iface = [
        "utun",
        "tun",
        "tap",
        "ppp",
        "ipsec",
        "bridge",
        "docker",
        "vmnet",
        "veth",
        "vbox",
        "awdl",
        "llw",
        "zt",
        "tailscale",
        "wg",
    ]
    .iter()
    .any(|p| name.starts_with(p));
    let physical = ["en", "eth", "wlan", "wl", "wi-fi", "ethernet"]
        .iter()
        .any(|p| name.starts_with(p));
    let o = ip.octets();
    // 100.64.0.0/10 is carrier-grade NAT, used by VPNs such as Tailscale and Zscaler.
    let cgnat = o[0] == 100 && (64..128).contains(&o[1]);

    let mut rank = 0;
    if virtual_iface {
        rank += 8;
    } else if !physical {
        rank += 2;
    }
    if cgnat {
        rank += 4;
    } else if !ip.is_private() {
        rank += 1;
    }
    rank
}

pub(crate) struct LocalSite {
    cert_pem: String,
    port: u16,
    own_ips: Vec<IpAddr>,
}

impl LocalSite {
    pub(crate) fn new(cert_pem: String, port: u16) -> Self {
        let mut own_ips: Vec<IpAddr> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.ip())
            .collect();
        own_ips.push(IpAddr::from([127, 0, 0, 1]));
        own_ips.push(IpAddr::from([0u16; 8]));
        Self {
            cert_pem,
            port,
            own_ips,
        }
    }

    /// True for requests meant for the proxy itself rather than for a server:
    /// no host at all (the proxy was opened directly), the special [`CERT_HOST`],
    /// or this computer's own address and proxy port (which would otherwise loop).
    pub(crate) fn is_for_us(&self, uri: &Uri) -> bool {
        let Some(host) = uri.host() else {
            return true;
        };
        if host.eq_ignore_ascii_case(CERT_HOST) {
            return true;
        }
        if uri.port_u16().unwrap_or(80) != self.port {
            return false;
        }
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| self.own_ips.contains(&ip))
    }

    pub(crate) fn respond(&self, uri: &Uri) -> Response<Body> {
        match uri.path() {
            "/" | "" => html(INDEX_HTML),
            "/ca.pem" | "/ca.crt" | "/ssl" => Response::builder()
                .header(CONTENT_TYPE, "application/x-x509-ca-cert")
                .header(
                    CONTENT_DISPOSITION,
                    format!(
                        "attachment; filename=\"mobile-debug-proxy-root-ca.{}\"",
                        if uri.path() == "/ca.crt" {
                            "crt"
                        } else {
                            "pem"
                        }
                    ),
                )
                .header(CACHE_CONTROL, "no-store")
                .body(Body::from(self.cert_pem.clone()))
                .expect("static response parts are valid"),
            _ => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header(CONTENT_TYPE, "text/plain; charset=utf-8")
                .body(Body::from(
                    "Not found. Open / for the certificate download page.",
                ))
                .expect("static response parts are valid"),
        }
    }
}

fn html(page: &'static str) -> Response<Body> {
    Response::builder()
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from(page))
        .expect("static response parts are valid")
}

const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Mobile Debug Proxy certificate</title>
<style>
 body{font:16px/1.5 -apple-system,system-ui,sans-serif;max-width:560px;margin:24px auto;padding:0 16px;color:#222}
 a.btn{display:block;text-align:center;padding:14px;margin:10px 0;border-radius:10px;background:#1c7ed6;color:#fff;text-decoration:none;font-weight:600}
 h2{font-size:17px;margin-top:28px} li{margin:4px 0} code{background:#f1f3f5;padding:1px 5px;border-radius:4px}
 @media (prefers-color-scheme:dark){body{background:#1a1b1e;color:#e9ecef}code{background:#2c2e33}}
</style></head><body>
<h1>Mobile Debug Proxy root certificate</h1>
<p>Install and trust this certificate so Mobile Debug Proxy can show HTTPS traffic from this device.
Only do this on devices you use for development.</p>
<a class="btn" href="/ca.pem">Download for iPhone / iPad</a>
<a class="btn" href="/ca.crt">Download for Android</a>
<h2>iPhone / iPad</h2>
<ol>
<li>Tap the iPhone button above and allow the download.</li>
<li>Settings &rarr; <b>Profile Downloaded</b> &rarr; Install.</li>
<li>Settings &rarr; General &rarr; About &rarr; <b>Certificate Trust Settings</b> &rarr; turn on <b>Mobile Debug Proxy Root CA</b>.</li>
</ol>
<h2>Android</h2>
<ol>
<li>Tap the Android button above.</li>
<li>Settings &rarr; Security &rarr; Encryption &amp; credentials &rarr; <b>Install a certificate</b> &rarr; CA certificate, then pick the file.</li>
<li>Android 7+ apps ignore user certificates unless the app's debug build allows them in <code>network_security_config.xml</code>.</li>
</ol>
</body></html>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> LocalSite {
        LocalSite::new("PEM".into(), 8899)
    }

    #[test]
    fn wifi_ranks_before_vpn_and_virtual_interfaces() {
        let ip = |s: &str| s.parse::<std::net::Ipv4Addr>().unwrap();
        let wifi = reachability_rank("en0", ip("172.20.10.2"));
        assert!(wifi < reachability_rank("utun4", ip("100.64.0.1")));
        assert!(
            wifi < reachability_rank("en5", ip("100.64.0.1")),
            "CGNAT/VPN range"
        );
        assert!(wifi < reachability_rank("bridge100", ip("192.168.64.1")));
        assert!(
            wifi < reachability_rank("en0", ip("8.8.4.4")),
            "public address"
        );
        assert_eq!(
            reachability_rank("Wi-Fi", ip("192.168.1.5")),
            0,
            "Windows naming"
        );
    }

    #[test]
    fn recognises_requests_for_the_proxy_itself() {
        let s = site();
        assert!(s.is_for_us(&"/".parse().unwrap()));
        assert!(s.is_for_us(&"/ca.pem".parse().unwrap()));
        assert!(s.is_for_us(&"http://cert.debugproxy/".parse().unwrap()));
        assert!(s.is_for_us(&"http://127.0.0.1:8899/".parse().unwrap()));
        assert!(s.is_for_us(&"http://localhost:8899/ca.pem".parse().unwrap()));
    }

    #[test]
    fn leaves_other_traffic_alone() {
        let s = site();
        assert!(!s.is_for_us(&"http://example.com/".parse().unwrap()));
        assert!(!s.is_for_us(&"http://127.0.0.1:3000/api".parse().unwrap()));
        assert!(!s.is_for_us(&"https://localhost/".parse().unwrap()));
    }

    #[test]
    fn serves_the_certificate_and_a_404_otherwise() {
        let s = site();
        let res = s.respond(&"/ca.crt".parse().unwrap());
        assert_eq!(res.headers()[CONTENT_TYPE], "application/x-x509-ca-cert");
        assert!(
            res.headers()[CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .contains(".crt")
        );
        assert_eq!(
            s.respond(&"/nope".parse().unwrap()).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(s.respond(&"/".parse().unwrap()).status(), StatusCode::OK);
    }
}
