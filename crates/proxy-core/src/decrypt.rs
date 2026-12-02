//! Which HTTPS hosts the proxy decrypts. The rest pass through as an encrypted
//! tunnel: the app talks to the real server, nothing inside is shown or changed,
//! and certificate pinning in those apps keeps working.

use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

/// The decryption setting, shared with the running proxy. Changes apply to new
/// connections; apps that keep a connection open must reconnect.
pub type SharedDecryption = Arc<RwLock<Decryption>>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decryption {
    /// `false` (the default): decrypt every HTTPS host.
    /// `true`: decrypt only the hosts in `hosts`.
    pub only_listed: bool,
    /// Host names. `example.com` also covers its subdomains; `*.example.com` too.
    pub hosts: Vec<String>,
}

impl Decryption {
    pub fn decrypts(&self, host: &str) -> bool {
        !self.only_listed || self.hosts.iter().any(|p| host_matches(p, host))
    }

    /// The listed entry that covers `host`, if any.
    pub fn entry_for(&self, host: &str) -> Option<&str> {
        self.hosts
            .iter()
            .find(|p| host_matches(p, host))
            .map(String::as_str)
    }

    /// Adds a host; returns false if it was already covered by that exact entry.
    pub fn add(&mut self, host: &str) -> bool {
        let host = normalize_host(host);
        if host.is_empty() || self.hosts.iter().any(|h| normalize_host(h) == host) {
            return false;
        }
        self.hosts.push(host);
        true
    }

    /// Removes an exact entry; returns whether one was removed.
    pub fn remove(&mut self, host: &str) -> bool {
        let host = normalize_host(host);
        let before = self.hosts.len();
        self.hosts.retain(|h| normalize_host(h) != host);
        self.hosts.len() != before
    }
}

/// Lowercase, no port, brackets, trailing dot or leading `*.`.
pub fn normalize_host(host: &str) -> String {
    let host = host.trim();
    let host = host.strip_prefix("*.").unwrap_or(host);
    // Drop a port, but not the colons of a bare IPv6 address.
    let host = match host.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') || h.ends_with(']') => {
            if p.chars().all(|c| c.is_ascii_digit()) {
                h
            } else {
                host
            }
        }
        _ => host,
    };
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

/// `pattern` covers `host` itself and its subdomains. `*` covers everything.
pub fn host_matches(pattern: &str, host: &str) -> bool {
    if pattern.trim() == "*" {
        return true;
    }
    let pattern = normalize_host(pattern);
    let host = normalize_host(host);
    !pattern.is_empty()
        && (host == pattern
            || host
                .strip_suffix(&pattern)
                .is_some_and(|rest| rest.ends_with('.')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_match_themselves_and_subdomains() {
        assert!(host_matches("example.com", "example.com"));
        assert!(host_matches("example.com", "API.Example.com."));
        assert!(host_matches("*.example.com", "a.b.example.com"));
        assert!(host_matches("example.com:443", "example.com"));
        assert!(!host_matches("example.com", "badexample.com"));
        assert!(!host_matches("api.example.com", "example.com"));
        assert!(host_matches("*", "anything.test"));
        assert!(host_matches("::1", "[::1]"));
    }

    #[test]
    fn everything_is_decrypted_until_a_list_is_chosen() {
        let mut d = Decryption::default();
        assert!(d.decrypts("bank.example"));
        d.only_listed = true;
        assert!(!d.decrypts("bank.example"));
        assert!(d.add("API.myapp.test"));
        assert!(!d.add("api.myapp.test"));
        assert!(d.decrypts("api.myapp.test"));
        assert_eq!(d.entry_for("v2.api.myapp.test"), Some("api.myapp.test"));
        assert!(d.remove("api.myapp.test"));
        assert!(!d.decrypts("api.myapp.test"));
    }
}
