//! A Model Context Protocol server, so AI assistants (Claude Code, Cursor, VS Code…)
//! can read captured traffic, add mocks and handle breakpoints.
//!
//! Streamable HTTP transport, answered with plain JSON (no server-initiated
//! messages): `POST /mcp` carries JSON-RPC. It listens on 127.0.0.1 only, and
//! Host and Origin are checked so web pages cannot reach it, even through DNS
//! rebinding. An access key can be required too, for computers shared with
//! other people.

pub mod sources;
pub mod tools;

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, RwLock};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{ALLOW, AUTHORIZATION, CONTENT_TYPE, HOST, ORIGIN};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::hub::Hub;

pub const DEFAULT_PORT: u16 = 8900;
const PATH: &str = "/mcp";
const SERVER_NAME: &str = "mobile-debug-proxy";
const MAX_REQUEST: usize = 4 * 1024 * 1024;
const SETTINGS_FILE: &str = "mcp.json";
const TOKEN_FILE: &str = "mcp-token";
/// Newest first; the first is offered when the client asks for one we don't know.
const PROTOCOL_VERSIONS: [&str; 4] = ["2025-06-18", "2025-11-25", "2025-03-26", "2024-11-05"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub autostart: bool,
    pub port: u16,
    /// Ask for `Authorization: Bearer <key>` as well. Off by default: the server is
    /// only reachable from this computer and web pages are already turned away.
    pub require_key: bool,
    /// Give assistants secrets and personal data as they are. Off by default:
    /// they are replaced with placeholders (see `redact`).
    pub show_secrets: bool,
    /// Let assistants run commands with `run_with_proxy`. On by default, since
    /// that is how local services and scripts are captured; the MCP client still
    /// asks the user before each run unless they allowed the tool.
    pub allow_commands: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autostart: false,
            port: DEFAULT_PORT,
            require_key: false,
            show_secrets: false,
            allow_commands: true,
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(dir.join(SETTINGS_FILE), text)
    }
}

/// The access key assistants send as `Authorization: Bearer <key>`, or `None`
/// when no key is asked for. Shared with running servers, so changes take effect at once.
pub type Token = Arc<RwLock<Option<String>>>;

/// Reads the saved key, or makes and saves a new one.
pub fn load_or_create_token(dir: &Path) -> std::io::Result<String> {
    if let Ok(t) = std::fs::read_to_string(dir.join(TOKEN_FILE)) {
        let t = t.trim();
        if t.len() >= 32 {
            return Ok(t.to_owned());
        }
    }
    new_token(dir)
}

/// Makes a new random key and saves it readable by this user only.
pub fn new_token(dir: &Path) -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(dir)?;
    let path = dir.join(TOKEN_FILE);
    let tmp = dir.join("mcp-token.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&tmp)?, token.as_bytes())?;
    std::fs::rename(tmp, path)?;
    Ok(token)
}

/// A running server; dropping it leaves the server running, call `stop`.
pub struct Running {
    pub addr: SocketAddr,
    shutdown: oneshot::Sender<()>,
}

impl Running {
    pub fn stop(self) {
        let _ = self.shutdown.send(());
    }

    pub fn url(&self) -> String {
        url_for(self.addr)
    }
}

pub fn url_for(addr: SocketAddr) -> String {
    format!("http://{addr}{PATH}")
}

/// Binds 127.0.0.1 on `port`, or the next free one of the nine after it.
pub async fn start(port: u16, hub: Arc<Hub>, token: Token) -> std::io::Result<Running> {
    let mut last = None;
    let mut listener = None;
    for p in port..port.saturating_add(10) {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, p)).await {
            Ok(l) => {
                listener = Some(l);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let listener = match listener {
        Some(l) => l,
        None => return Err(last.unwrap_or_else(|| std::io::Error::other("no port to try"))),
    };
    let addr = listener.local_addr()?;
    let (tx, mut rx) = oneshot::channel();
    tokio::spawn(async move {
        loop {
            let stream = tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => match accepted {
                    Ok((s, _)) => s,
                    Err(_) => continue,
                },
            };
            let hub = hub.clone();
            let token = token.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req| {
                    let (hub, token) = (hub.clone(), token.clone());
                    async move { Ok::<_, Infallible>(handle(req, addr, &hub, &token).await) }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    tracing::info!(%addr, "MCP server listening");
    Ok(Running { addr, shutdown: tx })
}

type Reply = Response<Full<Bytes>>;

fn reply(status: StatusCode, body: Value) -> Reply {
    let mut r = Response::new(Full::new(Bytes::from(body.to_string())));
    *r.status_mut() = status;
    r.headers_mut().insert(
        CONTENT_TYPE,
        "application/json".parse().expect("valid header"),
    );
    r
}

fn text(status: StatusCode, msg: &str) -> Reply {
    let mut r = Response::new(Full::new(Bytes::from(msg.to_owned())));
    *r.status_mut() = status;
    r
}

/// Host must name this server on loopback, so a DNS-rebound name is refused.
fn host_ok(host: Option<&str>, addr: SocketAddr) -> bool {
    let port = addr.port();
    host.is_some_and(|h| {
        [
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
        ]
        .iter()
        .any(|ok| h.eq_ignore_ascii_case(ok))
    })
}

/// Browsers send Origin; only pages served from this computer are let through.
fn origin_ok(origin: Option<&str>) -> bool {
    origin.is_none_or(|o| {
        let o = o.to_ascii_lowercase();
        ["http://127.0.0.1", "http://localhost", "http://[::1]"]
            .iter()
            .any(|prefix| o == *prefix || o.starts_with(&format!("{prefix}:")))
    })
}

/// Compares without stopping at the first difference.
fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn handle(req: Request<Incoming>, addr: SocketAddr, hub: &Arc<Hub>, token: &Token) -> Reply {
    let header = |name| req.headers().get(name).and_then(|v| v.to_str().ok());
    if !host_ok(header(HOST), addr) {
        return text(StatusCode::MISDIRECTED_REQUEST, "Unknown host");
    }
    if !origin_ok(header(ORIGIN)) {
        return text(StatusCode::FORBIDDEN, "Origin not allowed");
    }
    if req.uri().path() != PATH {
        return text(StatusCode::NOT_FOUND, "The MCP endpoint is /mcp");
    }
    let expected = token
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|t| format!("Bearer {t}"));
    if let Some(expected) = expected
        && !header(AUTHORIZATION)
            .is_some_and(|got| same_secret(got.as_bytes(), expected.as_bytes()))
    {
        return text(
            StatusCode::UNAUTHORIZED,
            "Missing or wrong access key. Copy the configuration again from Mobile Debug Proxy › MCP.",
        );
    }
    if req.method() != Method::POST {
        // No server-to-client stream and no sessions: every answer comes with its POST.
        let mut r = text(StatusCode::METHOD_NOT_ALLOWED, "Use POST");
        r.headers_mut()
            .insert(ALLOW, "POST".parse().expect("valid header"));
        return r;
    }
    let body = match Limited::new(req.into_body(), MAX_REQUEST).collect().await {
        Ok(b) => b.to_bytes(),
        Err(_) => return text(StatusCode::PAYLOAD_TOO_LARGE, "Request too large"),
    };
    let message: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return reply(
                StatusCode::BAD_REQUEST,
                error(Value::Null, -32700, &format!("Parse error: {e}")),
            );
        }
    };
    let answers: Vec<Value> = match message {
        Value::Array(batch) => {
            let mut out = Vec::new();
            for m in batch {
                out.extend(rpc(m, hub).await);
            }
            out
        }
        m => rpc(m, hub).await.into_iter().collect(),
    };
    match answers.len() {
        0 => text(StatusCode::ACCEPTED, ""),
        1 => reply(
            StatusCode::OK,
            answers.into_iter().next().unwrap_or_default(),
        ),
        _ => reply(StatusCode::OK, Value::Array(answers)),
    }
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Answers one JSON-RPC message. Notifications get no answer.
async fn rpc(m: Value, hub: &Arc<Hub>) -> Option<Value> {
    let id = m.get("id").cloned()?;
    let method = m.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": SERVER_NAME, "title": "Mobile Debug Proxy", "version": env!("CARGO_PKG_VERSION") },
                "instructions": tools::INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => tools::list(),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            match tools::call(hub, name, args).await {
                Ok(v) => json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
                    "isError": false,
                }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            }
        }
        "resources/list" => json!({ "resources": [] }),
        "prompts/list" => json!({ "prompts": [] }),
        _ => return Some(error(id, -32601, &format!("Method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Ready-to-paste setup for each assistant: (where it goes, text).
/// The key is left out when none is required.
pub fn client_config(client: i32, url: &str, token: Option<&str>) -> (String, String) {
    let pretty = |v: Value| serde_json::to_string_pretty(&v).unwrap_or_default();
    let bearer = token.map(|t| format!("Bearer {t}"));
    let entry = |extra: Value| {
        let mut e = extra;
        if let Some(b) = &bearer {
            e["headers"] = json!({ "Authorization": b });
        }
        e
    };
    match client {
        1 => (
            "Cursor: add this to ~/.cursor/mcp.json (all projects) or .cursor/mcp.json in a project. If the file already has \"mcpServers\", add just the \"mobile-debug-proxy\" entry.".into(),
            pretty(json!({ "mcpServers": { SERVER_NAME: entry(json!({ "url": url })) } })),
        ),
        2 => (
            "VS Code: add this to .vscode/mcp.json in a project, or run \"MCP: Open User Configuration\" from the Command Palette for all projects.".into(),
            pretty(json!({ "servers": { SERVER_NAME: entry(json!({ "type": "http", "url": url })) } })),
        ),
        3 => {
            let server = match &bearer {
                Some(b) => json!({
                    "command": "npx",
                    "args": ["-y", "mcp-remote", url, "--header", "Authorization:${AUTH_HEADER}"],
                    "env": { "AUTH_HEADER": b },
                }),
                None => json!({ "command": "npx", "args": ["-y", "mcp-remote", url] }),
            };
            (
                "Claude Desktop: Settings › Developer › Edit Config, add this to claude_desktop_config.json, then quit and reopen Claude. Needs Node.js (it runs mcp-remote).".into(),
                pretty(json!({ "mcpServers": { SERVER_NAME: server } })),
            )
        }
        _ => (
            "Claude Code: run this once in a terminal. It is then available in every project; check with /mcp.".into(),
            match &bearer {
                Some(b) => format!("claude mcp add --scope user --transport http {SERVER_NAME} {url} --header \"Authorization: {b}\""),
                None => format!("claude mcp add --scope user --transport http {SERVER_NAME} {url}"),
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_hosts_and_origins_are_accepted() {
        let addr: SocketAddr = "127.0.0.1:8900".parse().unwrap();
        assert!(host_ok(Some("127.0.0.1:8900"), addr));
        assert!(host_ok(Some("LOCALHOST:8900"), addr));
        assert!(!host_ok(Some("evil.example:8900"), addr));
        assert!(!host_ok(Some("127.0.0.1:9000"), addr));
        assert!(!host_ok(None, addr));
        assert!(origin_ok(None));
        assert!(origin_ok(Some("http://localhost:3000")));
        assert!(!origin_ok(Some("http://localhost.evil.com")));
        assert!(!origin_ok(Some("https://example.com")));
    }

    #[test]
    fn keys_are_long_private_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let a = load_or_create_token(dir.path()).unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(load_or_create_token(dir.path()).unwrap(), a);
        assert_ne!(new_token(dir.path()).unwrap(), a);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(TOKEN_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        assert!(same_secret(b"abc", b"abc"));
        assert!(!same_secret(b"abc", b"abd"));
        assert!(!same_secret(b"abc", b"abcd"));
    }

    #[test]
    fn config_snippets_are_valid_json() {
        for client in 1..=3 {
            let (_, text) = client_config(client, "http://127.0.0.1:8900/mcp", Some("k"));
            let v: Value = serde_json::from_str(&text).unwrap();
            assert!(text.contains("Bearer k"), "{v}");
            let (_, text) = client_config(client, "http://127.0.0.1:8900/mcp", None);
            let v: Value = serde_json::from_str(&text).unwrap();
            assert!(!text.contains("Authorization"), "{v}");
        }
        assert!(client_config(0, "u", Some("k")).1.contains("Bearer k"));
        assert_eq!(
            client_config(0, "u", None).1,
            "claude mcp add --scope user --transport http mobile-debug-proxy u"
        );
    }

    async fn post(addr: SocketAddr, extra: &str, body: &str) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\n{extra}Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        c.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).await.unwrap();
        let status = out[9..12].parse().unwrap();
        let body = out
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_owned())
            .unwrap_or_default();
        (status, body)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_assistant_can_connect_and_mock_a_response() {
        use crate::hub::UiCommand;
        use proxy_core::{ProxyOptions, RootCa};

        let dir = tempfile::tempdir().unwrap();
        let options = ProxyOptions::default();
        let (hub, commands) = Hub::new(
            options.rules.clone(),
            options.breakpoints.clone(),
            Default::default(),
            options.decryption.clone(),
            options.upstream.clone(),
            dir.path().to_owned(),
        );
        // Stands in for the window: applies rule edits as the UI thread would.
        let rules = options.rules.clone();
        let data_dir = dir.path().to_owned();
        std::thread::spawn(move || {
            while let Ok(cmd) = commands.recv() {
                if let UiCommand::EditRules(edit, done) = cmd {
                    let mut result = None;
                    let _ = crate::rules_file::change_and_save(&rules, &data_dir, |r| {
                        result = Some(edit(r));
                    });
                    let _ = done.send(result.unwrap());
                }
            }
        });
        let token: Token = Arc::new(RwLock::new(Some("k".repeat(64))));
        let server = start(0, hub.clone(), token.clone()).await.unwrap();
        let auth = format!("Authorization: Bearer {}\r\n", "k".repeat(64));

        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
        assert_eq!(post(server.addr, "", init).await.0, 401);
        assert_eq!(
            post(server.addr, "Authorization: Bearer wrong\r\n", init)
                .await
                .0,
            401
        );
        let evil = format!("{auth}Origin: https://evil.example\r\n");
        assert_eq!(post(server.addr, &evil, init).await.0, 403);
        // With no key required, Host and Origin are still checked.
        *token.write().unwrap() = None;
        assert_eq!(post(server.addr, "", init).await.0, 200);
        assert_eq!(
            post(server.addr, "Origin: https://evil.example\r\n", init)
                .await
                .0,
            403
        );
        *token.write().unwrap() = Some("k".repeat(64));

        let (status, body) = post(server.addr, &auth, init).await;
        assert_eq!(status, 200, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            post(
                server.addr,
                &auth,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            )
            .await
            .0,
            202
        );
        let (_, body) = post(
            server.addr,
            &auth,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        )
        .await;
        assert!(body.contains("\"add_mock\""));

        let call = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_mock","arguments":{
            "url_pattern": "*/v1/profile", "status": 503, "body": "{\"down\":true}"}}});
        let (_, body) = post(server.addr, &auth, &call.to_string()).await;
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["result"]["isError"], false, "{body}");
        let added: Value =
            serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let mock_file = std::path::PathBuf::from(added["file"].as_str().unwrap());
        assert!(mock_file.starts_with(dir.path().join("maps")), "{added}");
        assert!(mock_file.exists());

        // A request through the proxy now gets the mock.
        let ca = RootCa::load_or_create(dir.path()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let proxy = proxy_core::start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
            .await
            .unwrap();
        let mut c = tokio::net::TcpStream::connect(proxy.addr()).await.unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        c.write_all(b"GET http://api.invalid/v1/profile HTTP/1.1\r\nHost: api.invalid\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 503"), "{out}");
        assert!(out.ends_with("{\"down\":true}"), "{out}");

        // Removing the mock deletes the file add_mock saved for it.
        let remove = json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"remove_rule","arguments":{
            "kind": "mock", "index": 0, "pattern": "*/v1/profile"}}});
        let (_, body) = post(server.addr, &auth, &remove.to_string()).await;
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["result"]["isError"], false, "{body}");
        assert!(
            !mock_file.exists(),
            "{} was left behind",
            mock_file.display()
        );
        assert!(crate::rules_file::load(dir.path()).map_local.is_empty());

        // Tool errors come back as results the assistant can read.
        let bad = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_request","arguments":{"id": 999}}});
        let (_, body) = post(server.addr, &auth, &bad.to_string()).await;
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["result"]["isError"], true);
        proxy.shutdown().await;
        server.stop();
    }
}
