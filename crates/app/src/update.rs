//! Tells the user when a newer version is on GitHub. It does not download or
//! install anything.
//!
//! At most once a day, in the background, the app asks the GitHub API for the
//! releases of the repository. That request is the only thing sent: no telemetry,
//! no identifiers beyond what any HTTPS request carries. The user can switch the
//! check off. Offline or a GitHub error is silent: the next start tries again.
//!
//! A pre-release build (0.3.0-beta.1) is told about newer pre-releases and newer
//! releases. A release build is told only about newer releases. Versions compare
//! as semver. A version the user dismissed is not shown again.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

/// GitHub's list of releases for this app, newest first.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/Ittipong/interceptly-mcp/releases?per_page=30";
/// How often the check runs at most.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
const FILE: &str = "update-check.json";

/// The version of this build, with its pre-release part (from the release tag;
/// see build.rs).
pub const INSTALLED: &str = env!("INTERCEPTLY_VERSION");

/// A newer version and the page to download it from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Available {
    pub version: String,
    pub url: String,
}

/// What is kept between starts, in the data folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    #[serde(default = "yes")]
    enabled: bool,
    /// Unix seconds of the last answer from GitHub.
    #[serde(default)]
    last_checked: Option<u64>,
    /// The newest version that answer offered, if newer than the build that checked.
    #[serde(default)]
    available: Option<Available>,
    /// Versions the user closed the notice for.
    #[serde(default)]
    dismissed: Vec<String>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            enabled: true,
            last_checked: None,
            available: None,
            dismissed: Vec::new(),
        }
    }
}

fn yes() -> bool {
    true
}

/// One entry of GitHub's release list (only the fields used).
#[derive(Debug, Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub html_url: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
}

/// The newest release in `releases` that this build should be told about.
pub fn newest(installed: &str, releases: &[Release]) -> Option<Available> {
    let installed = parse(installed)?;
    let wants_pre = !installed.pre.is_empty();
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| Some((parse(&r.tag_name)?, r)))
        .filter(|(v, r)| wants_pre || (v.pre.is_empty() && !r.prerelease))
        .filter(|(v, _)| *v > installed)
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(v, r)| Available {
            version: v.to_string(),
            url: r.html_url.clone(),
        })
}

/// "v0.3.0-beta.1" or "0.3.0-beta.1".
fn parse(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().trim_start_matches(['v', 'V'])).ok()
}

/// The update check's settings and last result, shared by the window and MCP.
pub struct Updater {
    path: PathBuf,
    url: String,
    installed: String,
    saved: Mutex<Saved>,
}

impl Updater {
    pub fn load(data_dir: &Path) -> Self {
        Self::with(data_dir, RELEASES_URL, INSTALLED)
    }

    /// For tests: another server and installed version.
    pub fn with(data_dir: &Path, url: &str, installed: &str) -> Self {
        let path = data_dir.join(FILE);
        let saved = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            path,
            url: url.to_owned(),
            installed: installed.to_owned(),
            saved: Mutex::new(saved),
        }
    }

    fn saved(&self) -> std::sync::MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, saved: &Saved) {
        if let Ok(text) = serde_json::to_string_pretty(saved) {
            let _ = std::fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")));
            let _ = std::fs::write(&self.path, text);
        }
    }

    pub fn installed(&self) -> &str {
        &self.installed
    }

    pub fn enabled(&self) -> bool {
        self.saved().enabled
    }

    /// Switches the check on or off. Off also hides a notice already found.
    pub fn set_enabled(&self, on: bool) {
        let mut saved = self.saved();
        saved.enabled = on;
        self.save(&saved);
    }

    /// The version to tell the user about now: newer than this build, not
    /// dismissed, and the check is on.
    pub fn notice(&self) -> Option<Available> {
        let found = self.available()?;
        let dismissed = self.saved().dismissed.contains(&found.version);
        (!dismissed).then_some(found)
    }

    /// A newer version found by the last check, dismissed or not (for MCP), while
    /// the check is on.
    pub fn available(&self) -> Option<Available> {
        let saved = self.saved();
        let found = saved.available.clone().filter(|_| saved.enabled)?;
        matches!((parse(&found.version), parse(&self.installed)), (Some(f), Some(i)) if f > i)
            .then_some(found)
    }

    /// Hides the notice for `version` from now on.
    pub fn dismiss(&self, version: &str) {
        let mut saved = self.saved();
        if !saved.dismissed.iter().any(|v| v == version) {
            saved.dismissed.push(version.to_owned());
        }
        self.save(&saved);
    }

    /// Whether a check is due at `now` (Unix seconds).
    pub fn due(&self, now: u64) -> bool {
        let saved = self.saved();
        saved.enabled
            && saved
                .last_checked
                .is_none_or(|t| now.saturating_sub(t) >= CHECK_EVERY.as_secs() || t > now)
    }

    /// Asks GitHub if a check is due, and returns the notice to show (which may
    /// come from an earlier check). Never fails: problems are only logged.
    pub async fn check_if_due(&self) -> Option<Available> {
        let now = now();
        if self.due(now) {
            match fetch(&self.url).await {
                Ok(releases) => {
                    let mut saved = self.saved();
                    saved.last_checked = Some(now);
                    saved.available = newest(&self.installed, &releases);
                    self.save(&saved);
                }
                Err(e) => tracing::debug!(error = %e, "update check skipped"),
            }
        }
        self.notice()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// GET the release list. Plain http is allowed only for the tests' local server.
async fn fetch(url: &str) -> Result<Vec<Release>, String> {
    use http_body_util::{BodyExt, Empty};
    use hyper_util::client::legacy::Client;
    use hyper_util::rt::TokioExecutor;

    let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .with_webpki_roots()
    .with_no_client_auth();
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .build();
    let client: Client<_, Empty<bytes::Bytes>> =
        Client::builder(TokioExecutor::new()).build(connector);
    let request = hyper::Request::get(url)
        .header("user-agent", format!("Interceptly/{INSTALLED}"))
        .header("accept", "application/vnd.github+json")
        .body(Empty::new())
        .map_err(|e| e.to_string())?;
    let response = tokio::time::timeout(TIMEOUT, client.request(request))
        .await
        .map_err(|_| "timed out".to_owned())?
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("GitHub answered {}", response.status()));
    }
    let body = tokio::time::timeout(TIMEOUT, response.into_body().collect())
        .await
        .map_err(|_| "timed out".to_owned())?
        .map_err(|e| e.to_string())?
        .to_bytes();
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

use hyper_rustls::ConfigBuilderExt as _;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn release(tag: &str, prerelease: bool) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: format!("https://example.test/releases/{tag}"),
            prerelease,
            draft: false,
        }
    }

    #[test]
    fn a_beta_build_hears_about_newer_betas_and_releases() {
        let list = [
            release("v0.3.0-beta.2", true),
            release("v0.2.0", false),
            release("v0.3.0-beta.1", true),
        ];
        let found = newest("0.3.0-beta.1", &list).unwrap();
        assert_eq!(found.version, "0.3.0-beta.2");
        assert_eq!(found.url, "https://example.test/releases/v0.3.0-beta.2");

        // The release of the same version is newer than any of its betas.
        let list = [release("v0.3.0", false), release("v0.3.0-beta.2", true)];
        assert_eq!(newest("0.3.0-beta.2", &list).unwrap().version, "0.3.0");

        // beta.10 is newer than beta.9 (numbers, not text).
        let list = [
            release("v0.3.0-beta.10", true),
            release("v0.3.0-beta.9", true),
        ];
        assert_eq!(
            newest("0.3.0-beta.9", &list).unwrap().version,
            "0.3.0-beta.10"
        );
    }

    #[test]
    fn a_release_build_hears_only_about_releases() {
        let list = [
            release("v0.4.0-beta.1", true),
            release("v0.3.1", false),
            release("v0.3.0", false),
        ];
        assert_eq!(newest("0.3.0", &list).unwrap().version, "0.3.1");
        // A tag with a suffix counts as a pre-release even if not marked as one.
        let list = [release("v0.4.0-rc.1", false)];
        assert_eq!(newest("0.3.0", &list), None);
    }

    #[test]
    fn nothing_newer_drafts_and_odd_tags() {
        let mut draft = release("v9.0.0", false);
        draft.draft = true;
        let list = [
            draft,
            release("nightly", true),
            release("v0.3.0", false),
            release("v0.2.0", false),
        ];
        assert_eq!(newest("0.3.0", &list), None);
        assert_eq!(newest("not a version", &list), None);
    }

    /// A stand-in for GitHub: answers every request with `body`, counting them.
    async fn fake_github(status: u16, body: &'static str) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        (format!("http://{addr}/releases"), hits)
    }

    const LIST: &str = r#"[
        {"tag_name": "v0.3.0-beta.2", "html_url": "https://example.test/b2", "prerelease": true, "draft": false},
        {"tag_name": "v0.3.0-beta.1", "html_url": "https://example.test/b1", "prerelease": true, "draft": false}
    ]"#;

    #[tokio::test]
    async fn finds_a_new_version_then_waits_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let (url, hits) = fake_github(200, LIST).await;
        let updater = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        let found = updater.check_if_due().await.unwrap();
        assert_eq!(found.version, "0.3.0-beta.2");
        assert_eq!(found.url, "https://example.test/b2");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // The next start the same day shows the notice without asking again.
        let again = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        assert_eq!(again.check_if_due().await.unwrap().version, "0.3.0-beta.2");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // After updating, the same notice is no longer newer.
        let updated = Updater::with(dir.path(), &url, "0.3.0-beta.2");
        assert_eq!(updated.notice(), None);
    }

    #[tokio::test]
    async fn a_dismissed_version_is_not_shown_again() {
        let dir = tempfile::tempdir().unwrap();
        let (url, _) = fake_github(200, LIST).await;
        let updater = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        let found = updater.check_if_due().await.unwrap();
        updater.dismiss(&found.version);
        assert_eq!(updater.notice(), None);
        // The assistant can still be told about it.
        assert_eq!(updater.available().unwrap().version, "0.3.0-beta.2");
        // Also after a restart.
        let restarted = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        assert_eq!(restarted.check_if_due().await, None);
    }

    #[tokio::test]
    async fn switched_off_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (url, hits) = fake_github(200, LIST).await;
        let updater = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        updater.set_enabled(false);
        assert_eq!(updater.check_if_due().await, None);
        assert!(!updater.due(now()));
        // The setting is kept across starts.
        let restarted = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        assert!(!restarted.enabled());
        assert_eq!(restarted.check_if_due().await, None);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn offline_or_an_error_is_silent_and_tried_again_later() {
        let dir = tempfile::tempdir().unwrap();
        // Nothing listens on this port.
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };
        let offline = Updater::with(dir.path(), &format!("http://{closed}/"), "0.3.0-beta.1");
        assert_eq!(offline.check_if_due().await, None);
        assert!(offline.due(now()), "a failed check does not count as done");

        let (url, hits) = fake_github(500, "{}").await;
        let failing = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        assert_eq!(failing.check_if_due().await, None);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(failing.due(now()));

        let (url, _) = fake_github(200, "not json").await;
        let garbled = Updater::with(dir.path(), &url, "0.3.0-beta.1");
        assert_eq!(garbled.check_if_due().await, None);
    }

    #[test]
    fn installed_version_matches_the_crate() {
        // The tag's version (0.3.0-beta.1) must belong to this crate's 0.3.0.
        let installed = parse(INSTALLED).unwrap();
        let krate = parse(env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(
            (installed.major, installed.minor, installed.patch),
            (krate.major, krate.minor, krate.patch)
        );
    }
}
