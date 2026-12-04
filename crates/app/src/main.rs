// Hide the console window for release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod device;
mod domains;
mod domains_view;
mod hub;
mod launch;
mod mcp;
mod mcp_view;
mod paused_view;
mod project;
mod redact;
mod rules_file;
mod rules_view;
mod store;
mod trace;
mod update;

use std::cell::{Cell, RefCell};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use interceptly_core::{Breakpoints, ProxyEvent, ProxyHandle, ProxyOptions, RootCa};
use slint::{ComponentHandle, FilterModel, Model, ModelRc, Timer, TimerMode, VecModel};
use tokio::sync::mpsc;

use domains_view::Domains;
use hub::{Hub, ProxyStatus, UiCommand};
use paused_view::{PANEL_PAUSED, PausedQueue};
use rules_view::RulesState;
use store::{Change, Store, row_matches};

slint::include_modules!();

/// Override with the INTERCEPTLY_LISTEN environment variable. Loopback only by default,
/// so the proxy is not open to the whole network until the user turns that on.
const DEFAULT_LISTEN: &str = "127.0.0.1:8899";
/// New events are applied to the UI in batches, at most this often.
const UI_REFRESH: Duration = Duration::from_millis(100);
/// Where "Buy me a coffee" in the status bar goes.
const SUPPORT_URL: &str = "https://www.buymeacoffee.com/ittipongit7";

/// Owns the running proxy and can restart it on another address.
struct ProxyControl {
    runtime: tokio::runtime::Runtime,
    ca: Arc<RootCa>,
    events: mpsc::UnboundedSender<ProxyEvent>,
    /// Shared across restarts, so request numbers never repeat in the list and
    /// rules and pauses carry over.
    options: ProxyOptions,
    handle: Option<ProxyHandle>,
    port: u16,
    /// Network mode, kept while the proxy is stopped.
    lan: bool,
}

impl ProxyControl {
    fn addr(&self) -> Option<SocketAddr> {
        self.handle.as_ref().map(ProxyHandle::addr)
    }

    /// (Re)starts the proxy on all interfaces (`lan`) or loopback only.
    /// On failure the previous address is restored if possible.
    fn listen(&mut self, lan: bool) -> Result<SocketAddr, String> {
        let ip: IpAddr = if lan {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        }
        .into();
        let previous = self.addr();
        if let Some(handle) = self.handle.take() {
            self.runtime.block_on(handle.shutdown());
        }
        match self.start(SocketAddr::new(ip, self.port)) {
            Ok(addr) => {
                self.lan = lan;
                Ok(addr)
            }
            Err(e) => {
                if let Some(prev) = previous {
                    let _ = self.start(prev);
                }
                Err(e)
            }
        }
    }

    fn start(&mut self, addr: SocketAddr) -> Result<SocketAddr, String> {
        let handle = self
            .runtime
            .block_on(interceptly_core::start_with(
                addr,
                &self.ca,
                self.events.clone(),
                self.options.clone(),
            ))
            .map_err(|e| e.to_string())?;
        let addr = handle.addr();
        self.port = addr.port();
        self.handle = Some(handle);
        Ok(addr)
    }

    /// Starts the proxy again in the last network mode, or stops it.
    fn set_running(&mut self, on: bool) -> Result<Option<SocketAddr>, String> {
        match (on, self.addr()) {
            (true, None) => self.listen(self.lan).map(Some),
            (false, Some(_)) => {
                self.shutdown();
                Ok(None)
            }
            (_, addr) => Ok(addr),
        }
    }

    fn shutdown(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.runtime.block_on(handle.shutdown());
        }
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,hudsucker=warn".into()),
        )
        .init();

    let listen: SocketAddr = std::env::var("INTERCEPTLY_LISTEN")
        .unwrap_or_else(|_| DEFAULT_LISTEN.to_owned())
        .parse()
        .context("INTERCEPTLY_LISTEN must look like 127.0.0.1:8899")?;
    // INTERCEPTLY_DATA_DIR runs a second copy (tests, demos) without touching
    // the certificate, rules and settings of the one in daily use.
    let data_dir = match std::env::var_os("INTERCEPTLY_DATA_DIR") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => dirs::data_dir()
            .context("could not find the user's application data folder")?
            .join("interceptly"),
    };
    let ca = Arc::new(RootCa::load_or_create(&data_dir)?);
    let ca_path = ca.cert_path().to_path_buf();

    let (pins, decryption) = domains::load(&data_dir);
    let options = ProxyOptions {
        rules: std::sync::Arc::new(std::sync::RwLock::new(rules_file::load(&data_dir))),
        decryption: Arc::new(std::sync::RwLock::new(decryption)),
        upstream: Arc::new(std::sync::RwLock::new(mcp::sources::load_upstream(
            &data_dir,
        ))),
        ..ProxyOptions::default()
    };
    let pins: domains::SharedPins = Arc::new(std::sync::RwLock::new(pins));
    let domains = Rc::new(Domains::new(
        pins.clone(),
        options.decryption.clone(),
        data_dir.clone(),
    ));
    let rules = Rc::new(RulesState::new(options.rules.clone(), data_dir.clone()));
    let breakpoints: Breakpoints = options.breakpoints.clone();
    let paused = Rc::new(PausedQueue::new(breakpoints.clone()));

    let (hub, commands) = Hub::new(
        options.rules.clone(),
        breakpoints.clone(),
        pins,
        options.decryption.clone(),
        options.upstream.clone(),
        data_dir.clone(),
    );
    let runtime = tokio::runtime::Runtime::new().context("could not start the async runtime")?;
    let background = runtime.handle().clone();
    // Proxy events go through the hub (which keeps a copy for MCP) to the window.
    let (proxy_tx, proxy_rx) = mpsc::unbounded_channel();
    let (window_tx, window_rx) = mpsc::unbounded_channel();
    hub::spawn_relay(runtime.handle(), hub.clone(), proxy_rx, window_tx);
    let launcher = Arc::new(launch::Launcher::new(
        ca.clone(),
        proxy_tx.clone(),
        options.clone(),
        data_dir.clone(),
    ));
    hub.set_launcher(launcher.clone());
    let mcp = Rc::new(
        mcp_view::McpControl::new(runtime.handle().clone(), hub.clone(), data_dir.clone())
            .context("could not set up the MCP access key")?,
    );

    let mut control = ProxyControl {
        runtime,
        ca,
        events: proxy_tx,
        options,
        handle: None,
        port: listen.port(),
        lan: listen.ip().is_unspecified(),
    };
    control
        .start(listen)
        .map_err(anyhow::Error::msg)
        .context("could not start the proxy")?;
    let control = Rc::new(RefCell::new(control));

    let ui = AppWindow::new()?;
    ui.set_ca_path(ca_path.display().to_string().into());
    ui.set_is_macos(cfg!(target_os = "macos"));
    ui.set_lan_enabled(listen.ip().is_unspecified());
    hub.set_status(ProxyStatus {
        ca_path: ca_path.clone(),
        ..ProxyStatus::default()
    });
    show_address(&ui, &control.borrow(), &hub);

    wire_traffic(
        &ui,
        window_rx,
        commands,
        hub.clone(),
        rules.clone(),
        paused.clone(),
        domains,
    );
    let updater = hub.updater.clone();
    wire_setup(&ui, control.clone(), ca_path, hub);
    rules_view::wire(&ui, rules);
    paused_view::wire(&ui, paused);
    mcp_view::wire(&ui, mcp.clone());
    ui.on_support_clicked(|| open_in_browser(SUPPORT_URL));
    wire_update(&ui, &background, updater);
    ui.run()?;

    mcp.stop();
    // Commands started for the assistant end with the app.
    launcher.stop_all();
    // Nothing is left hanging in a client when the window closes.
    breakpoints.release_all();
    control.borrow_mut().shutdown();
    Ok(())
}

/// Updates everything in the UI that depends on where the proxy listens.
fn show_address(ui: &AppWindow, control: &ProxyControl, hub: &Hub) {
    let lan_ips = interceptly_core::lan_addresses();
    hub.set_status(ProxyStatus {
        listen: control.addr(),
        lan_ips: lan_ips.clone(),
        ..hub.status()
    });
    ui.set_proxy_running(control.addr().is_some());
    let Some(addr) = control.addr() else { return };
    let port = addr.port();
    let shown = if addr.ip().is_unspecified() {
        SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)
    } else {
        addr
    };
    ui.set_listen_address(shown.to_string().into());
    ui.set_proxy_port(port.to_string().into());

    let lines: Vec<String> = lan_ips
        .iter()
        .map(|ip| format!("Server {ip}   Port {port}"))
        .collect();
    ui.set_lan_addresses(lines.join("\n").into());
    match lan_ips.first() {
        Some(ip) => {
            let url = format!("http://{ip}:{port}/");
            if let Some(img) = device::qr_image(&url) {
                ui.set_qr(img);
            }
            ui.set_cert_url(url.into());
        }
        None => ui.set_cert_url(format!("http://{}/", interceptly_core::CERT_HOST).into()),
    }
}

fn wire_setup(
    ui: &AppWindow,
    control: Rc<RefCell<ProxyControl>>,
    ca_path: std::path::PathBuf,
    hub: Arc<Hub>,
) {
    ui.on_lan_toggled({
        let ui = ui.as_weak();
        let control = control.clone();
        let hub = hub.clone();
        move |on| {
            let Some(ui) = ui.upgrade() else { return };
            let result = control.borrow_mut().listen(on);
            match result {
                Ok(_) => ui.set_lan_error("".into()),
                Err(e) => {
                    ui.set_lan_error(format!("Could not switch: {e}").into());
                    let actual = control
                        .borrow()
                        .addr()
                        .is_some_and(|a| a.ip().is_unspecified());
                    ui.set_lan_enabled(actual);
                }
            }
            show_address(&ui, &control.borrow(), &hub);
        }
    });

    ui.on_set_proxy_running({
        let ui = ui.as_weak();
        let control = control.clone();
        let hub = hub.clone();
        move |on| {
            let Some(ui) = ui.upgrade() else {
                return "".into();
            };
            let result = control.borrow_mut().set_running(on);
            show_address(&ui, &control.borrow(), &hub);
            let message = match result {
                Ok(_) => String::new(),
                Err(e) => format!("Could not start the proxy: {e}"),
            };
            ui.set_domain_message(message.as_str().into());
            message.into()
        }
    });

    ui.on_recording_toggled({
        let ui = ui.as_weak();
        let hub = hub.clone();
        move || {
            hub.set_recording(!hub.recording());
            if let Some(ui) = ui.upgrade() {
                ui.set_recording(hub.recording());
            }
        }
    });

    ui.on_install_in_simulator({
        let ui = ui.as_weak();
        move || {
            let Some(app) = ui.upgrade() else { return };
            app.set_simulator_busy(true);
            app.set_simulator_status("".into());
            let ui = ui.clone();
            let ca_path = ca_path.clone();
            // xcrun can take seconds; keep the window responsive.
            std::thread::spawn(move || {
                let result = device::install_ca_in_simulators(&ca_path);
                let _ = ui.upgrade_in_event_loop(move |app| {
                    app.set_simulator_busy(false);
                    let (ok, text) = match result {
                        Ok(t) => (true, t),
                        Err(t) => (false, t),
                    };
                    app.set_simulator_ok(ok);
                    app.set_simulator_status(text.into());
                });
            });
        }
    });
}

/// The notice for a newer version on GitHub and its on/off switch. The check runs
/// in the background, so it never slows the start.
fn wire_update(ui: &AppWindow, runtime: &tokio::runtime::Handle, updater: Arc<update::Updater>) {
    ui.set_app_version(update::INSTALLED.into());
    ui.set_update_check(updater.enabled());
    let show = |ui: &AppWindow, found: Option<update::Available>| {
        let (version, url) = found.map(|a| (a.version, a.url)).unwrap_or_default();
        ui.set_update_version(version.into());
        ui.set_update_url(url.into());
    };
    show(ui, updater.notice());
    let check = {
        let ui = ui.as_weak();
        let updater = updater.clone();
        let runtime = runtime.clone();
        move || {
            let ui = ui.clone();
            let updater = updater.clone();
            runtime.spawn(async move {
                let found = updater.check_if_due().await;
                let _ = ui.upgrade_in_event_loop(move |ui| show(&ui, found));
            });
        }
    };
    check();

    ui.on_update_download({
        let ui = ui.as_weak();
        move || {
            // Only a GitHub release page, whatever the answer contained.
            if let Some(ui) = ui.upgrade()
                && let url = ui.get_update_url()
                && url.starts_with("https://github.com/")
            {
                open_in_browser(&url);
            }
        }
    });
    ui.on_update_dismissed({
        let ui = ui.as_weak();
        let updater = updater.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            updater.dismiss(ui.get_update_version().as_str());
            ui.set_update_version("".into());
        }
    });
    ui.on_update_check_toggled({
        let ui = ui.as_weak();
        move |on| {
            updater.set_enabled(on);
            if on {
                check();
            } else if let Some(ui) = ui.upgrade() {
                ui.set_update_version("".into());
            }
        }
    });
}

/// Connects the proxy's event stream and the list/detail actions to the window.
/// Everything here runs on the UI thread.
fn wire_traffic(
    ui: &AppWindow,
    mut rx: mpsc::UnboundedReceiver<ProxyEvent>,
    commands: std::sync::mpsc::Receiver<UiCommand>,
    hub: Arc<Hub>,
    rules: Rc<RulesState>,
    paused: Rc<PausedQueue>,
    domains: Rc<Domains>,
) {
    let store = Rc::new(RefCell::new(Store::default()));
    ui.set_domain_rows(ModelRc::from(domains.model.clone()));
    domains.show_mode(ui);
    // One row per store entry, same order, so a store index is a model index.
    let all_rows = Rc::new(VecModel::<RequestRow>::default());
    let filter = Rc::new(RefCell::new(String::new()));
    let visible = Rc::new(FilterModel::new(all_rows.clone(), {
        let filter = filter.clone();
        let domains = domains.clone();
        move |row: &RequestRow| row_matches(row, &filter.borrow()) && domains.shows(row)
    }));
    let selected_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));

    ui.set_rows(ModelRc::from(visible.clone()));

    let show_detail = Rc::new({
        let ui = ui.as_weak();
        let store = store.clone();
        move |id: Option<u64>| {
            let Some(ui) = ui.upgrade() else { return };
            let detail = id.and_then(|id| store.borrow().detail_by_id(id));
            match detail {
                Some(d) => {
                    ui.set_detail_title(d.title.into());
                    ui.set_detail_summary(d.summary.into());
                    ui.set_detail_request_headers(d.request_headers.into());
                    ui.set_detail_response_headers(d.response_headers.into());
                    ui.set_detail_request_body(d.request_body.into());
                    ui.set_detail_response_body(d.response_body.into());
                    ui.set_detail_tunnel(id.is_some_and(|id| store.borrow().is_tunnel(id)));
                }
                None => {
                    ui.set_detail_title("".into());
                    ui.set_selected_index(-1);
                }
            }
        }
    });

    // Positions change when what is shown changes, so drop the selection.
    let refilter = Rc::new({
        let visible = visible.clone();
        let selected_id = selected_id.clone();
        let show_detail = show_detail.clone();
        move || {
            visible.reset();
            selected_id.set(None);
            show_detail(None);
        }
    });

    let apply_filter = Rc::new({
        let refilter = refilter.clone();
        move |text: &str| {
            *filter.borrow_mut() = text.trim().to_lowercase();
            refilter();
        }
    });

    // After pins or decryption change: save done by `Domains::edit`; recount and redraw.
    let domains_changed = Rc::new({
        let ui = ui.as_weak();
        let store = store.clone();
        let domains = domains.clone();
        let refilter = refilter.clone();
        move |message: &str| {
            domains.recount(&store.borrow());
            domains.rebuild();
            refilter();
            if let Some(ui) = ui.upgrade() {
                domains.show_mode(&ui);
                ui.set_domain_message(message.into());
            }
        }
    });

    let hub_for_timer = hub.clone();
    let clear_all = Rc::new({
        let ui = ui.as_weak();
        let store = store.clone();
        let all_rows = all_rows.clone();
        let selected_id = selected_id.clone();
        let show_detail = show_detail.clone();
        let domains = domains.clone();
        move || {
            store.borrow_mut().clear();
            hub.traffic().clear();
            domains.recount(&store.borrow());
            domains.rebuild();
            all_rows.set_vec(Vec::new());
            selected_id.set(None);
            show_detail(None);
            if let Some(ui) = ui.upgrade() {
                ui.set_total_count(0);
            }
        }
    });

    // Drain proxy events in batches so heavy traffic doesn't redraw per request.
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, UI_REFRESH, {
        let ui = ui.as_weak();
        let store = store.clone();
        let all_rows = all_rows.clone();
        let selected_id = selected_id.clone();
        let show_detail = show_detail.clone();
        let paused = paused.clone();
        let apply_filter = apply_filter.clone();
        let clear_all = clear_all.clone();
        let rules = rules.clone();
        let domains = domains.clone();
        let domains_changed = domains_changed.clone();
        move || {
            // Recording can be switched by MCP too.
            if let Some(ui) = ui.upgrade() {
                let on = hub_for_timer.recording();
                if ui.get_recording() != on {
                    ui.set_recording(on);
                }
            }
            // Requests from the MCP server, done here so the window has one writer.
            while let Ok(command) = commands.try_recv() {
                let Some(ui) = ui.upgrade() else { break };
                match command {
                    UiCommand::Clear(done) => {
                        clear_all();
                        let _ = done.send(());
                    }
                    UiCommand::SetProxyRunning(on, done) => {
                        let error = ui.invoke_set_proxy_running(on);
                        let _ = done.send(if error.is_empty() {
                            Ok(hub_for_timer.status().listen)
                        } else {
                            Err(error.to_string())
                        });
                    }
                    UiCommand::SetFilter(text, done) => {
                        ui.set_filter_text(text.as_str().into());
                        apply_filter(&text);
                        let _ = done.send(());
                    }
                    UiCommand::EditRules(edit, done) => {
                        let mut result = None;
                        rules.update(&ui, |r| result = Some(edit(r)));
                        if matches!(result, Some(Ok(_))) {
                            ui.set_rules_message(
                                "Rules changed by your AI assistant (MCP).".into(),
                            );
                        }
                        let _ = done.send(result.unwrap_or_else(|| Err("not run".into())));
                    }
                    UiCommand::EditDomains(edit, done) => {
                        let result = domains.edit(edit);
                        if result.is_ok() {
                            domains_changed(
                                "Pins or HTTPS decryption changed by your AI assistant (MCP).",
                            );
                        }
                        let _ = done.send(result);
                    }
                }
            }
            let mut selected_changed = false;
            let mut any = false;
            let mut paused_changed = false;
            let front_before = paused.front_id();
            let mut new_host = false;
            let mut store_ref = store.borrow_mut();
            while let Ok(event) = rx.try_recv() {
                any = true;
                paused_changed |= paused.on_event(&event);
                let id = event.id();
                match store_ref.apply(event) {
                    Some(Change::Added(i)) => {
                        let r = &store_ref.entries()[i].request;
                        new_host |= domains.on_request(&r.host, &r.path);
                        all_rows.push(store_ref.row(i));
                    }
                    Some(Change::Updated(i)) => all_rows.set_row_data(i, store_ref.row(i)),
                    None => {}
                }
                selected_changed |= selected_id.get() == Some(id);
            }
            let total = store_ref.len();
            drop(store_ref);
            if any {
                if new_host {
                    domains.rebuild();
                } else {
                    domains.refresh_counts();
                }
            }
            if any && let Some(ui) = ui.upgrade() {
                ui.set_total_count(i32::try_from(total).unwrap_or(i32::MAX));
                if paused_changed {
                    let front = paused.front_id();
                    if front != front_before {
                        // A different message is now first; replace the editor contents.
                        paused.show(&ui);
                        if front_before.is_none() && front.is_some() {
                            ui.set_panel(PANEL_PAUSED);
                        }
                    } else {
                        // Keep what the user is typing; only the count changed.
                        ui.set_paused_count(i32::try_from(paused.len()).unwrap_or(i32::MAX));
                    }
                    if front.is_none() && ui.get_panel() == PANEL_PAUSED {
                        ui.set_panel(0);
                    }
                }
            }
            if selected_changed {
                show_detail(selected_id.get());
            }
        }
    });
    // The timer stops when dropped; keep it alive as long as the window.
    std::mem::forget(timer);

    ui.on_row_selected({
        let visible = visible.clone();
        let selected_id = selected_id.clone();
        let show_detail = show_detail.clone();
        let ui = ui.as_weak();
        move |i| {
            let id = usize::try_from(i)
                .ok()
                .and_then(|i| visible.row_data(i))
                .and_then(|row| u64::try_from(row.id).ok());
            selected_id.set(id);
            if let Some(ui) = ui.upgrade() {
                ui.set_panel(0);
            }
            show_detail(id);
        }
    });

    ui.on_add_breakpoint({
        let ui = ui.as_weak();
        let store = store.clone();
        let selected_id = selected_id.clone();
        let rules = rules.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let url = selected_id
                .get()
                .and_then(|id| store.borrow().url_by_id(id));
            if let Some(url) = url {
                rules.add_breakpoint_for(&ui, &url);
            }
        }
    });

    ui.on_map_local({
        let ui = ui.as_weak();
        let store = store.clone();
        let selected_id = selected_id.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let Some(id) = selected_id.get() else { return };
            let copy = store.borrow().response_copy(id);
            rules.map_local_from(&ui, id, copy);
        }
    });

    ui.on_domain_clicked({
        let domains = domains.clone();
        let refilter = refilter.clone();
        move |i| {
            let row = usize::try_from(i)
                .ok()
                .and_then(|i| domains.model.row_data(i));
            if let Some(scope) = row.as_ref().and_then(domains::scope_of)
                && scope != domains.scope()
            {
                domains.set_scope(scope);
                refilter();
            }
        }
    });

    let edit_domains = Rc::new({
        let domains = domains.clone();
        let domains_changed = domains_changed.clone();
        let ui = ui.as_weak();
        move |f: &dyn Fn(&mut Vec<String>, &mut interceptly_core::Decryption) -> String| {
            match domains.edit(|p, d| Ok(serde_json::Value::String(f(p, d)))) {
                Ok(v) => domains_changed(v.as_str().unwrap_or_default()),
                Err(e) => {
                    if let Some(ui) = ui.upgrade() {
                        ui.set_domain_message(e.into());
                    }
                }
            }
        }
    });

    ui.on_domain_pin_toggled({
        let domains = domains.clone();
        let edit_domains = edit_domains.clone();
        move |i| {
            let Some(row) = usize::try_from(i)
                .ok()
                .and_then(|i| domains.model.row_data(i))
            else {
                return;
            };
            if row.kind >= domains::ROW_PIN {
                let pin = row.label.to_string();
                edit_domains(&|p, _| domains_view::toggle_pin(p, &pin));
            }
        }
    });

    ui.on_domain_decrypt_toggled({
        let domains = domains.clone();
        let edit_domains = edit_domains.clone();
        move |i| {
            let Some(row) = usize::try_from(i)
                .ok()
                .and_then(|i| domains.model.row_data(i))
            else {
                return;
            };
            if row.kind >= domains::ROW_PIN {
                let host = row.label.split('/').next().unwrap_or_default().to_owned();
                edit_domains(&|_, d| domains_view::toggle_decrypt(d, &host));
            }
        }
    });

    ui.on_decrypt_only_toggled({
        let edit_domains = edit_domains.clone();
        move |on| {
            edit_domains(&|_, d| {
                d.only_listed = on;
                if on {
                    "Only domains with TLS switched on are decrypted now. Reconnect the app for it to take effect.".into()
                } else {
                    "Every HTTPS domain is decrypted again. Reconnect the app for it to take effect.".into()
                }
            });
        }
    });

    ui.on_pin_selected({
        let store = store.clone();
        let selected_id = selected_id.clone();
        move |api| {
            let Some(id) = selected_id.get() else { return };
            let pin = {
                let store = store.borrow();
                let Some(e) = store.entry(id) else { return };
                let text = if api {
                    format!("{}{}", e.request.host, e.request.path)
                } else {
                    e.request.host.clone()
                };
                domains::normalize_pin(&text)
            };
            if let Some(pin) = pin {
                edit_domains(&|p, _| {
                    if p.contains(&pin) {
                        format!("{pin} is already pinned.")
                    } else {
                        p.push(pin.clone());
                        format!("Pinned {pin}. Choose it in the sidebar to see only its requests.")
                    }
                });
            }
        }
    });

    ui.on_filter_edited(move |text| apply_filter(&text));
    ui.on_clear_requested(move || clear_all());
}

/// Opens a fixed https URL in the default browser.
fn open_in_browser(url: &str) {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg(url).spawn();
    // rundll32 takes the URL as one argument, with no shell to interpret it.
    #[cfg(windows)]
    let result = Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(not(any(target_os = "macos", windows)))]
    let result = Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = result {
        tracing::warn!("could not open {url}: {e}");
    }
}
