//! Pausing a request or response until the user decides what to send on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use tokio::sync::oneshot;

use crate::event::Header;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Before the request goes to the server.
    Request,
    /// Before the response goes back to the client.
    Response,
}

/// The parts of a message the user can change. For a request `status` is 0;
/// for a response `method` and `url` describe the request it answers.
#[derive(Debug, Clone, PartialEq)]
pub struct EditableMessage {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub headers: Vec<Header>,
    /// Decoded (decompressed) body. `Content-Encoding` was removed from `headers`.
    pub body: Bytes,
}

#[derive(Debug, Clone)]
pub enum Decision {
    /// Send this message on. Headers like `Content-Length` are fixed up to match the body.
    Continue(EditableMessage),
    /// Send the original on unchanged.
    ContinueUnchanged,
    /// Stop here: the client gets an error response and the server is not contacted
    /// (request stage) or its response is dropped (response stage).
    Abort,
}

/// A paused message waiting for [`Breakpoints::resolve`].
#[derive(Debug, Clone)]
pub struct Paused {
    /// Identifies this pause; different from the request id.
    pub pause_id: u64,
    /// The request this belongs to.
    pub id: u64,
    pub stage: Stage,
    pub message: EditableMessage,
}

/// Pending pauses. Clone it into the proxy (through `ProxyOptions`) and the UI.
#[derive(Debug, Clone, Default)]
pub struct Breakpoints {
    waiting: Arc<Mutex<HashMap<u64, oneshot::Sender<Decision>>>>,
    next: Arc<AtomicU64>,
}

impl Breakpoints {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a pause and returns its id and the receiver the proxy waits on.
    pub(crate) fn register(&self) -> (u64, oneshot::Receiver<Decision>) {
        let pause_id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.lock().insert(pause_id, tx);
        (pause_id, rx)
    }

    /// Delivers the user's decision. False if the pause is unknown or the client
    /// already went away.
    pub fn resolve(&self, pause_id: u64, decision: Decision) -> bool {
        match self.lock().remove(&pause_id) {
            Some(tx) => tx.send(decision).is_ok(),
            None => false,
        }
    }

    /// Lets every paused message continue unchanged (e.g. when the app closes).
    pub fn release_all(&self) {
        for (_, tx) in self.lock().drain() {
            let _ = tx.send(Decision::ContinueUnchanged);
        }
    }

    pub fn pending(&self) -> usize {
        self.lock().len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, oneshot::Sender<Decision>>> {
        // A panic while holding this lock leaves the map itself intact.
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolve_delivers_the_decision_once() {
        let bp = Breakpoints::new();
        let (id, rx) = bp.register();
        assert_eq!(bp.pending(), 1);
        assert!(bp.resolve(id, Decision::Abort));
        assert!(matches!(rx.await.unwrap(), Decision::Abort));
        assert!(
            !bp.resolve(id, Decision::Abort),
            "second resolve is a no-op"
        );
        assert_eq!(bp.pending(), 0);
    }

    #[tokio::test]
    async fn release_all_continues_everything_unchanged() {
        let bp = Breakpoints::new();
        let (a, ra) = bp.register();
        let (b, rb) = bp.register();
        assert_ne!(a, b);
        bp.release_all();
        assert!(matches!(ra.await.unwrap(), Decision::ContinueUnchanged));
        assert!(matches!(rb.await.unwrap(), Decision::ContinueUnchanged));
    }
}
