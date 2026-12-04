//! Proxy engine for Interceptly: a MITM HTTP/HTTPS proxy that reports every
//! request and response it forwards, plus the root CA it signs with.
//!
//! ```no_run
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let ca = interceptly_core::RootCa::load_or_create("ca-dir".as_ref())?;
//! let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
//! let proxy = interceptly_core::start("127.0.0.1:8899".parse()?, &ca, tx).await?;
//! while let Some(event) = rx.recv().await {
//!     println!("{event:?}");
//! }
//! proxy.shutdown().await;
//! # Ok(()) }
//! ```

mod body;
mod breakpoint;
mod ca;
mod decrypt;
mod event;
mod guard;
mod local;
mod proxy;
mod rules;
mod upstream;

pub use body::{BODY_CAPTURE_LIMIT, decode_content};
pub use breakpoint::{Breakpoints, Decision, EditableMessage, Paused, Stage};
pub use ca::{CaError, RootCa};
pub use decrypt::{Decryption, SharedDecryption, host_matches, normalize_host};
pub use event::{
    Bytes, CapturedBody, CapturedRequest, CapturedResponse, Direction, Header, ProxyEvent,
};
pub use local::{CERT_HOST, lan_addresses};
pub use proxy::{
    Listener, ProxyError, ProxyHandle, ProxyOptions, RequestIds, SHUTDOWN_GRACE, TUNNEL_NOTE,
    start, start_listener, start_with,
};
pub use rules::{BreakpointRule, DelayRule, MapLocalRule, Rules, SharedRules, url_matches};
pub use upstream::{SharedUpstream, Upstream};
