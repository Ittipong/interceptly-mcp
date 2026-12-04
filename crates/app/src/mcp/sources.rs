//! Tools for traffic from sources other than a device: the browser the app opens,
//! commands it runs (local services, scripts), project setup, traces, delays,
//! the upstream proxy, and finding out why traffic is missing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use interceptly_core::{DelayRule, Upstream, host_matches, normalize_host};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hub::{Hub, UiCommand};
use crate::launch::env::{
    ProxySettings, export_lines, label, local_links, makeflags, proxy_vars, read_dotenv,
    through_route,
};
use crate::launch::{BROWSER_SOURCE, Routed, State, chrome, ports};
use crate::project::{self, ProjectFile};
use crate::store::{Entry, Outcome};
use crate::trace::{self, Names};

const UPSTREAM_FILE: &str = "upstream.json";
const BROWSER_FILE: &str = "browser.json";

// ---- arguments ----

#[derive(Deserialize)]
pub struct OpenBrowserArgs {
    url: Option<String>,
}

#[derive(Deserialize)]
pub struct RunArgs {
    command: String,
    cwd: String,
    name: Option<String>,
    port: Option<u16>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    replace_running: bool,
    #[serde(default)]
    print_only: bool,
}

#[derive(Deserialize)]
pub struct ListProcessesArgs {
    output_lines: Option<usize>,
}

#[derive(Deserialize)]
pub struct ProcessArgs {
    id: u32,
}

#[derive(Deserialize)]
pub struct SetupArgs {
    path: String,
    write: Option<bool>,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
pub struct TraceArgs {
    id: u64,
}

#[derive(Deserialize)]
pub struct DelayArgs {
    url_pattern: String,
    delay_ms: u64,
    kbps: Option<u32>,
}

#[derive(Deserialize)]
pub struct UpstreamArgs {
    url: Option<String>,
    #[serde(default)]
    bypass: Vec<String>,
}

#[derive(Deserialize)]
pub struct TrustArgs {
    #[serde(default)]
    remove: bool,
}

#[derive(Deserialize)]
pub struct DiagnoseArgs {
    target: Option<String>,
    #[serde(default)]
    fix: bool,
}

// ---- upstream proxy ----

#[derive(Serialize, Deserialize)]
struct SavedUpstream {
    url: String,
    #[serde(default)]
    bypass: Vec<String>,
}

/// The upstream proxy saved by `set_upstream_proxy`, if any.
pub fn load_upstream(dir: &Path) -> Option<Upstream> {
    let text = std::fs::read_to_string(dir.join(UPSTREAM_FILE)).ok()?;
    let saved: SavedUpstream = serde_json::from_str(&text).ok()?;
    Upstream::parse(&saved.url, &saved.bypass).ok()
}

/// Saved readable by this user only: the address can hold a password.
fn save_upstream(dir: &Path, saved: Option<&SavedUpstream>) -> Result<(), String> {
    let path = dir.join(UPSTREAM_FILE);
    let Some(saved) = saved else {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    };
    let text = serde_json::to_string_pretty(saved).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(
        &mut options.open(&path).map_err(|e| e.to_string())?,
        text.as_bytes(),
    )
    .map_err(|e| e.to_string())
}

pub fn upstream_json(hub: &Hub) -> Value {
    match hub
        .upstream
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        Some(u) => json!({
            "address": u.address(),
            "with_credentials": u.has_credentials(),
            "bypass": u.bypass(),
        }),
        None => Value::Null,
    }
}

pub fn set_upstream_proxy(hub: &Hub, a: UpstreamArgs) -> Result<Value, String> {
    let url = a.url.map(|u| u.trim().to_owned()).filter(|u| !u.is_empty());
    let upstream = match &url {
        Some(u) => Some(Upstream::parse(u, &a.bypass)?),
        None => None,
    };
    let saved = url.map(|url| SavedUpstream {
        url,
        bypass: a.bypass.clone(),
    });
    save_upstream(&hub.data_dir, saved.as_ref())?;
    *hub.upstream.write().unwrap_or_else(|e| e.into_inner()) = upstream;
    Ok(json!({
        "upstream_proxy": upstream_json(hub),
        "note": "Applies to new connections. This computer's own services are always reached directly. Hosts whose HTTPS is not decrypted, and WebSockets, still connect directly.",
    }))
}

/// The proxy macOS is set to use for HTTPS, if any (a company proxy).
pub fn system_proxy() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = std::process::Command::new("scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |name: &str| {
        text.lines()
            .find_map(|l| l.trim().strip_prefix(name)?.trim().strip_prefix(':'))
            .map(|v| v.trim().to_owned())
    };
    if field("HTTPSEnable").as_deref() != Some("1") {
        return None;
    }
    Some(format!("{}:{}", field("HTTPSProxy")?, field("HTTPSPort")?))
}

// ---- browser ----

pub async fn open_browser(hub: &Hub, a: OpenBrowserArgs) -> Result<Value, String> {
    let launcher = hub.launcher()?;
    let browser = chrome::find().ok_or(
        "No Chrome, Chromium, Edge or Brave was found. Install Chrome, or set INTERCEPTLY_BROWSER to a Chromium-based browser's executable and restart the app.",
    )?;
    let port = launcher.browser_port().await?;
    let spki = launcher.ca().spki_sha256().map_err(|e| e.to_string())?;
    let profile = launcher.browser_profile();
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;

    let url = a.url.map(|u| u.trim().to_owned()).filter(|u| !u.is_empty());
    let url = url
        .map(|u| {
            let u = if u.contains("://") {
                u
            } else if u.starts_with("localhost") || u.starts_with("127.") {
                format!("http://{u}")
            } else {
                format!("https://{u}")
            };
            let lower = u.to_ascii_lowercase();
            if (lower.starts_with("http://") || lower.starts_with("https://"))
                && host_of(&u).is_some()
                && !u.chars().any(char::is_whitespace)
            {
                Ok(u)
            } else {
                Err(format!("{u} is not an http:// or https:// address."))
            }
        })
        .transpose()?;

    // A window left open from an earlier run of the app still points at that
    // run's listener; close it so the new one uses this run's.
    let saved = launcher.data_dir.join(BROWSER_FILE);
    let launched_port: Option<u16> = std::fs::read_to_string(&saved)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["port"].as_u64())
        .and_then(|p| u16::try_from(p).ok());
    let mut restarted = false;
    if let Some(pid) = chrome::running_pid(&profile)
        && launched_port != Some(port)
    {
        tokio::task::spawn_blocking(move || ports_kill(pid))
            .await
            .map_err(|e| e.to_string())?;
        restarted = true;
    }
    let reused = chrome::running_pid(&profile).is_some();
    std::process::Command::new(&browser)
        .args(chrome::args(&profile, port, &spki, url.as_deref()))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", browser.display()))?;
    let _ = std::fs::write(&saved, json!({ "port": port }).to_string());

    let mut decrypting = None;
    if let Some(host) = url.as_deref().and_then(host_of) {
        let needs = !hub
            .decryption
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .decrypts(&host);
        if needs {
            let h = host.clone();
            hub.ask_ui(|tx| {
                UiCommand::EditDomains(
                    Box::new(move |_, d| {
                        d.add(&h);
                        Ok(Value::Null)
                    }),
                    tx,
                )
            })
            .await??;
            decrypting = Some(host);
        }
    }
    Ok(json!({
        "opened": url,
        "browser": browser.display().to_string(),
        "profile": profile.display().to_string(),
        "window": if reused { "a new tab in the browser window already open" } else if restarted { "restarted the browser window left from an earlier run" } else { "a new browser window" },
        "source": BROWSER_SOURCE,
        "now_decrypting": decrypting,
        "next": "Requests from this window, localhost included, are listed with source \"browser\" (list_requests source=browser). Log in once in this window if the site needs it; the profile is kept for next time. Chrome may show a banner about an unsupported command-line flag: that is the setting that lets it accept the proxy's certificate without installing it.",
    }))
}

fn ports_kill(pid: u32) {
    crate::launch::process::kill_pid(pid);
}

pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    };
    let host = normalize_host(host);
    (!host.is_empty()).then_some(host)
}

// ---- commands ----

/// Whether macOS trusts the proxy's certificate (needed for Go, which ignores
/// SSL_CERT_FILE on macOS).
pub fn system_trusts(ca: &Path) -> Option<bool> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    std::process::Command::new("security")
        .arg("verify-cert")
        .arg("-c")
        .arg(ca)
        .output()
        .ok()
        .map(|o| o.status.success())
}

fn is_go(command: &str, cwd: &Path) -> bool {
    let first = command.split_whitespace().next().unwrap_or_default();
    first == "go" || first == "air" || cwd.join("go.mod").is_file()
}

pub async fn run_with_proxy(hub: &Hub, a: RunArgs) -> Result<Value, String> {
    let launcher = hub.launcher()?;
    let cwd = PathBuf::from(a.cwd.trim());
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err(format!(
            "cwd must be an existing folder given as an absolute path, not {}",
            a.cwd
        ));
    }
    let command = a.command.trim().to_owned();
    if command.is_empty() {
        return Err("command is empty".into());
    }
    if let Some(bad) = a.env.keys().find(|k| injects_code(k)) {
        return Err(format!(
            "{bad} changes what every program loads, so it is not accepted here. Set it in the project yourself if it is really needed."
        ));
    }
    if !a.print_only
        && !hub
            .commands_allowed
            .load(std::sync::atomic::Ordering::Relaxed)
    {
        return Err("Running commands is switched off in the app (MCP panel). Use print_only: true to get shell lines the developer can run.".into());
    }
    let status = hub.status();
    let proxy_port = status
        .listen
        .map(|l| l.port())
        .ok_or("The proxy is stopped. Start it with set_proxy_running first.")?;

    let project = project::find(&cwd);
    let service = project
        .as_ref()
        .and_then(|(root, file)| file.service_for(root, &cwd).map(|(n, s)| (n, s.clone())));
    let name = a
        .name
        .clone()
        .or_else(|| service.as_ref().map(|(n, _)| n.clone()))
        .or_else(|| cwd.file_name().and_then(|n| n.to_str()).map(str::to_owned))
        .unwrap_or_else(|| "command".into());
    let name = label(&name);

    // Settings the command will see: .env files, then the project file's known
    // calls not set there, then what the caller passed.
    let mut vars = read_dotenv(&cwd);
    if let Some((_, s)) = &service {
        for (k, url) in &s.calls {
            if !vars.iter().any(|(v, _)| v == k) {
                vars.push((k.clone(), url.clone()));
            }
        }
    }
    for (k, v) in &a.env {
        vars.retain(|(old, _)| old != k);
        vars.push((k.clone(), v.clone()));
    }
    let own_port = a
        .port
        .or_else(|| service.as_ref().and_then(|(_, s)| s.port))
        .or_else(|| {
            vars.iter()
                .find(|(k, _)| k == "PORT")
                .and_then(|(_, v)| v.parse().ok())
        });
    if let Some((root, file)) = &project {
        remember_project(hub, root, file);
    }
    let mut skip = vec![proxy_port];
    skip.extend(own_port);
    let services = launcher.services();
    let mut routed = Vec::new();
    let mut overrides: Vec<(String, String)> = Vec::new();
    for link in local_links(&vars, &skip) {
        let port = launcher.route(&name, &link.target).await?;
        let now = through_route(&link.url, port);
        routed.push(Routed {
            var: link.var.clone(),
            was: link.url.clone(),
            now: now.clone(),
            to: services
                .get(&link.port)
                .cloned()
                .unwrap_or_else(|| link.target.clone()),
        });
        overrides.push((link.var, now));
    }

    let mut warnings = Vec::new();
    let go_untrusted = is_go(&command, &cwd) && system_trusts(&status.ca_path) == Some(false);
    if go_untrusted {
        warnings.push("Go on macOS only trusts certificates in the keychain, so this command's HTTPS calls to the internet go direct (not listed) for now. To see them too: trust_certificate (macOS asks for your password once), then stop_process and run_with_proxy again.".to_owned());
    }
    let bundle = launcher.ca_bundle();
    // Its own listener names its traffic whatever the runtime; the name in the
    // address is for clients that do send it.
    let labelled_port = launcher.labelled_port(&name).await?;
    let mut env = proxy_vars(&ProxySettings {
        label: &name,
        proxy_port: labelled_port,
        bypass_local: !routed.is_empty(),
        ca_file: &status.ca_path,
        ca_bundle: bundle.as_deref(),
        https: !go_untrusted,
    });
    env.extend(overrides.iter().cloned());
    for (k, v) in &a.env {
        if !overrides.iter().any(|(o, _)| o == k) {
            env.push((k.clone(), v.clone()));
        }
    }
    if let Some(flags) = makeflags(
        &command,
        std::env::var("MAKEFLAGS").ok().as_deref(),
        &overrides,
    ) {
        env.push(("MAKEFLAGS".into(), flags));
    }
    if let Some(port) = own_port {
        launcher.remember_service(port, &name);
    }

    let routes_json: Vec<Value> = routed
        .iter()
        .map(|r| json!({ "setting": r.var, "was": hub.redactor.url(&r.was), "now": r.now, "to": r.to }))
        .collect();
    if a.print_only {
        return Ok(json!({
            "name": name,
            "routes": routes_json,
            "shell": format!("{}\ncd '{}' && {command}", export_lines(&env).join("\n"), cwd.display()),
            "warnings": warnings,
            "next": "Run these lines in a terminal (or your own shell tool). Requests are listed with this name as their source.",
        }));
    }

    let mut replaced = None;
    if let Some(port) = own_port
        && let Some(l) = tokio::task::spawn_blocking(move || ports::on_port(port))
            .await
            .map_err(|e| e.to_string())?
    {
        let (_, cmd) = ports::describe(l.pid);
        if !a.replace_running {
            return Err(format!(
                "Port {port} is already in use by {} (pid {}{}). Pass replace_running: true to stop it and start this command instead, or stop it yourself.",
                l.program,
                l.pid,
                cmd.map(|c| format!(", {c}")).unwrap_or_default()
            ));
        }
        let pid = l.pid;
        tokio::task::spawn_blocking(move || crate::launch::process::kill_pid(pid))
            .await
            .map_err(|e| e.to_string())?;
        for _ in 0..50 {
            if ports::on_port(port).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        replaced = Some(json!({ "pid": pid, "program": l.program, "command": cmd }));
    }

    let p = launcher.start(name.clone(), command, &cwd, env, own_port, routed)?;
    // Most failures (missing tool, port taken, syntax error) show within a moment.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let state = p.state();
    Ok(json!({
        "id": p.id,
        "pid": p.pid,
        "name": name,
        "source": name,
        "port": own_port,
        "state": state_text(&state),
        "routes": routes_json,
        "replaced": replaced,
        "output": p.tail(15).iter().map(|l| hub.redactor.body(l, None)).collect::<Vec<_>>(),
        "warnings": warnings,
        "next": format!("Its requests are listed with source \"{name}\" (list_requests source={name}); calls through the routes above are too. list_processes shows its output; stop_process ends it."),
    }))
}

/// Settings that make programs load extra code; an assistant has no business setting them.
fn injects_code(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    k.starts_with("LD_")
        || k.starts_with("DYLD_")
        || k.starts_with("GIT_")
        || k.starts_with("NPM_CONFIG_")
        || k.starts_with("CARGO_")
        || matches!(
            k.as_str(),
            "NODE_OPTIONS"
                | "BASH_ENV"
                | "ENV"
                | "ZDOTDIR"
                | "PYTHONSTARTUP"
                | "PYTHONPATH"
                | "PERL5OPT"
                | "PERL5LIB"
                | "RUBYOPT"
                | "RUBYLIB"
                | "JAVA_TOOL_OPTIONS"
                | "_JAVA_OPTIONS"
                | "PROMPT_COMMAND"
                | "PATH"
                | "SHELL"
                | "HOME"
        )
}

fn state_text(s: &State) -> String {
    match s {
        State::Running => "running".into(),
        State::Stopped => "stopped".into(),
        State::Exited(Some(code)) => format!("exited with code {code}"),
        State::Exited(None) => "ended by a signal".into(),
    }
}

fn remember_project(hub: &Hub, root: &Path, file: &ProjectFile) {
    let _ = root;
    if let Ok(l) = hub.launcher() {
        for (name, s) in &file.services {
            if let Some(port) = s.port {
                l.remember_service(port, name);
            }
        }
    }
}

fn requests_from(hub: &Hub, source: &str) -> usize {
    hub.traffic()
        .entries()
        .iter()
        .filter(|e| e.request.source.as_deref() == Some(source))
        .count()
}

pub fn list_processes(hub: &Hub, a: ListProcessesArgs) -> Result<Value, String> {
    let launcher = hub.launcher()?;
    let lines = a.output_lines.unwrap_or(20).min(500);
    let list: Vec<Value> = launcher
        .processes()
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "command": p.command,
                "cwd": p.cwd.display().to_string(),
                "pid": p.pid,
                "port": p.port,
                "state": state_text(&p.state()),
                "started": p.started.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default(),
                "requests_seen": requests_from(hub, &p.name),
                "routes": p.routed.iter().map(|r| json!({"setting": r.var, "now": r.now, "to": r.to})).collect::<Vec<_>>(),
                "output": p.tail(lines).iter().map(|l| hub.redactor.body(l, None)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "processes": list }))
}

pub fn stop_process(hub: &Hub, a: ProcessArgs) -> Result<Value, String> {
    let p = hub
        .launcher()?
        .process(a.id)
        .ok_or_else(|| format!("No process {}. Call list_processes.", a.id))?;
    let was_running = p.stop();
    Ok(json!({ "id": p.id, "stopped": was_running, "state": state_text(&p.state()) }))
}

// ---- project setup ----

pub fn backend_setup(hub: &Hub, a: SetupArgs) -> Result<Value, String> {
    let root = PathBuf::from(a.path.trim());
    if !root.is_absolute() || !root.is_dir() {
        return Err(format!(
            "path must be an existing folder given as an absolute path, not {}",
            a.path
        ));
    }
    let found = project::scan(&root);
    if found.is_empty() {
        return Err(format!(
            "No services found in {} or the folders in it (looked for go.mod, package.json, pyproject.toml, Cargo.toml, ...).",
            root.display()
        ));
    }
    let file = ProjectFile::from_found(&found);
    remember_project(hub, &root, &file);
    let yaml = file.to_yaml();
    let path = root.join(project::FILE_NAME);
    let existing = std::fs::read_to_string(&path).ok();
    let write = a.write.unwrap_or(true);
    let written = match &existing {
        Some(old) if old == &yaml => false,
        Some(_) if !a.overwrite => false,
        _ if !write => false,
        _ => {
            std::fs::write(&path, &yaml)
                .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
            true
        }
    };
    let services: Vec<Value> = found
        .iter()
        .map(|f| {
            json!({
                "name": f.name,
                "dir": f.dir,
                "kind": f.kind,
                "port": f.port,
                "port_from": f.port_from,
                "run": f.run,
                "run_from": f.run_from,
                "calls": f.calls.iter().map(|(k, (url, from))| json!({"setting": k, "url": url, "seen_in": from})).collect::<Vec<_>>(),
                "running_now": f.running,
            })
        })
        .collect();
    let note = match (&existing, written) {
        (Some(_), false) if existing.as_deref() != Some(yaml.as_str()) => {
            "A different .interceptly.yml is already there and was kept. Compare it with proposed_file; pass overwrite: true to replace it."
        }
        (_, true) => {
            "Wrote .interceptly.yml. Review it (ports, commands, calls) and commit it if the team should share it."
        }
        _ if !write => "Not written (write: false).",
        _ => ".interceptly.yml is already up to date.",
    };
    Ok(json!({
        "file": path.display().to_string(),
        "written": written,
        "note": note,
        "services": services,
        "proposed_file": yaml,
        "next": "Start each service through the proxy with run_with_proxy (command from run, cwd = the service folder; replace_running: true if it is already running). Calls between them then go through routes and show up with the caller as source.",
    }))
}

// ---- trace ----

pub fn get_trace(hub: &Hub, a: TraceArgs) -> Result<Value, String> {
    let services = hub.launcher().map(|l| l.services()).unwrap_or_default();
    let traffic = hub.traffic();
    let entries = traffic.entries();
    let names = Names {
        services: &services,
    };
    let t = trace::build(entries, a.id, &names)
        .ok_or_else(|| format!("No request #{}. It may have been cleared.", a.id))?;
    let by_id: BTreeMap<u64, &Entry> = entries.iter().map(|e| (e.request.id, e)).collect();
    let first = t.hops.iter().map(|h| h.start).min();
    let mut failing: Vec<u64> = Vec::new();
    let hops: Vec<Value> = t
        .hops
        .iter()
        .map(|h| {
            let e = by_id[&h.id];
            let mut v = json!({
                "id": h.id,
                "depth": h.depth,
                "parent": h.parent,
                "from": h.from,
                "to": h.to,
                "method": e.request.method,
                "url": hub.redactor.url(&e.request.url),
                "link": h.link.as_str(),
                "start_ms": first.and_then(|f| h.start.duration_since(f).ok()).map(|d| d.as_millis()),
                "duration_ms": h.duration.map(|d| d.as_millis()),
            });
            match &e.outcome {
                Outcome::Done(r) => {
                    v["status"] = json!(r.status);
                    if r.status >= 400 {
                        failing.push(h.id);
                    }
                    if let Some(n) = &r.note {
                        v["note"] = json!(n);
                    }
                }
                Outcome::Failed(err) => {
                    v["failed"] = json!(hub.redactor.body(err, None));
                    failing.push(h.id);
                }
                Outcome::Pending => v["state"] = json!("waiting for the response"),
            }
            v
        })
        .collect();
    // A hop that answered 2xx while a call it made failed: the error was swallowed.
    let swallowed: Vec<u64> = t
        .hops
        .iter()
        .filter(|h| matches!(&by_id[&h.id].outcome, Outcome::Done(r) if r.status < 400))
        .filter(|h| {
            t.hops
                .iter()
                .any(|c| c.parent == Some(h.id) && failing.contains(&c.id))
        })
        .map(|h| h.id)
        .collect();
    let total = t
        .hops
        .iter()
        .filter_map(|h| h.start.checked_add(h.duration?))
        .max()
        .zip(first)
        .and_then(|(end, start)| end.duration_since(start).ok())
        .map(|d| d.as_millis());
    let services: std::collections::BTreeSet<&str> = t
        .hops
        .iter()
        .flat_map(|h| [h.from.as_str(), h.to.as_str()])
        .collect();
    Ok(json!({
        "asked": a.id,
        "linked_by": t.keys,
        "hop_count": hops.len(),
        "services": services,
        "total_ms": total,
        "first_failure": failing.first(),
        "swallowed_errors": swallowed,
        "hops": hops,
        "how_to_read": "Hops are in call order, each after its parent (depth = nesting). link: header = shares a trace or request id with the one asked about; timing = sent by a service while it was answering its parent, so likely but not certain. swallowed_errors lists hops that answered 2xx although a call they made failed. Use get_request for headers and bodies.",
    }))
}

// ---- delays ----

pub fn delay_rule(a: DelayArgs) -> Result<DelayRule, String> {
    if a.delay_ms > 120_000 {
        return Err("delay_ms must be at most 120000 (two minutes)".into());
    }
    if a.kbps == Some(0) {
        return Err("kbps must be at least 1".into());
    }
    if a.delay_ms == 0 && a.kbps.is_none() {
        return Err("Set delay_ms, kbps, or both.".into());
    }
    let pattern = a.url_pattern.trim();
    if pattern.is_empty() {
        return Err("url_pattern is empty".into());
    }
    Ok(DelayRule {
        enabled: true,
        pattern: pattern.to_owned(),
        delay_ms: a.delay_ms,
        kbps: a.kbps,
    })
}

// ---- certificate ----

pub async fn trust_certificate(hub: &Hub, a: TrustArgs) -> Result<Value, String> {
    let ca = hub.status().ca_path;
    if !cfg!(target_os = "macos") {
        return Ok(json!({
            "done": false,
            "steps": if cfg!(windows) {
                vec![format!("certutil -user -addstore Root \"{}\"", ca.display())]
            } else {
                vec![
                    format!("sudo cp '{}' /usr/local/share/ca-certificates/interceptly.crt", ca.display()),
                    "sudo update-ca-certificates".to_owned(),
                ]
            },
            "note": "Run these in a terminal; they need the developer's permission.",
        }));
    }
    let keychain = dirs::home_dir()
        .ok_or("no home folder")?
        .join("Library/Keychains/login.keychain-db");
    let ca2 = ca.clone();
    let out = tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("security");
        if a.remove {
            cmd.arg("remove-trusted-cert").arg(&ca2);
        } else {
            cmd.args(["add-trusted-cert", "-r", "trustRoot", "-k"])
                .arg(&keychain)
                .arg(&ca2);
        }
        cmd.output()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let trusted = system_trusts(&ca);
    if !out.status.success() {
        return Err(format!(
            "macOS did not change the trust setting: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(json!({
        "trusted_by_this_mac": trusted,
        "note": if a.remove { "This Mac no longer trusts the proxy's certificate." } else { "This Mac now trusts the proxy's certificate (for this user). Commands started with run_with_proxy after this can have their HTTPS decrypted, Go included. trust_certificate with remove: true undoes it." },
    }))
}

// ---- diagnose ----

struct Finding {
    problem: String,
    fix: String,
    fixed: bool,
}

impl Finding {
    fn new(problem: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            problem: problem.into(),
            fix: fix.into(),
            fixed: false,
        }
    }
}

pub async fn diagnose(hub: &Hub, a: DiagnoseArgs) -> Result<Value, String> {
    let mut f: Vec<Finding> = Vec::new();
    let mut ok: Vec<String> = Vec::new();
    let status = hub.status();

    match status.listen {
        None => {
            let mut x = Finding::new(
                "The proxy is stopped, so nothing that uses it can be seen (or reach the internet).",
                "set_proxy_running with running: true",
            );
            if a.fix {
                x.fixed = hub
                    .ask_ui(|tx| UiCommand::SetProxyRunning(true, tx))
                    .await?
                    .is_ok();
            }
            f.push(x);
        }
        Some(addr) => ok.push(format!("The proxy is running on port {}.", addr.port())),
    }
    if !hub.recording() {
        let mut x = Finding::new(
            "Recording is paused: traffic flows but new requests are not listed.",
            "set_recording with recording: true",
        );
        if a.fix {
            hub.set_recording(true);
            x.fixed = true;
        }
        f.push(x);
    }
    let paused = hub.paused().len();
    if paused > 0 {
        f.push(Finding::new(
            format!("{paused} message(s) are held at a breakpoint; the app or service that sent them is waiting."),
            "list_paused, then resume_paused or resume_all_paused",
        ));
    }

    let launcher = hub.launcher()?;
    let mut go_programs = Vec::new();
    let mut node_programs = Vec::new();
    for p in launcher.processes() {
        let seen = requests_from(hub, &p.name);
        let running = p.state() == State::Running;
        match p.state() {
            State::Running if seen == 0 && !p.routed.is_empty() => f.push(Finding::new(
                format!("{} (process {}) is running but nothing from it has been seen yet.", p.name, p.id),
                format!(
                    "Make it call another service or the internet. If it still shows nothing, it may not read the settings that were pointed at routes ({}): check list_processes output, or whether it builds those URLs another way.",
                    p.routed.iter().map(|r| r.var.as_str()).collect::<Vec<_>>().join(", ")
                ),
            )),
            State::Running => ok.push(format!("{} is running; {seen} request(s) from it so far.", p.name)),
            State::Exited(Some(0)) => ok.push(format!("{} finished; {seen} request(s) from it.", p.name)),
            State::Exited(code) => f.push(Finding::new(
                format!(
                    "{} (process {}) {}. Last output: {}",
                    p.name,
                    p.id,
                    state_text(&State::Exited(code)),
                    hub.redactor.body(&p.tail(5).join(" | "), None)
                ),
                "Fix the error shown, then run_with_proxy again.",
            )),
            State::Stopped => {}
        }
        if running && is_go(&p.command, &p.cwd) {
            go_programs.push(p.name.clone());
        }
        if running
            && (p.command.contains("node")
                || p.command.contains("npm")
                || p.cwd.join("package.json").is_file())
        {
            node_programs.push(p.name.clone());
        }
    }
    if !go_programs.is_empty() && system_trusts(&status.ca_path) == Some(false) {
        f.push(Finding::new(
            format!(
                "Go programs ({}) only trust certificates in the macOS keychain, so their HTTPS calls to the internet go direct and are not listed. Their calls to other local services are listed.",
                go_programs.join(", ")
            ),
            "trust_certificate, then stop_process and run_with_proxy again",
        ));
    }
    if !node_programs.is_empty()
        && let Some(v) = node_version()
        && !node_proxies_https_module(&v)
    {
        f.push(Finding::new(
            format!(
                "Node {v} ({}) sends fetch() through the proxy but not the http/https modules (axios, got, older SDKs), so those calls to the internet are not listed.",
                node_programs.join(", ")
            ),
            "Use Node 24.5+ or 22.21+; local calls through routes are listed either way.",
        ));
    }

    if let Some(target) = a.target.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        diagnose_target(hub, target, a.fix, &mut f, &mut ok).await?;
    }

    let upstream = hub
        .upstream
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(system) = system_proxy() {
        if upstream.is_none() {
            f.push(Finding::new(
                format!("This Mac uses a proxy ({system}) for HTTPS, but the debug proxy connects directly, so sites only reachable through it (staging behind a VPN) fail."),
                format!("set_upstream_proxy with url: http://{system}"),
            ));
        } else {
            ok.push("An upstream proxy is set.".into());
        }
    }

    let recent_failures: BTreeMap<String, usize> = hub
        .traffic()
        .entries()
        .iter()
        .rev()
        .take(200)
        .filter_map(|e| match &e.outcome {
            Outcome::Failed(err) => Some(err.chars().take(160).collect::<String>()),
            _ => None,
        })
        .fold(BTreeMap::new(), |mut m, e| {
            *m.entry(e).or_insert(0) += 1;
            m
        });
    for (err, n) in &recent_failures {
        let fix = if err.contains("dns") || err.contains("lookup") {
            "The name does not resolve from this computer: check the VPN, or set_upstream_proxy to the company proxy."
        } else if err.contains("certificate") || err.contains("tls") {
            "TLS to the server failed: a server with a private certificate cannot be decrypted; set_decryption to leave that host encrypted."
        } else if err.contains("upstream proxy") {
            "The upstream proxy refused or could not be reached: check its address and credentials with set_upstream_proxy."
        } else if err.contains("refused") {
            "Nothing listens there: is that service running (list_processes)?"
        } else {
            "See get_request for the request."
        };
        f.push(Finding::new(
            format!("{n} recent request(s) failed: {err}"),
            fix,
        ));
    }

    Ok(json!({
        "problems": f.iter().map(|x| json!({"problem": x.problem, "fix": x.fix, "fixed": x.fixed})).collect::<Vec<_>>(),
        "fine": ok,
        "sources": {
            "devices_and_terminals": status.listen.map(|l| format!("127.0.0.1:{}", l.port())),
            "browser": "open_browser",
            "local_services_and_scripts": "run_with_proxy",
            "upstream_proxy": upstream_json(hub),
        },
    }))
}

async fn diagnose_target(
    hub: &Hub,
    target: &str,
    fix: bool,
    f: &mut Vec<Finding>,
    ok: &mut Vec<String>,
) -> Result<(), String> {
    if let Ok(l) = hub.launcher()
        && l.processes().iter().any(|p| p.name == target)
    {
        return Ok(()); // processes are covered above
    }
    let host = host_of(target)
        .unwrap_or_else(|| normalize_host(target.split('/').next().unwrap_or(target)));
    let (seen, tunnels, failed) = {
        let traffic = hub.traffic();
        let mine: Vec<&Entry> = traffic
            .entries()
            .iter()
            .filter(|e| host_matches(&host, &normalize_host(&e.request.host)))
            .collect();
        let tunnels = mine
            .iter()
            .filter(|e| e.request.method == "CONNECT")
            .count();
        let failed = mine
            .iter()
            .filter(|e| matches!(e.outcome, Outcome::Failed(_)))
            .count();
        (mine.len(), tunnels, failed)
    };
    let decrypts = hub
        .decryption
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .decrypts(&host);
    if !decrypts {
        let mut x = Finding::new(
            format!(
                "HTTPS to {host} is not decrypted (set_decryption lists other hosts), so its requests show as one encrypted connection and rules cannot change them."
            ),
            format!(
                "set_decryption with add: [\"{host}\"], then reconnect (reload the page or restart the app)"
            ),
        );
        if fix {
            let h = host.clone();
            hub.ask_ui(|tx| {
                UiCommand::EditDomains(
                    Box::new(move |_, d| {
                        d.add(&h);
                        Ok(Value::Null)
                    }),
                    tx,
                )
            })
            .await??;
            x.fixed = true;
        }
        f.push(x);
    }
    if seen == 0 {
        f.push(Finding::new(
            format!("Nothing to or from {host} has been seen."),
            "Send its traffic through the proxy: open_browser for a web page, run_with_proxy for a local service, script or curl, device_setup for a phone or simulator. A service that has the URL written in its code (not in a setting) cannot be routed.",
        ));
    } else {
        ok.push(format!(
            "{seen} request(s) to {host} seen ({tunnels} encrypted, {failed} failed)."
        ));
    }
    let rules = hub.rules.read().unwrap_or_else(|e| e.into_inner()).clone();
    let url = format!("https://{host}/");
    let matching: Vec<String> = rules
        .map_local
        .iter()
        .filter(|r| r.enabled && rule_mentions(&r.pattern, &host, &url))
        .map(|r| format!("mock {}", r.pattern))
        .chain(
            rules
                .delays
                .iter()
                .filter(|r| r.enabled && rule_mentions(&r.pattern, &host, &url))
                .map(|r| format!("delay {} ({} ms)", r.pattern, r.delay_ms)),
        )
        .chain(
            rules
                .breakpoints
                .iter()
                .filter(|r| r.enabled && rule_mentions(&r.pattern, &host, &url))
                .map(|r| format!("breakpoint {}", r.pattern)),
        )
        .collect();
    if !matching.is_empty() {
        f.push(Finding::new(
            format!("Rules that change {host}: {}.", matching.join(", ")),
            "list_rules, then set_rule_enabled or remove_rule if they are not wanted.",
        ));
    }
    Ok(())
}

fn rule_mentions(pattern: &str, host: &str, url: &str) -> bool {
    interceptly_core::url_matches(pattern, url) || pattern.to_ascii_lowercase().contains(host)
}

fn node_version() -> Option<String> {
    let out = std::process::Command::new("node")
        .arg("--version")
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout)
        .trim()
        .trim_start_matches('v')
        .to_owned();
    (!v.is_empty()).then_some(v)
}

/// NODE_USE_ENV_PROXY covers the http/https modules from Node 24.5 and 22.21.
fn node_proxies_https_module(version: &str) -> bool {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    major > 24 || (major == 24 && minor >= 5) || (major == 22 && minor >= 21)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_that_load_code_are_refused() {
        for k in [
            "LD_PRELOAD",
            "DYLD_INSERT_LIBRARIES",
            "NODE_OPTIONS",
            "bash_env",
            "PATH",
        ] {
            assert!(injects_code(k), "{k}");
        }
        for k in ["ORDERS_URL", "PORT", "LOG_LEVEL"] {
            assert!(!injects_code(k), "{k}");
        }
    }

    #[test]
    fn hosts_from_urls_and_names() {
        assert_eq!(
            host_of("https://staging.example.com:8443/a?b").as_deref(),
            Some("staging.example.com")
        );
        assert_eq!(
            host_of("http://localhost:5173/").as_deref(),
            Some("localhost")
        );
        assert_eq!(host_of("nope"), None);
    }

    #[test]
    fn node_versions_that_proxy_the_https_module() {
        assert!(!node_proxies_https_module("24.2.0"));
        assert!(node_proxies_https_module("24.5.0"));
        assert!(node_proxies_https_module("26.1.0"));
        assert!(node_proxies_https_module("22.21.1"));
        assert!(!node_proxies_https_module("22.20.0"));
        assert!(!node_proxies_https_module("20.18.0"));
    }

    #[test]
    fn delay_rules_are_checked() {
        let ok = delay_rule(DelayArgs {
            url_pattern: "*/search*".into(),
            delay_ms: 1500,
            kbps: None,
        })
        .unwrap();
        assert_eq!(ok.delay_ms, 1500);
        assert!(
            delay_rule(DelayArgs {
                url_pattern: "*".into(),
                delay_ms: 0,
                kbps: None
            })
            .is_err()
        );
        assert!(
            delay_rule(DelayArgs {
                url_pattern: "*".into(),
                delay_ms: 0,
                kbps: Some(0)
            })
            .is_err()
        );
        assert!(
            delay_rule(DelayArgs {
                url_pattern: " ".into(),
                delay_ms: 10,
                kbps: None
            })
            .is_err()
        );
    }

    #[test]
    fn saved_upstream_is_private_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let saved = SavedUpstream {
            url: "http://u:p@proxy.example:3128".into(),
            bypass: vec!["intra.example".into()],
        };
        save_upstream(dir.path(), Some(&saved)).unwrap();
        let u = load_upstream(dir.path()).unwrap();
        assert_eq!(u.address(), "proxy.example:3128");
        assert!(u.has_credentials());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(UPSTREAM_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        save_upstream(dir.path(), None).unwrap();
        assert!(load_upstream(dir.path()).is_none());
    }
}
