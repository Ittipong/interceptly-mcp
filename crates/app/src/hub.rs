//! State shared between the window and the MCP server, which runs on other threads.
//!
//! Proxy events pass through a relay task that keeps a copy of the traffic for
//! MCP (looked up by request id, never by list position) and then forwards each
//! event to the window. Anything that changes what the window shows (clearing,
//! filtering, editing rules) is sent to the window as a [`UiCommand`] and done
//! there, so the window's list and the rules file have a single writer.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use interceptly_core::{
    Breakpoints, Decryption, Paused, ProxyEvent, Rules, SharedDecryption, SharedRules,
    SharedUpstream,
};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot};

use crate::domains::SharedPins;
use crate::launch::Launcher;
use crate::redact::Redactor;
use crate::store::Store;
use crate::update::Updater;

/// A rule change from MCP, run on the UI thread. Returns what to report back.
pub type RuleEdit = Box<dyn FnOnce(&mut Rules) -> Result<Value, String> + Send>;

/// A change to pins or decryption from MCP, run on the UI thread.
pub type DomainEdit =
    Box<dyn FnOnce(&mut Vec<String>, &mut Decryption) -> Result<Value, String> + Send>;

pub enum UiCommand {
    Clear(oneshot::Sender<()>),
    SetFilter(String, oneshot::Sender<()>),
    EditRules(RuleEdit, oneshot::Sender<Result<Value, String>>),
    EditDomains(DomainEdit, oneshot::Sender<Result<Value, String>>),
    /// Start (true) or stop the proxy. Answers with where it listens, or why it could not start.
    SetProxyRunning(bool, oneshot::Sender<Result<Option<SocketAddr>, String>>),
}

/// Where the proxy listens, for `get_status`. Updated by the window.
#[derive(Clone, Default)]
pub struct ProxyStatus {
    /// `None` while the proxy is stopped.
    pub listen: Option<SocketAddr>,
    pub lan_ips: Vec<IpAddr>,
    pub ca_path: PathBuf,
}

pub struct Hub {
    traffic: Mutex<Store>,
    paused: Mutex<BTreeMap<u64, Paused>>,
    /// Woken after every batch of events.
    pub changed: Notify,
    pub rules: SharedRules,
    pub breakpoints: Breakpoints,
    pub pins: SharedPins,
    pub decryption: SharedDecryption,
    pub upstream: SharedUpstream,
    /// Hides secrets in what MCP returns. Only the window can switch it off.
    pub redactor: Redactor,
    /// Whether `run_with_proxy` may run commands. Only the window changes it.
    pub commands_allowed: AtomicBool,
    launcher: std::sync::OnceLock<Arc<Launcher>>,
    pub data_dir: PathBuf,
    /// The once-a-day check for a newer version on GitHub.
    pub updater: Arc<Updater>,
    status: Mutex<ProxyStatus>,
    /// When off, new requests pass through the proxy (rules still apply) but
    /// are not listed. Set by the window or MCP; the window shows it.
    recording: AtomicBool,
    commands: std::sync::mpsc::Sender<UiCommand>,
}

impl Hub {
    pub fn new(
        rules: SharedRules,
        breakpoints: Breakpoints,
        pins: SharedPins,
        decryption: SharedDecryption,
        upstream: SharedUpstream,
        data_dir: PathBuf,
    ) -> (Arc<Self>, std::sync::mpsc::Receiver<UiCommand>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let hub = Self {
            traffic: Mutex::default(),
            paused: Mutex::default(),
            changed: Notify::new(),
            rules,
            breakpoints,
            pins,
            decryption,
            upstream,
            redactor: Redactor::default(),
            commands_allowed: AtomicBool::new(true),
            launcher: std::sync::OnceLock::new(),
            updater: Arc::new(Updater::load(&data_dir)),
            data_dir,
            status: Mutex::default(),
            recording: AtomicBool::new(true),
            commands: tx,
        };
        (Arc::new(hub), rx)
    }

    pub fn set_launcher(&self, launcher: Arc<Launcher>) {
        let _ = self.launcher.set(launcher);
    }

    /// Opens browsers and runs commands; set once the proxy can be reached.
    pub fn launcher(&self) -> Result<&Arc<Launcher>, String> {
        self.launcher
            .get()
            .ok_or_else(|| "The app is still starting.".to_owned())
    }

    pub fn traffic(&self) -> MutexGuard<'_, Store> {
        lock(&self.traffic)
    }

    pub fn paused(&self) -> MutexGuard<'_, BTreeMap<u64, Paused>> {
        lock(&self.paused)
    }

    pub fn status(&self) -> ProxyStatus {
        lock(&self.status).clone()
    }

    pub fn set_status(&self, status: ProxyStatus) {
        *lock(&self.status) = status;
    }

    pub fn recording(&self) -> bool {
        self.recording.load(Ordering::Relaxed)
    }

    pub fn set_recording(&self, on: bool) {
        self.recording.store(on, Ordering::Relaxed);
    }

    /// False for a new request that arrives while recording is off. Later events
    /// for it are then ignored, as the list doesn't know its id. Pauses still go
    /// through, so a breakpoint never leaves a request hanging unseen.
    fn keeps(&self, event: &ProxyEvent) -> bool {
        !matches!(event, ProxyEvent::Request(_)) || self.recording()
    }

    fn apply(&self, event: &ProxyEvent) {
        match event {
            ProxyEvent::Paused(p) => {
                self.paused().insert(p.pause_id, p.clone());
            }
            ProxyEvent::Resumed { pause_id, .. } => {
                self.paused().remove(pause_id);
            }
            _ => {}
        }
        self.traffic().apply(event.clone());
    }

    /// Asks the window to do something and waits for it to be done.
    pub async fn ask_ui<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<T>) -> UiCommand,
    ) -> Result<T, String> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .send(make(tx))
            .map_err(|_| "The app window is closing.".to_owned())?;
        tokio::time::timeout(Duration::from_secs(10), rx)
            .await
            .map_err(|_| "The app window did not respond.".to_owned())?
            .map_err(|_| "The app window is closing.".to_owned())
    }
}

/// Keeps the MCP copy of the traffic up to date, then hands each event to the window.
pub fn spawn_relay(
    runtime: &tokio::runtime::Handle,
    hub: Arc<Hub>,
    mut from_proxy: mpsc::UnboundedReceiver<ProxyEvent>,
    to_window: mpsc::UnboundedSender<ProxyEvent>,
) {
    runtime.spawn(async move {
        while let Some(event) = from_proxy.recv().await {
            // Take whatever else is already queued before waking waiters.
            let mut more = Vec::new();
            for e in std::iter::once(event).chain(std::iter::from_fn(|| from_proxy.try_recv().ok()))
            {
                if hub.keeps(&e) {
                    hub.apply(&e);
                    more.push(e);
                }
            }
            if more.is_empty() {
                continue;
            }
            hub.changed.notify_waiters();
            for e in more {
                if to_window.send(e).is_err() {
                    return;
                }
            }
        }
    });
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // The data is still consistent if another thread panicked while holding it.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use interceptly_core::CapturedRequest;

    use super::*;

    fn request(id: u64) -> ProxyEvent {
        ProxyEvent::Request(CapturedRequest {
            id,
            started_at: SystemTime::now(),
            client: "127.0.0.1:5000".parse().unwrap(),
            method: "GET".into(),
            url: "http://a.test/".into(),
            host: "a.test".into(),
            path: "/".into(),
            http_version: "HTTP/1.1".into(),
            headers: vec![],
            source: None,
        })
    }

    #[tokio::test]
    async fn requests_made_while_not_recording_are_not_listed() {
        let (hub, _commands) = Hub::new(
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            PathBuf::new(),
        );
        let (proxy_tx, proxy_rx) = mpsc::unbounded_channel();
        let (window_tx, mut window_rx) = mpsc::unbounded_channel();
        spawn_relay(
            &tokio::runtime::Handle::current(),
            hub.clone(),
            proxy_rx,
            window_tx,
        );

        proxy_tx.send(request(1)).unwrap();
        assert_eq!(window_rx.recv().await.unwrap().id(), 1);
        hub.set_recording(false);
        proxy_tx.send(request(2)).unwrap();
        proxy_tx
            .send(ProxyEvent::Failed {
                id: 2,
                error: "x".into(),
            })
            .unwrap();
        // #2 never reaches the window; its later event does, and the list ignores it.
        assert!(matches!(
            window_rx.recv().await.unwrap(),
            ProxyEvent::Failed { id: 2, .. }
        ));
        hub.set_recording(true);
        proxy_tx.send(request(3)).unwrap();
        assert_eq!(window_rx.recv().await.unwrap().id(), 3);
        assert_eq!(hub.traffic().len(), 2);
    }
}
