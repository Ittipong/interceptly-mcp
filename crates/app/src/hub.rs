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
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use proxy_core::{
    Breakpoints, Decryption, Paused, ProxyEvent, Rules, SharedDecryption, SharedRules,
};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot};

use crate::domains::SharedPins;
use crate::store::Store;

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
}

/// Where the proxy listens, for `get_status`. Updated by the window.
#[derive(Clone, Default)]
pub struct ProxyStatus {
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
    pub data_dir: PathBuf,
    status: Mutex<ProxyStatus>,
    commands: std::sync::mpsc::Sender<UiCommand>,
}

impl Hub {
    pub fn new(
        rules: SharedRules,
        breakpoints: Breakpoints,
        pins: SharedPins,
        decryption: SharedDecryption,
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
            data_dir,
            status: Mutex::default(),
            commands: tx,
        };
        (Arc::new(hub), rx)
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
            hub.apply(&event);
            // Take whatever else is already queued before waking waiters.
            let mut more = vec![event];
            while let Ok(next) = from_proxy.try_recv() {
                hub.apply(&next);
                more.push(next);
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
