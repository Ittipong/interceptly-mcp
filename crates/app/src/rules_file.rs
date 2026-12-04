//! Saving rules between runs, and the small conversions the rule and breakpoint
//! panels need. Free of Slint so it can be unit-tested.

use std::path::{Path, PathBuf};

use interceptly_core::{Header, MapLocalRule, Rules, SharedRules};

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

/// Changes the shared rules and saves them to `dir`. Response files the app saved in
/// `dir/maps` that no rule uses any more are then deleted, but only once the save
/// worked: until then `rules.json` still points at them.
pub fn change_and_save(
    shared: &SharedRules,
    dir: &Path,
    change: impl FnOnce(&mut Rules),
) -> (Rules, std::io::Result<()>) {
    let (before, snapshot) = {
        let mut rules = shared.write().unwrap_or_else(|e| e.into_inner());
        let before = rules.map_local.clone();
        change(&mut rules);
        (before, rules.clone())
    };
    let saved = save(dir, &snapshot);
    if saved.is_ok() {
        for file in unused_map_files(&dir.join("maps"), &before, &snapshot.map_local) {
            if let Err(e) = std::fs::remove_file(&file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(file = %file.display(), "could not delete unused mock file: {e}");
            }
        }
    }
    (snapshot, saved)
}

/// Files the app wrote into `maps_dir` that a rule change left unused: used by a
/// Map Local rule in `before`, by none in `after`. Files elsewhere are the user's
/// own and are never listed.
pub fn unused_map_files(
    maps_dir: &Path,
    before: &[MapLocalRule],
    after: &[MapLocalRule],
) -> Vec<PathBuf> {
    let mut unused: Vec<PathBuf> = before
        .iter()
        .map(|r| &r.file)
        .filter(|f| f.parent() == Some(maps_dir))
        .filter(|f| !after.iter().any(|r| &r.file == *f))
        .cloned()
        .collect();
    unused.sort();
    unused.dedup();
    unused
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
    use interceptly_core::BreakpointRule;

    fn mock(pattern: &str, file: &Path) -> MapLocalRule {
        MapLocalRule {
            enabled: true,
            pattern: pattern.into(),
            file: file.to_owned(),
            status: 200,
        }
    }

    #[test]
    fn only_unused_files_in_maps_are_unused() {
        let maps = Path::new("/data/maps");
        let a = maps.join("mock_1.json");
        let b = maps.join("mock_2.json");
        let shared = maps.join("shared.json");
        let users_own = Path::new("/Users/me/fixtures/u.json");
        let before = vec![
            mock("a", &a),
            mock("b", &b),
            mock("s1", &shared),
            mock("s2", &shared),
            mock("own", users_own),
        ];
        // Removing everything but `b` and one of the two rules sharing a file.
        let after = vec![mock("b", &b), mock("s2", &shared)];
        assert_eq!(unused_map_files(maps, &before, &after), vec![a.clone()]);
        // The user's own file is never listed, even when no rule uses it.
        assert_eq!(
            unused_map_files(maps, &before, &[]),
            vec![a.clone(), b, shared]
        );
        // A rule that now points at another file (add_mock on the same pattern).
        let replaced = vec![mock("a", &maps.join("mock_3.json"))];
        assert_eq!(unused_map_files(maps, &[mock("a", &a)], &replaced), vec![a]);
        assert!(unused_map_files(maps, &before, &before).is_empty());
    }

    #[test]
    fn saved_rules_load_back() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Rules::default());
        let rules = Rules {
            delays: vec![],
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
        assert!(interceptly_core::url_matches(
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
