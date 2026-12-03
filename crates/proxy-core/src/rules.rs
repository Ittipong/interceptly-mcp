//! User rules the proxy applies to matching requests: Map Local, Breakpoints and Delays.
//! The app edits them while the proxy runs, through a [`SharedRules`].

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

/// Rules shared between the UI and the running proxy. Writers replace the content;
/// the proxy reads it once per request.
pub type SharedRules = Arc<RwLock<Rules>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub map_local: Vec<MapLocalRule>,
    pub breakpoints: Vec<BreakpointRule>,
    pub delays: Vec<DelayRule>,
}

/// Answer requests whose URL matches `pattern` with the contents of `file`,
/// without contacting the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapLocalRule {
    pub enabled: bool,
    pub pattern: String,
    pub file: PathBuf,
    pub status: u16,
}

/// Pause requests and/or responses whose URL matches `pattern` for editing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakpointRule {
    pub enabled: bool,
    pub pattern: String,
    pub request: bool,
    pub response: bool,
}

/// Slow down requests whose URL matches `pattern`: wait `delay_ms` before
/// sending each one on, and pass the response body at most `kbps` kilobits per
/// second when set. A delayed request still reaches the server (or a mock).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelayRule {
    pub enabled: bool,
    pub pattern: String,
    pub delay_ms: u64,
    #[serde(default)]
    pub kbps: Option<u32>,
}

impl Rules {
    /// First enabled delay rule matching `url`.
    pub fn delay_for(&self, url: &str) -> Option<&DelayRule> {
        self.delays
            .iter()
            .find(|r| r.enabled && url_matches(&r.pattern, url))
    }

    /// First enabled Map Local rule matching `url`.
    pub fn map_local_for(&self, url: &str) -> Option<&MapLocalRule> {
        self.map_local
            .iter()
            .find(|r| r.enabled && url_matches(&r.pattern, url))
    }

    /// Whether an enabled breakpoint pauses `url` at the request and/or response stage.
    pub fn breakpoint_for(&self, url: &str) -> (bool, bool) {
        self.breakpoints
            .iter()
            .filter(|r| r.enabled && url_matches(&r.pattern, url))
            .fold((false, false), |(req, res), r| {
                (req || r.request, res || r.response)
            })
    }
}

/// Wildcard match of a URL pattern, ignoring case. `*` matches any run of characters,
/// `?` one character. A pattern without `scheme://` matches any scheme, so
/// `api.example.com/users/*` matches both http and https.
pub fn url_matches(pattern: &str, url: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    let pattern = pattern.to_lowercase();
    let url = url.to_lowercase();
    if pattern.contains("://") {
        return glob(&pattern, &url);
    }
    let without_scheme = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    glob(&pattern, without_scheme)
}

/// Iterative wildcard matching with backtracking to the last `*`.
fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_and_scheme_handling() {
        let url = "https://api.example.com/users/42?full=1";
        assert!(url_matches("api.example.com/users/*", url));
        assert!(url_matches("https://api.example.com/users/*", url));
        assert!(!url_matches("http://api.example.com/users/*", url));
        assert!(url_matches("*example.com*", url));
        assert!(url_matches("API.Example.com/users/4?*", url));
        assert!(
            !url_matches("api.example.com/users", url),
            "no implicit prefix match"
        );
        assert!(url_matches("api.example.com/users/42?full=1", url));
        assert!(!url_matches("", url));
        assert!(!url_matches("other.com/*", url));
        assert!(url_matches("*", url));
        assert!(url_matches("a*b*c", "axxbyyc"));
        assert!(!url_matches("a*b*c", "axxbyy"));
    }

    #[test]
    fn first_enabled_map_local_rule_wins() {
        let rule = |enabled, pattern: &str, file: &str| MapLocalRule {
            enabled,
            pattern: pattern.into(),
            file: file.into(),
            status: 200,
        };
        let rules = Rules {
            map_local: vec![
                rule(false, "*/users", "off.json"),
                rule(true, "*/users", "a.json"),
                rule(true, "*", "b.json"),
            ],
            breakpoints: vec![],
            delays: vec![],
        };
        assert_eq!(
            rules.map_local_for("https://x.com/users").unwrap().file,
            PathBuf::from("a.json")
        );
        assert_eq!(
            rules.map_local_for("https://x.com/other").unwrap().file,
            PathBuf::from("b.json")
        );
    }

    #[test]
    fn breakpoint_stages_combine_across_rules() {
        let bp = |enabled, pattern: &str, request, response| BreakpointRule {
            enabled,
            pattern: pattern.into(),
            request,
            response,
        };
        let rules = Rules {
            map_local: vec![],
            breakpoints: vec![
                bp(true, "*/login", true, false),
                bp(true, "*/log*", false, true),
                bp(false, "*", true, true),
            ],
            delays: vec![],
        };
        assert_eq!(rules.breakpoint_for("https://x.com/login"), (true, true));
        assert_eq!(rules.breakpoint_for("https://x.com/logout"), (false, true));
        assert_eq!(rules.breakpoint_for("https://x.com/home"), (false, false));
    }

    #[test]
    fn rules_round_trip_through_json_and_tolerate_missing_sections() {
        let rules = Rules {
            map_local: vec![MapLocalRule {
                enabled: true,
                pattern: "*/a".into(),
                file: "/tmp/a.json".into(),
                status: 201,
            }],
            breakpoints: vec![],
            delays: vec![],
        };
        let json = serde_json::to_string(&rules).unwrap();
        assert_eq!(serde_json::from_str::<Rules>(&json).unwrap(), rules);
        assert_eq!(
            serde_json::from_str::<Rules>("{}").unwrap(),
            Rules::default()
        );
    }
}
