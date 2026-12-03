//! A Chrome window of its own that sends everything, `localhost` included, through
//! the proxy and accepts the proxy's certificates without installing them.
//!
//! The profile is a folder in the app's data folder, kept between launches, so
//! logins made there stay. Chrome only honours `--ignore-certificate-errors-spki-list`
//! with its own `--user-data-dir`, and refuses remote debugging on the default
//! profile, which is why this never touches the user's everyday profile.

use std::path::{Path, PathBuf};

/// Set to a browser executable to use it instead of the ones looked for.
pub const BROWSER_ENV: &str = "MOBILE_DEBUG_PROXY_BROWSER";

/// A Chromium-based browser on this computer: Chrome first, then others.
pub fn find() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(BROWSER_ENV) {
        return Some(PathBuf::from(path));
    }
    candidates().into_iter().find(|p| p.is_file())
}

fn candidates() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        let apps = [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Google Chrome Beta.app/Contents/MacOS/Google Chrome Beta",
            "Chromium.app/Contents/MacOS/Chromium",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Brave Browser.app/Contents/MacOS/Brave Browser",
        ];
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join("Applications"));
        }
        roots
            .iter()
            .flat_map(|r| apps.iter().map(move |a| r.join(a)))
            .collect()
    } else if cfg!(windows) {
        let mut roots = Vec::new();
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(dir) = std::env::var_os(var) {
                roots.push(PathBuf::from(dir));
            }
        }
        let apps = [
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ];
        roots
            .iter()
            .flat_map(|r| apps.iter().map(move |a| r.join(a)))
            .collect()
    } else {
        let names = [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "brave-browser",
        ];
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
            .collect()
    }
}

/// Command-line arguments for the browser.
pub fn args(profile: &Path, proxy_port: u16, spki: &str, url: Option<&str>) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", profile.display()),
        format!("--proxy-server=http://127.0.0.1:{proxy_port}"),
        // Without this Chrome connects to localhost directly, unseen.
        "--proxy-bypass-list=<-loopback>".to_owned(),
        format!("--ignore-certificate-errors-spki-list={spki}"),
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
        // Keep Chrome's own update, sync and safe-browsing calls out of the list.
        "--disable-background-networking".to_owned(),
        "--disable-component-update".to_owned(),
        "--disable-sync".to_owned(),
        "--disable-domain-reliability".to_owned(),
        "--disable-client-side-phishing-detection".to_owned(),
        "--no-pings".to_owned(),
        "--disable-features=OptimizationHints,OptimizationGuideModelDownloading,OptimizationHintsFetching,MediaRouter".to_owned(),
    ];
    if let Some(url) = url {
        // Everything after `--` is a page to open, never a switch.
        args.push("--".to_owned());
        args.push(url.to_owned());
    }
    args
}

/// The process id of a browser already running on `profile`, from the lock file
/// Chromium keeps there (a link to `host-pid`), if that process is still alive.
pub fn running_pid(profile: &Path) -> Option<u32> {
    let target = std::fs::read_link(profile.join("SingletonLock")).ok()?;
    let pid: u32 = target.to_str()?.rsplit('-').next()?.parse().ok()?;
    alive(pid).then_some(pid)
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // Signal 0 checks the process exists without touching it.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(not(unix))]
fn alive(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_uses_the_proxy_for_localhost_and_its_own_profile() {
        let a = args(
            Path::new("/data/browser-profile"),
            49200,
            "abc=",
            Some("http://localhost:5173/"),
        );
        assert!(a.contains(&"--user-data-dir=/data/browser-profile".to_owned()));
        assert!(a.contains(&"--proxy-server=http://127.0.0.1:49200".to_owned()));
        assert!(a.contains(&"--proxy-bypass-list=<-loopback>".to_owned()));
        assert!(a.contains(&"--ignore-certificate-errors-spki-list=abc=".to_owned()));
        assert_eq!(a.last().map(String::as_str), Some("http://localhost:5173/"));
    }

    #[cfg(unix)]
    #[test]
    fn a_lock_file_names_the_running_browser() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        std::os::unix::fs::symlink(format!("my-mac-{me}"), dir.path().join("SingletonLock"))
            .unwrap();
        assert_eq!(running_pid(dir.path()), Some(me));
        let other = tempfile::tempdir().unwrap();
        assert_eq!(running_pid(other.path()), None);
    }
}
