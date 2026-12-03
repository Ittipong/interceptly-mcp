//! What the proxy reports about each request it sees.

use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

pub use bytes::Bytes;

use crate::breakpoint::Paused;

/// Header name and value. Values that are not valid UTF-8 are shown lossily.
pub type Header = (String, String);

/// Per request, in order: one `Request`, then one `Response` or `Failed`.
/// `Body` events (at most one per direction) can arrive any time after `Request`.
/// A breakpoint adds `Paused` then `Resumed`; if the user edited the request,
/// `RequestUpdated` carries what was actually sent.
#[derive(Debug, Clone)]
pub enum ProxyEvent {
    Request(CapturedRequest),
    RequestUpdated(CapturedRequest),
    Response(CapturedResponse),
    Body(CapturedBody),
    Paused(Paused),
    Resumed { id: u64, pause_id: u64 },
    Failed { id: u64, error: String },
}

impl ProxyEvent {
    /// The request this event belongs to.
    pub fn id(&self) -> u64 {
        match self {
            Self::Request(r) | Self::RequestUpdated(r) => r.id,
            Self::Response(r) => r.id,
            Self::Paused(p) => p.id,
            Self::Resumed { id, .. } => *id,
            Self::Body(b) => b.id,
            Self::Failed { id, .. } => *id,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CapturedRequest {
    /// Increases by one per request, starting at 1.
    pub id: u64,
    pub started_at: SystemTime,
    pub client: SocketAddr,
    pub method: String,
    /// Full URL, including scheme and host (also for decrypted HTTPS).
    pub url: String,
    pub host: String,
    /// Path plus query string.
    pub path: String,
    pub http_version: String,
    pub headers: Vec<Header>,
    /// Who sent it, when known: the name a client put in its proxy address
    /// (`http://orders@127.0.0.1:8899`), or the label of the listener it came
    /// through (a browser the app opened, a route between two services).
    pub source: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CapturedResponse {
    pub id: u64,
    pub status: u16,
    /// From sending the request upstream until the response headers arrived.
    pub duration: Duration,
    pub headers: Vec<Header>,
    pub content_type: Option<String>,
    /// From `Content-Length`; `None` for chunked or streamed bodies until the body event.
    pub body_size: Option<u64>,
    /// Set when the response did not come unchanged from the server,
    /// e.g. "Map Local: /path/file.json" or "Edited at breakpoint".
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Request,
    Response,
}

/// A body exactly as it went over the wire (still compressed if it was).
#[derive(Debug, Clone)]
pub struct CapturedBody {
    pub id: u64,
    pub direction: Direction,
    /// The first bytes of the body, up to the capture limit.
    pub data: Bytes,
    /// Every byte that passed through, including any not kept.
    pub total_size: u64,
    /// `data` holds less than `total_size`.
    pub truncated: bool,
    /// False if the transfer stopped before the body ended.
    pub complete: bool,
}
