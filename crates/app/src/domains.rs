//! Pinned domains and APIs, the domain sidebar, and which HTTPS hosts are
//! decrypted. Saved in `domains.json`. Kept free of window code so it can be tested.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use interceptly_core::{Decryption, host_matches, normalize_host};
use serde::{Deserialize, Serialize};

use crate::DomainRow;

const FILE: &str = "domains.json";

/// Pins, shared with the MCP server. Written only on the UI thread.
pub type SharedPins = Arc<RwLock<Vec<String>>>;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    pins: Vec<String>,
    decryption: Decryption,
}

pub fn load(dir: &Path) -> (Vec<String>, Decryption) {
    let saved: Saved = std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    (saved.pins, saved.decryption)
}

pub fn save(dir: &Path, pins: &[String], decryption: &Decryption) -> std::io::Result<()> {
    let saved = Saved {
        pins: pins.to_vec(),
        decryption: decryption.clone(),
    };
    let text = serde_json::to_string_pretty(&saved).map_err(std::io::Error::other)?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("domains.json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, dir.join(FILE))
}

/// A pin is a host (`api.example.com`, which also covers its subdomains) or an
/// API: a host and path prefix (`api.example.com/v1/orders`). Accepts a pasted
/// URL; drops the scheme, port, query and trailing slash. `None` if no host.
pub fn normalize_pin(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.split_once("://").map_or(t, |(_, rest)| rest);
    let t = t.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = t.split_once('/').unwrap_or((t, ""));
    let host = normalize_host(host);
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    let path = path.trim_matches('/');
    Some(if path.is_empty() {
        host
    } else {
        format!("{host}/{path}")
    })
}

/// `path` is the request path as captured, query included.
pub fn pin_matches(pin: &str, host: &str, path: &str) -> bool {
    let (pin_host, pin_path) = pin.split_once('/').unwrap_or((pin, ""));
    if !host_matches(pin_host, host) {
        return false;
    }
    if pin_path.is_empty() {
        return true;
    }
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = path.trim_start_matches('/');
    // Whole segments only: /v1/order does not cover /v1/orders.
    path.eq_ignore_ascii_case(pin_path)
        || path
            .get(..pin_path.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(pin_path))
            && path[pin_path.len()..].starts_with('/')
}

pub fn is_pinned(pins: &[String], host: &str, path: &str) -> bool {
    pins.iter().any(|p| pin_matches(p, host, path))
}

/// What the request list shows, chosen in the sidebar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    /// Everything any pin covers.
    Pinned,
    Pin(String),
    Host(String),
}

impl Scope {
    pub fn matches(&self, pins: &[String], host: &str, path: &str) -> bool {
        match self {
            Scope::All => true,
            Scope::Pinned => is_pinned(pins, host, path),
            Scope::Pin(p) => pin_matches(p, host, path),
            Scope::Host(h) => h.eq_ignore_ascii_case(host),
        }
    }
}

/// Request counts per host and per pin.
#[derive(Debug, Default)]
pub struct Counts {
    pub total: usize,
    pub pinned: usize,
    pub hosts: BTreeMap<String, usize>,
    pub pins: Vec<usize>,
}

impl Counts {
    pub fn recount<'a>(pins: &[String], items: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        let mut c = Counts {
            pins: vec![0; pins.len()],
            ..Counts::default()
        };
        for (host, path) in items {
            c.add(pins, host, path);
        }
        c
    }

    /// Counts one request. True if its host is new (the sidebar gains a row).
    pub fn add(&mut self, pins: &[String], host: &str, path: &str) -> bool {
        self.total += 1;
        if self.pins.len() < pins.len() {
            self.pins.resize(pins.len(), 0);
        }
        let mut any = false;
        for (i, p) in pins.iter().enumerate() {
            if pin_matches(p, host, path) {
                if let Some(n) = self.pins.get_mut(i) {
                    *n += 1;
                }
                any = true;
            }
        }
        if any {
            self.pinned += 1;
        }
        let host = host.to_ascii_lowercase();
        match self.hosts.get_mut(&host) {
            Some(n) => {
                *n += 1;
                false
            }
            None => {
                self.hosts.insert(host, 1);
                true
            }
        }
    }
}

pub const ROW_ALL: i32 = 0;
pub const ROW_PINNED: i32 = 1;
pub const ROW_SECTION: i32 = 2;
pub const ROW_PIN: i32 = 3;
pub const ROW_HOST: i32 = 4;

/// The sidebar, top to bottom: All, Pinned (when there are pins), each pin,
/// then every host alphabetically, so rows don't move as counts change.
pub fn sidebar_rows(
    pins: &[String],
    counts: &Counts,
    decryption: &Decryption,
    scope: &Scope,
) -> Vec<DomainRow> {
    let n = |c: usize| i32::try_from(c).unwrap_or(i32::MAX);
    let row = |kind, label: &str, count, selected| DomainRow {
        kind,
        label: label.into(),
        count: n(count),
        pinned: false,
        decrypted: true,
        selected,
    };
    let mut rows = vec![row(
        ROW_ALL,
        "All requests",
        counts.total,
        *scope == Scope::All,
    )];
    if !pins.is_empty() {
        rows.push(row(
            ROW_PINNED,
            "Pinned only",
            counts.pinned,
            *scope == Scope::Pinned,
        ));
        rows.push(row(ROW_SECTION, "PINNED", 0, false));
        for (i, p) in pins.iter().enumerate() {
            let host = p.split('/').next().unwrap_or(p);
            rows.push(DomainRow {
                pinned: true,
                decrypted: decryption.decrypts(host),
                ..row(
                    ROW_PIN,
                    p,
                    counts.pins.get(i).copied().unwrap_or(0),
                    *scope == Scope::Pin(p.clone()),
                )
            });
        }
    }
    if !counts.hosts.is_empty() {
        rows.push(row(ROW_SECTION, "DOMAINS", 0, false));
    }
    for (host, count) in &counts.hosts {
        rows.push(DomainRow {
            pinned: pins.iter().any(|p| p == host),
            decrypted: decryption.decrypts(host),
            ..row(ROW_HOST, host, *count, *scope == Scope::Host(host.clone()))
        });
    }
    rows
}

/// The scope a sidebar row stands for; `None` for section titles.
pub fn scope_of(row: &DomainRow) -> Option<Scope> {
    match row.kind {
        ROW_ALL => Some(Scope::All),
        ROW_PINNED => Some(Scope::Pinned),
        ROW_PIN => Some(Scope::Pin(row.label.to_string())),
        ROW_HOST => Some(Scope::Host(row.label.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_accept_hosts_apis_and_pasted_urls() {
        assert_eq!(
            normalize_pin(" API.Example.com ").as_deref(),
            Some("api.example.com")
        );
        assert_eq!(
            normalize_pin("https://api.example.com:443/v1/orders/?page=2").as_deref(),
            Some("api.example.com/v1/orders")
        );
        assert_eq!(normalize_pin("   "), None);
        assert_eq!(normalize_pin("https:///v1"), None);
    }

    #[test]
    fn api_pins_match_whole_path_segments() {
        let pin = "api.example.com/v1/orders";
        assert!(pin_matches(pin, "api.example.com", "/v1/orders"));
        assert!(pin_matches(pin, "api.example.com", "/v1/orders/42?x=1"));
        assert!(pin_matches(pin, "API.example.com", "/V1/Orders"));
        assert!(!pin_matches(pin, "api.example.com", "/v1/ordersX"));
        assert!(!pin_matches(pin, "cdn.example.com", "/v1/orders"));
        assert!(pin_matches("example.com", "api.example.com", "/anything"));
    }

    #[test]
    fn sidebar_lists_pins_first_then_hosts_alphabetically() {
        let pins = vec!["b.test".to_owned(), "a.test/v1".to_owned()];
        let traffic = [
            ("c.test", "/"),
            ("b.test", "/x"),
            ("a.test", "/v1/login"),
            ("a.test", "/v2"),
        ];
        let counts = Counts::recount(&pins, traffic.iter().copied());
        // Counting from empty (as at startup) gives the same pin counts.
        let mut fresh = Counts::default();
        for (h, p) in traffic {
            fresh.add(&pins, h, p);
        }
        assert_eq!(fresh.pins, counts.pins);
        assert_eq!((counts.total, counts.pinned), (4, 2));
        let decryption = Decryption {
            only_listed: true,
            hosts: vec!["a.test".into()],
        };
        let rows = sidebar_rows(&pins, &counts, &decryption, &Scope::Host("c.test".into()));
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "All requests",
                "Pinned only",
                "PINNED",
                "b.test",
                "a.test/v1",
                "DOMAINS",
                "a.test",
                "b.test",
                "c.test"
            ]
        );
        assert_eq!(rows[4].count, 1);
        assert!(rows[4].decrypted && !rows[3].decrypted);
        assert!(rows[7].pinned && !rows[6].pinned);
        assert!(rows[8].selected);
        assert_eq!(scope_of(&rows[1]), Some(Scope::Pinned));
        assert_eq!(scope_of(&rows[2]), None);
        assert!(Scope::Pinned.matches(&pins, "a.test", "/v1/x"));
        assert!(!Scope::Pinned.matches(&pins, "a.test", "/v2"));
    }

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), (vec![], Decryption::default()));
        let d = Decryption {
            only_listed: true,
            hosts: vec!["x.test".into()],
        };
        save(dir.path(), &["x.test/v1".into()], &d).unwrap();
        assert_eq!(load(dir.path()), (vec!["x.test/v1".to_owned()], d));
    }
}
