//! Sources of traffic other than devices pointed at the proxy: a browser the app
//! opens, and commands it runs (local services, scripts) with their calls to
//! other services sent through routes.

pub mod chrome;
pub mod env;
pub mod ports;
pub mod process;

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use interceptly_core::{Listener, ProxyEvent, ProxyHandle, ProxyOptions, RootCa};
use tokio::sync::mpsc;

pub use process::{Process, Routed, State};

/// The source label of the browser the app opens.
pub const BROWSER_SOURCE: &str = "browser";

/// A listener that sends one caller's requests to one service. It runs until
/// the app quits; dropping the handle would stop it.
struct Route {
    caller: String,
    target: String,
    handle: ProxyHandle,
}

pub struct Launcher {
    ca: Arc<RootCa>,
    events: mpsc::UnboundedSender<ProxyEvent>,
    options: ProxyOptions,
    pub data_dir: PathBuf,
    routes: tokio::sync::Mutex<Vec<Route>>,
    /// Proxy listeners that label everything through them, by label: the browser,
    /// and each command run (not every client can put a name in its proxy address).
    labelled: tokio::sync::Mutex<BTreeMap<String, ProxyHandle>>,
    processes: Mutex<Vec<Arc<Process>>>,
    next_id: AtomicU32,
    /// Local services by port, from commands started here and project files read.
    services: Mutex<BTreeMap<u16, String>>,
}

impl Launcher {
    pub fn new(
        ca: Arc<RootCa>,
        events: mpsc::UnboundedSender<ProxyEvent>,
        options: ProxyOptions,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            ca,
            events,
            options,
            data_dir,
            routes: tokio::sync::Mutex::default(),
            labelled: tokio::sync::Mutex::default(),
            processes: Mutex::default(),
            next_id: AtomicU32::new(1),
            services: Mutex::default(),
        }
    }

    pub fn ca(&self) -> &RootCa {
        &self.ca
    }

    async fn listen(&self, config: Listener) -> Result<ProxyHandle, String> {
        interceptly_core::start_listener(
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0),
            &self.ca,
            self.events.clone(),
            self.options.clone(),
            config,
        )
        .await
        .map_err(|e| e.to_string())
    }

    /// The port of the route from `caller` to `target`, opened on first use.
    pub async fn route(&self, caller: &str, target: &str) -> Result<u16, String> {
        let mut routes = self.routes.lock().await;
        if let Some(r) = routes
            .iter()
            .find(|r| r.caller == caller && r.target == target)
        {
            return Ok(r.handle.addr().port());
        }
        let handle = self
            .listen(Listener {
                source: Some(caller.to_owned()),
                target: Some(target.to_owned()),
            })
            .await?;
        let port = handle.addr().port();
        routes.push(Route {
            caller: caller.to_owned(),
            target: target.to_owned(),
            handle,
        });
        Ok(port)
    }

    /// The port of a proxy listener that reports `label` as the source of
    /// everything sent through it, opened on first use.
    pub async fn labelled_port(&self, label: &str) -> Result<u16, String> {
        let mut labelled = self.labelled.lock().await;
        if let Some(h) = labelled.get(label) {
            return Ok(h.addr().port());
        }
        let handle = self
            .listen(Listener {
                source: Some(label.to_owned()),
                target: None,
            })
            .await?;
        let port = handle.addr().port();
        labelled.insert(label.to_owned(), handle);
        Ok(port)
    }

    pub async fn browser_port(&self) -> Result<u16, String> {
        self.labelled_port(BROWSER_SOURCE).await
    }

    pub fn browser_profile(&self) -> PathBuf {
        self.data_dir.join("browser-profile")
    }

    /// System roots plus the proxy's certificate, written next to it.
    pub fn ca_bundle(&self) -> Option<PathBuf> {
        let roots = std::fs::read_to_string(env::system_roots()?).ok()?;
        let path = self.data_dir.join("ca-bundle.pem");
        let text = format!("{roots}\n{}", self.ca.cert_pem());
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&path, text).ok()?;
        }
        Some(path)
    }

    pub fn start(
        &self,
        name: String,
        command: String,
        cwd: &Path,
        vars: Vec<(String, String)>,
        port: Option<u16>,
        routed: Vec<Routed>,
    ) -> Result<Arc<Process>, String> {
        let p = process::spawn(process::Spec {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            name: name.clone(),
            command,
            cwd,
            env: vars,
            port,
            routed,
        })?;
        if let Some(port) = port {
            self.remember_service(port, &name);
        }
        lock(&self.processes).push(p.clone());
        Ok(p)
    }

    pub fn processes(&self) -> Vec<Arc<Process>> {
        lock(&self.processes).clone()
    }

    pub fn process(&self, id: u32) -> Option<Arc<Process>> {
        lock(&self.processes).iter().find(|p| p.id == id).cloned()
    }

    /// Stops every command still running; called when the app quits.
    pub fn stop_all(&self) {
        for p in lock(&self.processes).iter() {
            p.stop();
        }
    }

    pub fn remember_service(&self, port: u16, name: &str) {
        lock(&self.services).insert(port, name.to_owned());
    }

    pub fn services(&self) -> BTreeMap<u16, String> {
        lock(&self.services).clone()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
