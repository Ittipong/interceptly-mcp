//! What a command started through the proxy gets in its environment. Pure, so
//! every rule here is unit-tested without starting anything.
//!
//! Two kinds of traffic:
//! - Calls to other services on this computer. Go never sends `localhost` through
//!   `HTTPS_PROXY`, so each URL setting that points at a local port is replaced by
//!   a route (a listener of this app) that forwards to the same service.
//! - Calls to the internet go through the proxy as usual (`HTTPS_PROXY`), with the
//!   proxy's name for this command in the address, so its requests are labelled.

use std::path::{Path, PathBuf};

/// Files read for settings, later ones winning, as most dotenv loaders do.
const DOTENV_FILES: [&str; 4] = [
    ".env",
    ".env.development",
    ".env.local",
    ".env.development.local",
];

/// Settings with these prefixes are built into code that runs in the browser,
/// which already goes through the proxy; routing them would list each call twice.
const BROWSER_PREFIXES: [&str; 6] = [
    "NEXT_PUBLIC_",
    "VITE_",
    "REACT_APP_",
    "PUBLIC_",
    "NUXT_PUBLIC_",
    "EXPO_PUBLIC_",
];

/// A URL setting that points at another service on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalLink {
    pub var: String,
    pub url: String,
    pub port: u16,
    /// Where the route sends requests: `http://127.0.0.1:8081`.
    pub target: String,
}

/// `KEY=value` lines, with `export`, quotes and `#` comments handled like dotenv.
pub fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            if line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return None;
            }
            let value = value.trim();
            let value = match value.chars().next() {
                Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or_default(),
                _ => value.split(" #").next().unwrap_or_default().trim(),
            };
            Some((key.to_owned(), value.to_owned()))
        })
        .collect()
}

/// The dotenv settings in `dir`. Values stay on this computer: only URLs that point
/// here are ever reported.
pub fn read_dotenv(dir: &Path) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = Vec::new();
    for file in DOTENV_FILES {
        if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
            for (k, v) in parse_dotenv(&text) {
                vars.retain(|(old, _)| old != &k);
                vars.push((k, v));
            }
        }
    }
    vars
}

/// The settings that point at other local services, skipping `own_ports` (the
/// service itself, the proxy) and browser-only settings.
pub fn local_links(vars: &[(String, String)], own_ports: &[u16]) -> Vec<LocalLink> {
    vars.iter()
        .filter(|(k, _)| !BROWSER_PREFIXES.iter().any(|p| k.starts_with(p)))
        .filter_map(|(var, url)| {
            let (scheme, host, port) = local_origin(url)?;
            (!own_ports.contains(&port)).then(|| LocalLink {
                var: var.clone(),
                url: url.clone(),
                port,
                target: format!("{scheme}://{host}:{port}"),
            })
        })
        .collect()
}

/// `(scheme, host, port)` of an http(s) URL on this computer.
pub fn local_origin(url: &str) -> Option<(&'static str, String, u16)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" => "http",
        "https" => "https",
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h, p.parse::<u16>().ok()?),
        _ => (authority, if scheme == "https" { 443 } else { 80 }),
    };
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    let host = match host.as_str() {
        "localhost" | "127.0.0.1" | "::1" => host,
        "0.0.0.0" => "127.0.0.1".into(),
        h if h.ends_with(".localhost") => host,
        _ => return None,
    };
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    Some((scheme, host, port))
}

/// `url` with its scheme and address replaced by the route's, path and query kept.
pub fn through_route(url: &str, route_port: u16) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path_start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    format!("http://127.0.0.1:{route_port}{}", &rest[path_start..])
}

/// How a command reaches the proxy for internet traffic.
pub struct ProxySettings<'a> {
    /// The command's name in the proxy address, shown as the source of its requests.
    pub label: &'a str,
    pub proxy_port: u16,
    pub ca_file: &'a Path,
    /// System roots plus the proxy's certificate, for tools whose setting replaces
    /// the trusted list instead of adding to it. `None` when there is no system file.
    pub ca_bundle: Option<&'a Path>,
    /// Off when HTTPS would fail because the runtime can't be told to trust the proxy
    /// (Go on macOS before the certificate is trusted): then only HTTP goes through.
    pub https: bool,
    /// Calls to this computer skip the proxy: on for a service whose calls to
    /// other local services go through routes (else each would be listed twice),
    /// off for a one-off command such as `curl localhost:3000`, so it is seen.
    pub bypass_local: bool,
}

pub fn proxy_vars(s: &ProxySettings<'_>) -> Vec<(String, String)> {
    let proxy = format!("http://{}@127.0.0.1:{}", label(s.label), s.proxy_port);
    let mut vars = vec![
        ("HTTP_PROXY".to_owned(), proxy.clone()),
        ("http_proxy".to_owned(), proxy.clone()),
    ];
    if s.https {
        vars.push(("HTTPS_PROXY".into(), proxy.clone()));
        vars.push(("https_proxy".into(), proxy));
    }
    if s.bypass_local {
        let no_proxy = "localhost,127.0.0.1,::1,.localhost".to_owned();
        vars.push(("NO_PROXY".into(), no_proxy.clone()));
        vars.push(("no_proxy".into(), no_proxy));
    }
    // Node 24.5+ and 22.21+: honour the variables above (fetch already on 24.0+).
    vars.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
    vars.push((
        "NODE_EXTRA_CA_CERTS".into(),
        s.ca_file.display().to_string(),
    ));
    if let Some(bundle) = s.ca_bundle {
        let bundle = bundle.display().to_string();
        for var in ["SSL_CERT_FILE", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE"] {
            vars.push((var.into(), bundle.clone()));
        }
    }
    vars
}

/// A name that is safe inside a URL's user part.
pub fn label(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-');
    if cleaned.is_empty() {
        "command".into()
    } else {
        cleaned.chars().take(48).collect()
    }
}

/// For `make`, the variables passed in `MAKEFLAGS`, which beat assignments in the
/// Makefile (such as `-include .env` with `export`) while the rest of the
/// environment keeps its usual, lower priority. `None` for other commands.
pub fn makeflags(
    command: &str,
    existing: Option<&str>,
    vars: &[(String, String)],
) -> Option<String> {
    let first = command.split_whitespace().next()?;
    let program = first.rsplit('/').next().unwrap_or(first);
    if !matches!(program, "make" | "gmake") || vars.is_empty() {
        return None;
    }
    let mut flags: Vec<String> = existing
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(|e| vec![e.to_owned()])
        .unwrap_or_default();
    for (k, v) in vars {
        flags.push(format!(
            "{k}={}",
            v.replace('\\', "\\\\").replace(' ', "\\ ")
        ));
    }
    Some(flags.join(" "))
}

/// The system's trusted roots as one PEM file, if this system has one.
pub fn system_roots() -> Option<PathBuf> {
    [
        "/etc/ssl/cert.pem",
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/ssl/ca-bundle.pem",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

/// Shell lines that set `vars`, for running the command yourself.
pub fn export_lines(vars: &[(String, String)]) -> Vec<String> {
    vars.iter()
        .map(|(k, v)| format!("export {k}='{}'", v.replace('\'', r"'\''")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn dotenv_lines_like_the_usual_loaders() {
        let text = "# comment\nPORT=8081\nexport ORDERS_URL=\"http://localhost:8082/api\"\nNAME='a b' \nKEY=value # trailing\nbad line\n=x\n";
        assert_eq!(
            parse_dotenv(text),
            vars(&[
                ("PORT", "8081"),
                ("ORDERS_URL", "http://localhost:8082/api"),
                ("NAME", "a b"),
                ("KEY", "value"),
            ])
        );
    }

    #[test]
    fn later_dotenv_files_win() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".env"), "A=1\nB=1\n").unwrap();
        std::fs::write(dir.path().join(".env.local"), "B=2\n").unwrap();
        assert_eq!(read_dotenv(dir.path()), vars(&[("A", "1"), ("B", "2")]));
    }

    #[test]
    fn only_urls_to_other_local_services_are_routed() {
        let found = local_links(
            &vars(&[
                ("ORDERS_URL", "http://localhost:8082/api"),
                ("INVENTORY_URL", "http://127.0.0.1:8083"),
                ("SELF_URL", "http://localhost:8081"),
                ("PAYMENTS_URL", "https://api.example.com"),
                ("DATABASE_URL", "postgres://localhost:5432/db"),
                ("VITE_API_URL", "http://localhost:8082"),
                ("ANY_URL", "http://0.0.0.0:9000/x"),
                ("V6_URL", "http://[::1]:9001"),
                ("NAME", "orders"),
            ]),
            &[8081],
        );
        let got: Vec<(&str, &str)> = found
            .iter()
            .map(|l| (l.var.as_str(), l.target.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("ORDERS_URL", "http://localhost:8082"),
                ("INVENTORY_URL", "http://127.0.0.1:8083"),
                ("ANY_URL", "http://127.0.0.1:9000"),
                ("V6_URL", "http://[::1]:9001"),
            ]
        );
    }

    #[test]
    fn routed_urls_keep_their_path() {
        assert_eq!(
            through_route("http://localhost:8082/api/v1?x=1", 49152),
            "http://127.0.0.1:49152/api/v1?x=1"
        );
        assert_eq!(
            through_route("https://user:pw@localhost:8443", 49152),
            "http://127.0.0.1:49152"
        );
    }

    #[test]
    fn proxy_settings_name_the_command_and_add_the_certificate() {
        let ca = Path::new("/data/root-ca.pem");
        let bundle = Path::new("/data/ca-bundle.pem");
        let v = proxy_vars(&ProxySettings {
            label: "orders api",
            proxy_port: 8899,
            ca_file: ca,
            ca_bundle: Some(bundle),
            https: true,
            bypass_local: true,
        });
        let get = |k: &str| v.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("HTTPS_PROXY"), Some("http://orders-api@127.0.0.1:8899"));
        assert_eq!(get("NODE_EXTRA_CA_CERTS"), Some("/data/root-ca.pem"));
        assert_eq!(get("SSL_CERT_FILE"), Some("/data/ca-bundle.pem"));
        assert!(get("NO_PROXY").unwrap().contains("127.0.0.1"));

        let http_only = proxy_vars(&ProxySettings {
            label: "go-svc",
            proxy_port: 8899,
            ca_file: ca,
            ca_bundle: None,
            https: false,
            bypass_local: false,
        });
        assert!(
            http_only
                .iter()
                .all(|(k, _)| k != "HTTPS_PROXY" && k != "SSL_CERT_FILE")
        );
        assert!(
            http_only.iter().all(|(k, _)| k != "NO_PROXY"),
            "a one-off command's calls to localhost are seen too"
        );
    }

    #[test]
    fn make_gets_overrides_that_beat_the_makefile() {
        let v = vars(&[("ORDERS_URL", "http://127.0.0.1:5000/api")]);
        assert_eq!(
            makeflags("make dev", None, &v).as_deref(),
            Some("ORDERS_URL=http://127.0.0.1:5000/api")
        );
        assert_eq!(
            makeflags("/usr/bin/make -j4 run", Some("-s"), &v).as_deref(),
            Some("-s ORDERS_URL=http://127.0.0.1:5000/api")
        );
        assert_eq!(makeflags("go run .", None, &v), None);
        assert_eq!(makeflags("make dev", None, &[]), None);
        assert_eq!(
            makeflags("make", None, &vars(&[("A", "x y")])).as_deref(),
            Some(r"A=x\ y")
        );
    }

    #[test]
    fn labels_are_safe_in_a_url() {
        assert_eq!(label("api gateway"), "api-gateway");
        assert_eq!(label("orders@v2"), "orders-v2");
        assert_eq!(label("  "), "command");
    }

    #[test]
    fn export_lines_quote_values() {
        assert_eq!(
            export_lines(&vars(&[("A", "it's")])),
            [r"export A='it'\''s'"]
        );
    }
}
