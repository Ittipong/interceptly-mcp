//! `.interceptly.yml`: which services a project folder has, the port each listens on,
//! how to start it, and which of its settings point at another service. Found by
//! reading the project (and what is running now), written so a person can review
//! and commit it. It holds no secrets: only names, ports, commands and local URLs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::launch::env::{local_links, local_origin, read_dotenv};
use crate::launch::ports;

pub const FILE_NAME: &str = ".interceptly.yml";

const SKIP_DIRS: [&str; 14] = [
    "node_modules",
    "vendor",
    "target",
    "dist",
    "build",
    "tmp",
    "coverage",
    "worktrees",
    "__pycache__",
    "venv",
    "Pods",
    "DerivedData",
    "testdata",
    "fixtures",
];
const MARKERS: [&str; 8] = [
    "go.mod",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "Cargo.toml",
    "Gemfile",
    "pom.xml",
    "build.gradle",
];
const SOURCE_EXTENSIONS: [&str; 9] = ["go", "js", "mjs", "cjs", "ts", "py", "rb", "rs", "java"];
const MAX_SOURCE_FILES: usize = 400;
const MAX_SOURCE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    pub services: BTreeMap<String, Service>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Service {
    /// Relative to the folder holding `.interceptly.yml`.
    pub dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Setting name → the URL it normally holds, for settings that point at
    /// another service on this computer.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub calls: BTreeMap<String, String>,
}

/// One service found, with where each fact came from.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Found {
    pub name: String,
    pub dir: String,
    pub kind: &'static str,
    pub port: Option<u16>,
    pub port_from: Option<String>,
    pub run: Option<String>,
    pub run_from: Option<String>,
    /// Setting → (URL, where it was seen).
    pub calls: BTreeMap<String, (String, String)>,
    pub running: Option<Running>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Running {
    pub pid: u32,
    pub port: u16,
    pub command: Option<String>,
}

impl ProjectFile {
    pub fn from_found(found: &[Found]) -> Self {
        Self {
            version: 1,
            services: found
                .iter()
                .map(|f| {
                    (
                        f.name.clone(),
                        Service {
                            dir: f.dir.clone(),
                            port: f.port,
                            run: f.run.clone(),
                            calls: f
                                .calls
                                .iter()
                                .map(|(k, (url, _))| (k.clone(), url.clone()))
                                .collect(),
                        },
                    )
                })
                .collect(),
        }
    }

    pub fn to_yaml(&self) -> String {
        let body = serde_yaml_ng::to_string(self).unwrap_or_default();
        format!(
            "# Services in this folder, for Interceptly (run_with_proxy, get_trace).\n\
             # Written by backend_setup; safe to edit and commit (no secrets).\n{body}"
        )
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        serde_yaml_ng::from_str(text).map_err(|e| format!("{FILE_NAME}: {e}"))
    }

    /// The service whose folder is `dir` or contains it, with its name.
    pub fn service_for(&self, root: &Path, dir: &Path) -> Option<(String, &Service)> {
        let dir = canonical(dir);
        self.services
            .iter()
            .filter(|(_, s)| dir.starts_with(canonical(&root.join(&s.dir))))
            .max_by_key(|(_, s)| s.dir.len())
            .map(|(n, s)| (n.clone(), s))
    }
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The nearest `.interceptly.yml` at or above `dir`.
pub fn find(dir: &Path) -> Option<(PathBuf, ProjectFile)> {
    let mut at = Some(dir);
    while let Some(d) = at {
        let path = d.join(FILE_NAME);
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(file) = ProjectFile::parse(&text)
        {
            return Some((d.to_path_buf(), file));
        }
        at = d.parent();
    }
    None
}

/// Reads `root` (and the folders in it) for services.
pub fn scan(root: &Path) -> Vec<Found> {
    let mut dirs = service_dirs(root, 0);
    if dirs.len() > 1 {
        // A monorepo's top-level package.json is not a service of its own.
        dirs.retain(|d| d != root);
    }
    let listening: Vec<(ports::Listening, Option<PathBuf>, Option<String>)> = ports::listening()
        .into_iter()
        .filter(|l| l.port >= 1024)
        .map(|l| {
            let (cwd, cmd) = ports::describe(l.pid);
            (l, cwd.map(|c| canonical(&c)), cmd)
        })
        .collect();
    let mut found: Vec<Found> = dirs
        .iter()
        .map(|d| {
            let mut f = read_service(root, d);
            let here = canonical(d);
            if let Some((l, _, cmd)) = listening
                .iter()
                .find(|(_, cwd, _)| cwd.as_ref().is_some_and(|c| c.starts_with(&here)))
            {
                if f.port.is_none() {
                    f.port = Some(l.port);
                    f.port_from = Some(format!("listening now (pid {})", l.pid));
                }
                f.running = Some(Running {
                    pid: l.pid,
                    port: l.port,
                    command: cmd.clone(),
                });
            }
            f
        })
        .collect();
    // A setting that names this service's own port is not a call to another one.
    for f in &mut found {
        if let Some(own) = f.port {
            f.calls
                .retain(|_, (url, _)| local_origin(url).is_none_or(|(_, _, p)| p != own));
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn service_dirs(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if MARKERS.iter().any(|m| dir.join(m).is_file()) {
        out.push(dir.to_path_buf());
    }
    if depth >= 2 {
        return out;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut children: Vec<PathBuf> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !skipped(p))
        .collect();
    children.sort();
    for child in children {
        out.extend(service_dirs(&child, depth + 1));
    }
    out
}

fn skipped(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    name.starts_with('.') || SKIP_DIRS.contains(&name)
}

fn read_service(root: &Path, dir: &Path) -> Found {
    let rel = dir
        .strip_prefix(root)
        .ok()
        .map(|p| p.display().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ".".into());
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("service")
        .to_owned();
    let kind = MARKERS
        .iter()
        .find(|m| dir.join(m).is_file())
        .map(|m| match *m {
            "go.mod" => "go",
            "package.json" => "node",
            "pyproject.toml" | "requirements.txt" => "python",
            "Cargo.toml" => "rust",
            "Gemfile" => "ruby",
            _ => "java",
        })
        .unwrap_or("unknown");
    let mut f = Found {
        name,
        dir: rel,
        kind,
        ..Found::default()
    };

    // Settings files: example files first, real ones win.
    let mut vars: Vec<(String, String, String)> = Vec::new();
    for file in [".env.example", ".env.sample", ".env.template"] {
        if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
            for (k, v) in crate::launch::env::parse_dotenv(&text) {
                vars.push((k, v, file.to_owned()));
            }
        }
    }
    for (k, v) in read_dotenv(dir) {
        vars.retain(|(old, _, _)| old != &k);
        vars.push((k, v, ".env".to_owned()));
    }
    for (k, v, file) in &vars {
        if f.port.is_none()
            && is_port_var(k)
            && let Ok(p) = v.parse::<u16>()
        {
            f.port = Some(p);
            f.port_from = Some(format!("{file}: {k}"));
        }
    }
    let pairs: Vec<(String, String)> = vars
        .iter()
        .map(|(k, v, _)| (k.clone(), v.clone()))
        .collect();
    for link in local_links(&pairs, &[]) {
        let file = vars
            .iter()
            .find(|(k, _, _)| k == &link.var)
            .map(|(_, _, f)| f.clone())
            .unwrap_or_default();
        f.calls.insert(link.var, (link.url, file));
    }

    if kind == "node"
        && let Ok(text) = std::fs::read_to_string(dir.join("package.json"))
        && let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&text)
    {
        let runner = if dir.join("pnpm-lock.yaml").is_file() {
            "pnpm"
        } else if dir.join("yarn.lock").is_file() {
            "yarn"
        } else {
            "npm run"
        };
        for script in ["dev", "start", "serve"] {
            if let Some(cmd) = pkg["scripts"][script].as_str() {
                f.run.get_or_insert_with(|| format!("{runner} {script}"));
                f.run_from
                    .get_or_insert_with(|| format!("package.json scripts.{script}"));
                if f.port.is_none()
                    && let Some(p) = port_in_command(cmd)
                {
                    f.port = Some(p);
                    f.port_from = Some(format!("package.json scripts.{script}"));
                }
            }
        }
    }
    if f.run.is_none()
        && let Ok(text) = std::fs::read_to_string(dir.join("Makefile"))
    {
        for target in ["dev", "run", "start", "serve"] {
            if text.lines().any(|l| l.starts_with(&format!("{target}:"))) {
                f.run = Some(format!("make {target}"));
                f.run_from = Some(format!("Makefile target {target}"));
                break;
            }
        }
    }
    if f.run.is_none() {
        f.run = match kind {
            "go" => Some("go run .".into()),
            "rust" => Some("cargo run".into()),
            _ => None,
        };
        f.run_from = f.run.as_ref().map(|_| format!("usual command for {kind}"));
    }

    read_sources(dir, &mut f);
    f
}

fn is_port_var(k: &str) -> bool {
    matches!(
        k,
        "PORT" | "HTTP_PORT" | "SERVER_PORT" | "APP_PORT" | "LISTEN_PORT"
    )
}

fn port_in_command(cmd: &str) -> Option<u16> {
    let re = Regex::new(r"(?:--port[ =]|-p |PORT=)(\d{2,5})").ok()?;
    re.captures(cmd)?.get(1)?.as_str().parse().ok()
}

/// Ports and service URLs written as defaults in the code, such as
/// `getenv("INVENTORY_URL", "http://localhost:8082")` or `app.listen(3000)`.
fn read_sources(dir: &Path, f: &mut Found) {
    let url_default = Regex::new(
        r#"([A-Z][A-Z0-9_]*_(?:URL|URI|BASE_URL|ENDPOINT|ADDR|HOST))\b[^\n]{0,80}?["'`](https?://(?:localhost|127\.0\.0\.1|0\.0\.0\.0)(?::\d{2,5})?[^"'`\s]*)["'`]"#,
    )
    .expect("valid pattern");
    let listen = Regex::new(
        r#"(?:ListenAndServe|\.Run|\.listen|\.Listen|Addr:|PORT\s*(?:\|\||\?\?|,|or))\s*\(?\s*["'`]?(?:[\w.]*:)?(\d{4,5})\b"#,
    )
    .expect("valid pattern");
    // `port = "8082"`, `getenv("PORT", "8081")`, `PORT: '3000'`.
    let port_literal =
        Regex::new(r#"(?i)\bport\b[^\n]{0,40}?["'](\d{4,5})["']"#).expect("valid pattern");
    let mut files = Vec::new();
    collect_sources(dir, 0, &mut files);
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let shown = path
            .strip_prefix(dir)
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        for c in url_default.captures_iter(&text) {
            let var = c[1].to_owned();
            let url = c[2].to_owned();
            f.calls.entry(var).or_insert_with(|| (url, shown.clone()));
        }
        if f.port.is_none()
            && let Some(c) = listen
                .captures(&text)
                .or_else(|| port_literal.captures(&text))
            && let Ok(p) = c[1].parse::<u16>()
        {
            f.port = Some(p);
            f.port_from = Some(shown.clone());
        }
    }
}

fn collect_sources(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || out.len() >= MAX_SOURCE_FILES {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if !skipped(&p) {
                collect_sources(&p, depth + 1, out);
            }
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SOURCE_EXTENSIONS.contains(&e))
            && !p.to_string_lossy().contains("_test.")
            && p.metadata().is_ok_and(|m| m.len() <= MAX_SOURCE_BYTES)
        {
            out.push(p);
            if out.len() >= MAX_SOURCE_FILES {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn shop(root: &Path) {
        write(
            root,
            "api-gateway/package.json",
            r#"{"name":"api-gateway","scripts":{"dev":"node server.js"}}"#,
        );
        write(
            root,
            "api-gateway/server.js",
            "const ORDERS = process.env.ORDERS_URL || 'http://localhost:8081';\nconst port = process.env.PORT || 3000;\napp.listen(port);\n",
        );
        write(
            root,
            "api-gateway/.env.example",
            "PORT=3000\nORDERS_URL=http://localhost:8081\nSESSION_SECRET=change-me\n",
        );
        write(root, "orders/go.mod", "module example.com/orders\n");
        write(
            root,
            "orders/main.go",
            "func main() {\n\tinv := getenv(\"INVENTORY_URL\", \"http://localhost:8082\")\n\thttp.ListenAndServe(\":8081\", nil)\n}\n",
        );
        write(
            root,
            "orders/Makefile",
            "-include .env\nexport\nrun:\n\tgo run .\n",
        );
        write(root, "inventory/go.mod", "module example.com/inventory\n");
        write(
            root,
            "inventory/main.go",
            "func main() { http.ListenAndServe(\":8082\", nil) }\n",
        );
        write(root, "node_modules/ignored/package.json", "{}");
    }

    #[test]
    fn finds_services_ports_commands_and_calls() {
        let dir = tempfile::tempdir().unwrap();
        shop(dir.path());
        let found = scan(dir.path());
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["api-gateway", "inventory", "orders"]);
        let gw = &found[0];
        assert_eq!(gw.port, Some(3000));
        assert_eq!(gw.run.as_deref(), Some("npm run dev"));
        assert_eq!(gw.calls["ORDERS_URL"].0, "http://localhost:8081");
        assert!(!gw.calls.contains_key("SESSION_SECRET"));
        let orders = &found[2];
        assert_eq!(orders.port, Some(8081));
        assert_eq!(orders.run.as_deref(), Some("make run"));
        assert_eq!(
            orders.calls["INVENTORY_URL"],
            ("http://localhost:8082".into(), "main.go".into())
        );
        assert_eq!(found[1].port, Some(8082));
        assert!(found[1].calls.is_empty());
    }

    #[test]
    fn the_file_round_trips_and_finds_a_service_by_folder() {
        let dir = tempfile::tempdir().unwrap();
        shop(dir.path());
        let file = ProjectFile::from_found(&scan(dir.path()));
        let text = file.to_yaml();
        assert!(
            text.contains("INVENTORY_URL: http://localhost:8082"),
            "{text}"
        );
        let back = ProjectFile::parse(&text).unwrap();
        assert_eq!(back, file);
        std::fs::write(dir.path().join(FILE_NAME), &text).unwrap();
        let (root, found) = find(&dir.path().join("orders")).unwrap();
        let (name, service) = found
            .service_for(&root, &dir.path().join("orders"))
            .unwrap();
        assert_eq!(name, "orders");
        assert_eq!(service.port, Some(8081));
    }
}
