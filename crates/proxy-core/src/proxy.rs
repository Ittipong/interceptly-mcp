//! The MITM proxy: forwards traffic, applies Map Local, Breakpoint and Delay
//! rules, and reports each exchange as events.
//!
//! The same handler also serves "routes": listeners that take plain requests
//! (`GET /orders`) and send them to one fixed server, so a service whose URL for
//! another service is pointed at a route is captured without any proxy setting.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime};

use bytes::Bytes;
use http_body_util::BodyExt;
use hudsucker::hyper::header::{
    CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue,
    PROXY_AUTHORIZATION, TRANSFER_ENCODING,
};
use hudsucker::hyper::http::request::Parts;
use hudsucker::hyper::http::uri::Authority;
use hudsucker::hyper::{Method, Request, Response, StatusCode, Uri};
use hudsucker::tokio_tungstenite::Connector;
use hudsucker::{Body, HttpContext, HttpHandler, Proxy, RequestOrResponse};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::body::{capture, throttle};
use crate::breakpoint::{Breakpoints, Decision, EditableMessage, Paused, Stage};
use crate::ca::{CaError, RootCa};
use crate::decrypt::{SharedDecryption, normalize_host};
use crate::event::{CapturedRequest, CapturedResponse, Direction, Header, ProxyEvent};
use crate::guard::{self, LanHosts, pin_to_checked_address, targets_this_computer};
use crate::local::{CERT_HOST, LocalSite};
use crate::rules::{MapLocalRule, SharedRules};
use crate::upstream::{SharedUpstream, base64_decode};

#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error("could not listen on {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Ca(#[from] CaError),
    #[error("could not set up TLS for upstream servers: {0}")]
    Tls(#[from] hudsucker::rustls::Error),
    #[error("could not build the proxy: {0}")]
    Build(#[from] hudsucker::Error),
    #[error("{0} is not a server address like http://127.0.0.1:8080")]
    Target(String),
}

/// Starts the note on connections passed through without decryption.
pub const TUNNEL_NOTE: &str = "Not decrypted";

/// How long [`ProxyHandle::shutdown`] waits for open connections.
pub const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// A running proxy. Dropping it leaves the proxy running; call [`ProxyHandle::shutdown`].
pub struct ProxyHandle {
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl ProxyHandle {
    /// The address actually bound (useful when port 0 was requested).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops accepting connections and releases the port. Open connections get
    /// [`SHUTDOWN_GRACE`] to finish; after that the proxy task is aborted, so the
    /// port is always free for a new `start` once this returns.
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if tokio::time::timeout(SHUTDOWN_GRACE, &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            let _ = (&mut self.task).await;
        }
    }
}

/// Numbers requests 1, 2, 3, ... Share one between proxies started one after the
/// other (for example when switching the listen address) so ids never repeat.
#[derive(Debug, Clone)]
pub struct RequestIds(Arc<AtomicU64>);

impl RequestIds {
    pub fn new() -> Self {
        Self(Arc::new(AtomicU64::new(1)))
    }

    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }
}

impl Default for RequestIds {
    fn default() -> Self {
        Self::new()
    }
}

/// State that outlives one proxy instance; clone it into each `start_with`.
#[derive(Debug, Clone, Default)]
pub struct ProxyOptions {
    pub ids: RequestIds,
    pub rules: SharedRules,
    pub breakpoints: Breakpoints,
    /// Which HTTPS hosts are decrypted; everything by default.
    pub decryption: SharedDecryption,
    /// Another proxy to send traffic through, such as a company proxy.
    pub upstream: SharedUpstream,
}

/// What one listener adds to the shared [`ProxyOptions`].
#[derive(Debug, Clone, Default)]
pub struct Listener {
    /// Reported as the sender of every request through this listener, unless the
    /// client names itself in its proxy address.
    pub source: Option<String>,
    /// Makes the listener a route: every request goes to this server
    /// (`http://127.0.0.1:8080` or `https://api.example.com`), whatever host the
    /// client named. Clients use the listener as the server, not as a proxy.
    pub target: Option<String>,
}

/// A route's target, checked once at start.
#[derive(Debug)]
struct Target {
    scheme: hudsucker::hyper::http::uri::Scheme,
    authority: Authority,
}

impl Target {
    fn parse(text: &str) -> Result<Self, ProxyError> {
        let bad = || ProxyError::Target(text.to_owned());
        let uri: Uri = text.trim().parse().map_err(|_| bad())?;
        let parts = uri.into_parts();
        match (parts.scheme, parts.authority) {
            (Some(scheme), Some(authority)) if matches!(scheme.as_str(), "http" | "https") => {
                Ok(Self { scheme, authority })
            }
            _ => Err(bad()),
        }
    }

    /// Points an origin-form request (`GET /path`) at the target.
    fn apply(&self, req: &mut Request<Body>) {
        let mut parts = req.uri().clone().into_parts();
        parts.scheme = Some(self.scheme.clone());
        parts.authority = Some(self.authority.clone());
        if parts.path_and_query.is_none() {
            parts.path_and_query = Some("/".parse().expect("valid path"));
        }
        if let Ok(uri) = Uri::from_parts(parts) {
            *req.uri_mut() = uri;
        }
        if let Ok(host) = HeaderValue::from_str(self.authority.as_str()) {
            req.headers_mut().insert(HOST, host);
        }
    }
}

/// Binds `addr` and starts the proxy on the current Tokio runtime with no rules,
/// numbering requests from 1. Binding happens before this returns, so
/// "port already in use" is reported here.
pub async fn start(
    addr: SocketAddr,
    ca: &RootCa,
    events: mpsc::UnboundedSender<ProxyEvent>,
) -> Result<ProxyHandle, ProxyError> {
    start_with(addr, ca, events, ProxyOptions::default()).await
}

/// Like [`start`], with shared ids, rules and breakpoints.
pub async fn start_with(
    addr: SocketAddr,
    ca: &RootCa,
    events: mpsc::UnboundedSender<ProxyEvent>,
    options: ProxyOptions,
) -> Result<ProxyHandle, ProxyError> {
    start_listener(addr, ca, events, options, Listener::default()).await
}

/// Like [`start_with`], for a labelled listener or a route (see [`Listener`]).
pub async fn start_listener(
    addr: SocketAddr,
    ca: &RootCa,
    events: mpsc::UnboundedSender<ProxyEvent>,
    options: ProxyOptions,
    config: Listener,
) -> Result<ProxyHandle, ProxyError> {
    let target = config.target.as_deref().map(Target::parse).transpose()?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|source| ProxyError::Bind { addr, source })?;
    let addr = listener
        .local_addr()
        .map_err(|source| ProxyError::Bind { addr, source })?;

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let tls = guard::client_tls()?;
    let lan_hosts = LanHosts::default();
    let proxy = Proxy::builder()
        .with_listener(listener)
        .with_ca(ca.authority()?)
        .with_http_connector(guard::https_connector(
            tls.clone(),
            lan_hosts.clone(),
            options.upstream.clone(),
        ))
        .with_http_handler(CaptureHandler {
            events,
            options,
            lan_hosts,
            tunnel_pin: None,
            connect_host: None,
            local: Arc::new(LocalSite::new(ca.cert_pem().to_owned(), addr.port())),
            in_flight: None,
            listener: Arc::new((config.source, target)),
            client_name: None,
        })
        .with_websocket_connector(Connector::Rustls(Arc::new(tls)))
        .with_graceful_shutdown(async {
            let _ = shutdown_rx.await;
        })
        .build()?;

    let task = tokio::spawn(async move {
        if let Err(error) = proxy.start().await {
            tracing::error!(%error, "proxy stopped with an error");
        }
    });
    tracing::info!(%addr, "proxy listening");

    Ok(ProxyHandle {
        addr,
        shutdown: Some(shutdown_tx),
        task,
    })
}

/// One request on its way: what `handle_response` needs to report and pause it.
#[derive(Clone)]
struct InFlight {
    id: u64,
    started: Instant,
    method: String,
    url: String,
    pause_response: bool,
    /// Set by a delay rule: what to add to the note, and the bandwidth limit.
    slowed: Option<(String, Option<u32>)>,
}

/// hudsucker clones the handler per connection and passes each request/response
/// pair to the same instance, so `in_flight` belongs to exactly one exchange.
#[derive(Clone)]
struct CaptureHandler {
    events: mpsc::UnboundedSender<ProxyEvent>,
    options: ProxyOptions,
    /// Names other devices asked for; see [`crate::guard`].
    lan_hosts: LanHosts,
    /// Set on a tunnel opened by another device: the checked address the tunnel
    /// was pointed at, and the name the device asked for. Requests inside the
    /// tunnel get the name back (see `handle_request`).
    tunnel_pin: Option<(Authority, Authority)>,
    /// The host and port a CONNECT asked for, as the client named them, for
    /// deciding whether to decrypt when the TLS hello carries no name.
    connect_host: Option<(String, u16)>,
    local: Arc<LocalSite>,
    in_flight: Option<InFlight>,
    /// This listener's source label and route target.
    listener: Arc<(Option<String>, Option<Target>)>,
    /// The name the client gave in its proxy address, kept for the connection
    /// (a tunnel's requests don't repeat it).
    client_name: Option<String>,
}

impl CaptureHandler {
    fn source(&self) -> Option<String> {
        self.client_name.clone().or_else(|| self.listener.0.clone())
    }

    fn emit(&self, event: ProxyEvent) {
        // The receiver is gone only while the app shuts down; nothing to report to.
        let _ = self.events.send(event);
    }

    /// Shows a connection that passes through encrypted, so the host can be found
    /// in the list and chosen for decryption.
    fn report_tunnel(&self, client: SocketAddr, host: &str, port: u16) {
        let id = self.options.ids.next();
        let authority = if port == 443 {
            host.to_owned()
        } else {
            format!("{host}:{port}")
        };
        self.emit(ProxyEvent::Request(CapturedRequest {
            id,
            started_at: SystemTime::now(),
            client,
            method: "CONNECT".into(),
            url: format!("https://{authority}"),
            host: host.to_owned(),
            path: String::new(),
            http_version: "TLS".into(),
            headers: Vec::new(),
            source: self.source(),
        }));
        self.emit(ProxyEvent::Response(CapturedResponse {
            id,
            status: 200,
            duration: std::time::Duration::ZERO,
            headers: Vec::new(),
            content_type: None,
            body_size: None,
            note: Some(format!("{TUNNEL_NOTE}: HTTPS decryption is off for {host}")),
        }));
    }

    /// The body could not be held for editing: report it and answer with a 502.
    fn breakpoint_failed(&self, id: u64, why: &str) -> Response<Body> {
        self.emit(ProxyEvent::Failed {
            id,
            error: format!("Breakpoint: {why}"),
        });
        text_response(
            StatusCode::BAD_GATEWAY,
            &format!("Mobile Debug Proxy breakpoint: {why}."),
        )
    }

    /// Reports the message, waits for the user, and reports that it resumed.
    async fn pause(&self, id: u64, stage: Stage, message: EditableMessage) -> Decision {
        let (pause_id, rx) = self.options.breakpoints.register();
        self.emit(ProxyEvent::Paused(Paused {
            pause_id,
            id,
            stage,
            message,
        }));
        // The sender is dropped only if the registry is gone; let traffic through then.
        let decision = rx.await.unwrap_or(Decision::ContinueUnchanged);
        self.emit(ProxyEvent::Resumed { id, pause_id });
        decision
    }

    /// Request-stage breakpoint. `Err` is the response to send instead (aborted).
    // Called once per paused message; the size of the error variant doesn't matter.
    #[allow(clippy::result_large_err)]
    async fn pause_request(
        &self,
        id: u64,
        client: SocketAddr,
        req: Request<Body>,
    ) -> Result<Request<Body>, Response<Body>> {
        let (mut parts, body) = req.into_parts();
        let data = match collect(body).await {
            Ok(d) => d,
            Err(e) => return Err(self.breakpoint_failed(id, &e)),
        };
        let original = EditableMessage {
            method: parts.method.to_string(),
            url: display_url(&parts.uri),
            status: 0,
            headers: headers(&parts.headers),
            body: data.clone(),
        };
        match self.pause(id, Stage::Request, original.clone()).await {
            Decision::ContinueUnchanged => Ok(Request::from_parts(parts, Body::from(data))),
            Decision::Continue(edited) if edited == original => {
                Ok(Request::from_parts(parts, Body::from(data)))
            }
            Decision::Continue(edited) => {
                if let Ok(method) = Method::from_bytes(edited.method.trim().as_bytes()) {
                    parts.method = method;
                }
                if let Ok(uri) = edited.url.trim().parse::<Uri>()
                    && uri.host().is_some()
                {
                    parts.uri = uri;
                }
                parts.headers = header_map(&edited.headers);
                set_length(&mut parts.headers, edited.body.len(), &parts.method);
                self.emit(ProxyEvent::RequestUpdated(captured_request(
                    id,
                    client,
                    &parts,
                    self.source(),
                )));
                Ok(Request::from_parts(parts, Body::from(edited.body)))
            }
            Decision::Abort => {
                self.emit(ProxyEvent::Failed {
                    id,
                    error: "Aborted at the request breakpoint".into(),
                });
                Err(text_response(
                    StatusCode::BAD_GATEWAY,
                    "Aborted at a breakpoint in Mobile Debug Proxy.",
                ))
            }
        }
    }

    /// Response-stage breakpoint. `Ok((response, edited))`, or `Err` with the
    /// response to send instead when the user aborted.
    // Called once per paused message; the size of the error variant doesn't matter.
    #[allow(clippy::result_large_err)]
    async fn pause_response(
        &self,
        f: &InFlight,
        res: Response<Body>,
    ) -> Result<(Response<Body>, bool), Response<Body>> {
        // Decode so the user edits readable text; the result is sent uncompressed.
        let res = if decodable(res.headers()) {
            match hudsucker::decode_response(res) {
                Ok(r) => r,
                Err(e) => {
                    return Err(text_response(
                        StatusCode::BAD_GATEWAY,
                        &format!("Mobile Debug Proxy could not decode the response: {e}"),
                    ));
                }
            }
        } else {
            res
        };
        let (mut parts, body) = res.into_parts();
        let data = match collect(body).await {
            Ok(d) => d,
            Err(e) => return Err(self.breakpoint_failed(f.id, &e)),
        };
        let original = EditableMessage {
            method: f.method.clone(),
            url: f.url.clone(),
            status: parts.status.as_u16(),
            headers: headers(&parts.headers),
            body: data.clone(),
        };
        let decision = self.pause(f.id, Stage::Response, original.clone()).await;
        let (edited, body) = match decision {
            Decision::ContinueUnchanged => (false, data),
            Decision::Continue(m) if m == original => (false, data),
            Decision::Continue(m) => {
                if let Ok(status) = StatusCode::from_u16(m.status) {
                    parts.status = status;
                }
                parts.headers = header_map(&m.headers);
                (true, m.body)
            }
            Decision::Abort => {
                self.emit(ProxyEvent::Failed {
                    id: f.id,
                    error: "Response dropped at the response breakpoint".into(),
                });
                return Err(text_response(
                    StatusCode::BAD_GATEWAY,
                    "Response dropped at a breakpoint in Mobile Debug Proxy.",
                ));
            }
        };
        parts.headers.remove(TRANSFER_ENCODING);
        parts
            .headers
            .insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
        Ok((Response::from_parts(parts, Body::from(body)), edited))
    }

    /// Applies the response breakpoint if any, reports the response, and wraps the
    /// body so it is captured as it streams to the client.
    async fn finish_response(
        &self,
        f: InFlight,
        res: Response<Body>,
        note: Option<String>,
    ) -> Response<Body> {
        let duration = f.started.elapsed();
        let mut note = match (note, f.slowed.as_ref().map(|(n, _)| n.clone())) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (a, b) => a.or(b),
        };
        let res = if f.pause_response {
            match self.pause_response(&f, res).await {
                Ok((res, edited)) => {
                    if edited {
                        note = Some(match note {
                            Some(n) => format!("{n}; edited at breakpoint"),
                            None => "Edited at breakpoint".into(),
                        });
                    }
                    res
                }
                Err(aborted) => return aborted,
            }
        } else {
            res
        };
        let h = res.headers();
        self.emit(ProxyEvent::Response(CapturedResponse {
            id: f.id,
            status: res.status().as_u16(),
            duration,
            content_type: header_value(h, CONTENT_TYPE.as_str()),
            body_size: header_value(h, CONTENT_LENGTH.as_str()).and_then(|v| v.parse().ok()),
            headers: headers(h),
            note,
        }));
        let (parts, body) = res.into_parts();
        let body = capture(body, f.id, Direction::Response, self.events.clone());
        let body = match f.slowed.and_then(|(_, kbps)| kbps) {
            Some(kbps) => throttle(body, kbps),
            None => body,
        };
        Response::from_parts(parts, body)
    }
}

impl HttpHandler for CaptureHandler {
    async fn handle_request(
        &mut self,
        ctx: &HttpContext,
        mut req: Request<Body>,
    ) -> RequestOrResponse {
        if let Some(name) = proxy_user(req.headers()) {
            self.client_name = Some(name);
        }
        req.headers_mut().remove(PROXY_AUTHORIZATION);
        if let Some(target) = &self.listener.1
            && req.method() != Method::CONNECT
        {
            target.apply(&mut req);
        }
        // Inside a pinned tunnel hudsucker addresses requests to the checked IP;
        // put the name back so TLS to the server is verified against it.
        if let Some((pinned, name)) = &self.tunnel_pin
            && req.method() != Method::CONNECT
            && req.uri().authority() == Some(pinned)
        {
            let mut parts = req.uri().clone().into_parts();
            parts.authority = Some(name.clone());
            if let Ok(uri) = Uri::from_parts(parts) {
                *req.uri_mut() = uri;
            }
        }
        // The certificate download pages; not shown in the request list.
        if self.local.is_for_us(req.uri()) {
            return self.local.respond(req.uri()).into();
        }
        // In network mode, other devices must not reach services that listen only on
        // this computer's loopback (databases, dev servers) through the proxy.
        let from_other_device = !ctx.client_addr.ip().is_loopback();
        if from_other_device {
            if targets_this_computer(req.uri()).await {
                return forbidden_local();
            }
            // The name may be re-pointed at 127.0.0.1 before the proxy connects;
            // the resolver refuses that for every name remembered here.
            if let Some(host) = req.uri().host() {
                self.lan_hosts.remember(host);
            }
        }
        // CONNECT only opens the tunnel; the decrypted requests inside it are reported.
        if req.method() == Method::CONNECT {
            // Kept before the address check below replaces the name with an IP.
            self.connect_host = req
                .uri()
                .host()
                .map(|h| (normalize_host(h), req.uri().port_u16().unwrap_or(443)));
            if from_other_device {
                // A tunnel that is not decrypted is connected by hudsucker with its
                // own DNS lookup, so point it at the address checked here.
                let Some(name) = req.uri().authority().cloned() else {
                    return forbidden_local();
                };
                match pin_to_checked_address(req.uri()).await {
                    Some(uri) => {
                        if let Some(pinned) = uri.authority().cloned()
                            && pinned != name
                        {
                            self.tunnel_pin = Some((pinned, name));
                        }
                        *req.uri_mut() = uri;
                    }
                    None => return forbidden_local(),
                }
            }
            return req.into();
        }

        let id = self.options.ids.next();
        let started = Instant::now();
        let (parts, body) = req.into_parts();
        let captured = captured_request(id, ctx.client_addr, &parts, self.source());
        let url = captured.url.clone();
        self.emit(ProxyEvent::Request(captured));
        let mut req = Request::from_parts(parts, body);

        let (map_rule, (pause_request, pause_response), delay) = {
            let rules = self.options.rules.read().unwrap_or_else(|e| e.into_inner());
            (
                rules.map_local_for(&url).cloned(),
                rules.breakpoint_for(&url),
                rules.delay_for(&url).cloned(),
            )
        };

        if pause_request {
            req = match self.pause_request(id, ctx.client_addr, req).await {
                Ok(req) => req,
                Err(aborted) => return aborted.into(),
            };
        }
        let slowed = delay.map(|d| {
            let mut note = format!("Delayed {} ms", d.delay_ms);
            if let Some(kbps) = d.kbps {
                note.push_str(&format!(", {kbps} kbps"));
            }
            (d.delay_ms, (note, d.kbps))
        });
        if let Some((ms, _)) = &slowed {
            tokio::time::sleep(std::time::Duration::from_millis(*ms)).await;
        }
        let flight = InFlight {
            id,
            started,
            method: req.method().to_string(),
            url: display_url(req.uri()),
            pause_response,
            slowed: slowed.map(|(_, s)| s),
        };

        let (parts, body) = req.into_parts();
        let body = capture(body, id, Direction::Request, self.events.clone());

        if let Some(rule) = map_rule {
            // Read the request body anyway so it is captured, then answer locally.
            tokio::spawn(async move {
                let _ = body.collect().await;
            });
            let res = map_local_response(&rule).await;
            let note = Some(format!("Map Local: {}", rule.file.display()));
            return self.finish_response(flight, res, note).await.into();
        }

        let mut parts = parts;
        // A plain-HTTP request sent through the upstream proxy carries its credentials.
        if parts.uri.scheme_str() == Some("http")
            && let Some(up) = self
                .options
                .upstream
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .filter(|u| parts.uri.host().is_some_and(|h| u.applies_to(h)))
            && let Some(auth) = up.authorization()
        {
            parts.headers.insert(PROXY_AUTHORIZATION, auth);
        }
        if from_other_device && is_plain_websocket(&parts) {
            // ws:// is connected by a library that does its own DNS lookup, so send
            // it to the address checked here; the Host header keeps the name.
            match pin_to_checked_address(&parts.uri).await {
                Some(uri) => parts.uri = uri,
                None => {
                    self.emit(ProxyEvent::Failed {
                        id,
                        error: "refused: the WebSocket host points to this computer".into(),
                    });
                    return forbidden_local();
                }
            }
        }
        self.in_flight = Some(flight);
        Request::from_parts(parts, body).into()
    }

    async fn handle_response(&mut self, _ctx: &HttpContext, res: Response<Body>) -> Response<Body> {
        match self.in_flight.take() {
            Some(f) => self.finish_response(f, res, None).await,
            None => res,
        }
    }

    async fn handle_error(
        &mut self,
        _ctx: &HttpContext,
        err: hudsucker::hyper_util::client::legacy::Error,
    ) -> Response<Body> {
        if let Some(f) = self.in_flight.take() {
            self.emit(ProxyEvent::Failed {
                id: f.id,
                error: error_chain(&err),
            });
        }
        Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .body(Body::empty())
            .expect("a status-only response is always valid")
    }

    async fn should_intercept_tls(
        &mut self,
        ctx: &HttpContext,
        hello: hudsucker::rustls::server::ClientHello<'_>,
    ) -> bool {
        let port = self.connect_host.as_ref().map_or(443, |(_, p)| *p);
        let Some(host) = hello
            .server_name()
            .map(normalize_host)
            .or_else(|| self.connect_host.as_ref().map(|(h, _)| h.clone()))
        else {
            return true;
        };
        // The certificate pages must open whatever is chosen.
        if host == CERT_HOST {
            return true;
        }
        let decrypt = self
            .options
            .decryption
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .decrypts(&host);
        if !decrypt {
            self.report_tunnel(ctx.client_addr, &host, port);
        }
        decrypt
    }
}

fn forbidden_local() -> RequestOrResponse {
    text_response(
        StatusCode::FORBIDDEN,
        "Mobile Debug Proxy does not forward other devices' requests to this computer's localhost.",
    )
    .into()
}

/// An unencrypted WebSocket upgrade (`ws://`).
fn is_plain_websocket(parts: &Parts) -> bool {
    parts.uri.scheme_str() != Some("https")
        && parts
            .headers
            .get(hudsucker::hyper::header::UPGRADE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// The user name in `Proxy-Authorization: Basic`, which clients send when their
/// proxy address has one (`http://orders@127.0.0.1:8899`). Used only as a label.
fn proxy_user(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(PROXY_AUTHORIZATION)?.to_str().ok()?;
    let (scheme, encoded) = value.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = String::from_utf8(base64_decode(encoded)?).ok()?;
    let name = decoded.split(':').next()?.trim();
    let name = name
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>();
    (!name.is_empty()).then_some(name)
}

fn captured_request(
    id: u64,
    client: SocketAddr,
    parts: &Parts,
    source: Option<String>,
) -> CapturedRequest {
    let uri = &parts.uri;
    CapturedRequest {
        id,
        started_at: SystemTime::now(),
        client,
        method: parts.method.to_string(),
        url: display_url(uri),
        host: uri
            .host()
            .map(str::to_owned)
            .or_else(|| header_value(&parts.headers, "host"))
            .unwrap_or_default(),
        path: uri
            .path_and_query()
            .map(|p| p.as_str().to_owned())
            .unwrap_or_else(|| "/".to_owned()),
        http_version: format!("{:?}", parts.version),
        headers: headers(&parts.headers),
        source,
    }
}

async fn map_local_response(rule: &MapLocalRule) -> Response<Body> {
    match tokio::fs::read(&rule.file).await {
        Ok(data) => Response::builder()
            .status(StatusCode::from_u16(rule.status).unwrap_or(StatusCode::OK))
            .header(CONTENT_TYPE, content_type_for(&rule.file))
            .header(CONTENT_LENGTH, data.len())
            .header("x-mobile-debug-proxy", "map-local")
            .body(Body::from(data))
            .expect("map local response parts are valid"),
        Err(e) => text_response(
            StatusCode::BAD_GATEWAY,
            &format!(
                "Mobile Debug Proxy Map Local could not read {}: {e}",
                rule.file.display()
            ),
        ),
    }
}

fn content_type_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "json" => "application/json",
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "xml" => "application/xml",
        "txt" | "log" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn text_response(status: StatusCode, text: &str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(text.to_owned()))
        .expect("text response parts are valid")
}

/// Largest body held in memory for editing at a breakpoint (after decoding).
pub const BREAKPOINT_BODY_LIMIT: usize = 32 * 1024 * 1024;

/// Reads a whole body for a breakpoint, stopping at [`BREAKPOINT_BODY_LIMIT`] so a
/// huge or decompression-bomb body cannot exhaust memory.
async fn collect(mut body: Body) -> Result<Bytes, String> {
    let mut out = bytes::BytesMut::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| format!("could not read the body: {e}"))?;
        if let Ok(data) = frame.into_data() {
            if out.len() + data.len() > BREAKPOINT_BODY_LIMIT {
                return Err(format!(
                    "the body is larger than {} MB, too large to edit at a breakpoint",
                    BREAKPOINT_BODY_LIMIT / (1024 * 1024)
                ));
            }
            out.extend_from_slice(&data);
        }
    }
    Ok(out.freeze())
}

/// True when every `Content-Encoding` is one hudsucker can decode.
fn decodable(headers: &HeaderMap) -> bool {
    headers
        .get_all(CONTENT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|e| e.trim().to_ascii_lowercase())
        .all(|e| {
            matches!(
                e.as_str(),
                "" | "identity" | "gzip" | "x-gzip" | "deflate" | "br" | "zstd"
            )
        })
}

/// Builds headers from user-edited pairs, skipping names or values that are not valid.
fn header_map(list: &[Header]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in list {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(k.trim().as_bytes()),
            HeaderValue::from_str(v.trim()),
        ) {
            map.append(name, value);
        }
    }
    map
}

/// Makes the length headers agree with a body that is sent in one piece.
fn set_length(headers: &mut HeaderMap, len: usize, method: &Method) {
    headers.remove(TRANSFER_ENCODING);
    if len == 0 && matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        headers.remove(CONTENT_LENGTH);
    } else {
        headers.insert(CONTENT_LENGTH, HeaderValue::from(len));
    }
}

/// The URL as people write it: no `:443` on https or `:80` on http.
fn display_url(uri: &hudsucker::hyper::Uri) -> String {
    let default_port = match uri.scheme_str() {
        Some("https") => Some(443),
        Some("http") => Some(80),
        _ => None,
    };
    match (uri.port_u16(), default_port, uri.scheme_str(), uri.host()) {
        (Some(port), Some(default), Some(scheme), Some(host)) if port == default => {
            let path = uri.path_and_query().map_or("/", |p| p.as_str());
            format!("{scheme}://{host}{path}")
        }
        _ => uri.to_string(),
    }
}

fn headers(map: &HeaderMap) -> Vec<Header> {
    map.iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect()
}

fn header_value(map: &HeaderMap, name: &str) -> Option<String> {
    map.get(name)
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
}

/// "connect failed: dns error: no such host" instead of just the outermost message.
fn error_chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(e) = source {
        text.push_str(": ");
        text.push_str(&e.to_string());
        source = e.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::display_url;

    #[test]
    fn drops_only_default_ports() {
        let u = |s: &str| display_url(&s.parse().unwrap());
        assert_eq!(
            u("https://api.example.com:443/v1?x=1"),
            "https://api.example.com/v1?x=1"
        );
        assert_eq!(u("http://example.com:80/"), "http://example.com/");
        assert_eq!(
            u("https://example.com:8443/a"),
            "https://example.com:8443/a"
        );
        assert_eq!(u("http://127.0.0.1:3000/a"), "http://127.0.0.1:3000/a");
    }
}
