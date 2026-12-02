//! Saving rules between runs, and the small conversions the rule and breakpoint
//! panels need. Free of Slint so it can be unit-tested.

use std::path::{Path, PathBuf};

use proxy_core::{Header, Rules};

pub const RULES_FILE: &str = "rules.json";

/// Reads saved rules. A missing file means no rules; a damaged one is kept aside
/// as `rules.json.bad` so the user's work is not overwritten silently.
pub fn load(dir: &Path) -> Rules {
    let path = dir.join(RULES_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Rules::default();
    };
    match serde_json::from_str(&text) {
        Ok(rules) => rules,
        Err(e) => {
            tracing::warn!(
                "{} is not valid ({e}); starting with no rules",
                path.display()
            );
            let _ = std::fs::rename(&path, dir.join("rules.json.bad"));
            Rules::default()
        }
    }
}

/// Writes through a temporary file so a crash never leaves half a file.
pub fn save(dir: &Path, rules: &Rules) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("rules.json.tmp");
    let text = serde_json::to_string_pretty(rules).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, dir.join(RULES_FILE))
}

/// A rule pattern for this exact endpoint: the URL without its query, and when it
/// had one, any query (`?` in a pattern matches the `?` itself).
pub fn pattern_for_url(url: &str) -> String {
    match url.split_once('?') {
        Some((base, _)) => format!("{base}?*"),
        None => url.to_owned(),
    }
}

/// File extension for saving a body of this content type.
pub fn extension_for(content_type: Option<&str>) -> &'static str {
    let ct = content_type.unwrap_or_default().to_ascii_lowercase();
    let essence = ct.split(';').next().unwrap_or_default().trim();
    match essence {
        e if e.contains("json") => "json",
        "text/html" => "html",
        e if e.contains("xml") => "xml",
        e if e.contains("javascript") => "js",
        "text/css" => "css",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        e if e.starts_with("text/") => "txt",
        _ => "bin",
    }
}

/// Where a saved response goes: `<maps>/<host>_<id>.<ext>`, host made file-safe.
pub fn map_file_path(maps_dir: &Path, host: &str, id: u64, content_type: Option<&str>) -> PathBuf {
    let safe: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    maps_dir.join(format!("{safe}_{id}.{}", extension_for(content_type)))
}

/// Headers as the editor shows them: one `name: value` per line.
pub fn headers_to_text(headers: &[Header]) -> String {
    headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parses the editor's header text. Blank lines are skipped; a line without a
/// colon or with an empty name is an error, so a typo is not sent silently.
pub fn text_to_headers(text: &str) -> Result<Vec<Header>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match line.split_once(':') {
            Some((k, v)) if !k.trim().is_empty() => {
                out.push((k.trim().to_owned(), v.trim().to_owned()));
            }
            _ => {
                return Err(format!(
                    "Header line {} needs to look like \"name: value\"",
                    n + 1
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxy_core::{BreakpointRule, MapLocalRule};

    #[test]
    fn saved_rules_load_back() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Rules::default());
        let rules = Rules {
            map_local: vec![MapLocalRule {
                enabled: true,
                pattern: "*/users".into(),
                file: "/tmp/u.json".into(),
                status: 200,
            }],
            breakpoints: vec![BreakpointRule {
                enabled: false,
                pattern: "api.example.com/*".into(),
                request: true,
                response: false,
            }],
        };
        save(dir.path(), &rules).unwrap();
        assert_eq!(load(dir.path()), rules);
    }

    #[test]
    fn damaged_file_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RULES_FILE), "{ not json").unwrap();
        assert_eq!(load(dir.path()), Rules::default());
        assert!(dir.path().join("rules.json.bad").exists());
    }

    #[test]
    fn pattern_keeps_the_endpoint_and_allows_any_query() {
        assert_eq!(
            pattern_for_url("https://a.com/users"),
            "https://a.com/users"
        );
        assert_eq!(
            pattern_for_url("https://a.com/users?page=2"),
            "https://a.com/users?*"
        );
        assert!(proxy_core::url_matches(
            &pattern_for_url("https://a.com/users?page=2"),
            "https://a.com/users?page=9&x=1"
        ));
    }

    #[test]
    fn file_names_are_safe_and_typed() {
        let p = map_file_path(
            Path::new("/m"),
            "api.example.com:8443",
            7,
            Some("application/json; charset=utf-8"),
        );
        assert_eq!(p, Path::new("/m/api.example.com_8443_7.json"));
        assert_eq!(extension_for(Some("text/plain")), "txt");
        assert_eq!(extension_for(None), "bin");
    }

    #[test]
    fn headers_round_trip_and_reject_typos() {
        let h = vec![
            ("accept".to_owned(), "*/*".to_owned()),
            ("x-a".to_owned(), "b: c".to_owned()),
        ];
        let text = headers_to_text(&h);
        assert_eq!(text, "accept: */*\nx-a: b: c");
        assert_eq!(text_to_headers(&format!("{text}\n\n")).unwrap(), h);
        assert!(
            text_to_headers("accept */*")
                .unwrap_err()
                .contains("line 1")
        );
    }
}
