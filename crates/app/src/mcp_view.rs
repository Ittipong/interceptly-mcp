//! The MCP panel: start/stop the server for AI assistants and copy their setup.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, RwLock};

use slint::ComponentHandle;

use crate::AppWindow;
use crate::hub::Hub;
use crate::mcp::{self, Running, Settings, Token};

pub struct McpControl {
    runtime: tokio::runtime::Handle,
    hub: Arc<Hub>,
    dir: PathBuf,
    token: Token,
    settings: RefCell<Settings>,
    running: RefCell<Option<Running>>,
}

impl McpControl {
    pub fn new(
        runtime: tokio::runtime::Handle,
        hub: Arc<Hub>,
        dir: PathBuf,
    ) -> std::io::Result<Self> {
        let settings = Settings::load(&dir);
        hub.redactor.set_on(!settings.show_secrets);
        hub.commands_allowed.store(
            settings.allow_commands,
            std::sync::atomic::Ordering::Relaxed,
        );
        // The key file is only made once someone turns the key on.
        let token = if settings.require_key {
            Some(mcp::load_or_create_token(&dir)?)
        } else {
            None
        };
        Ok(Self {
            runtime,
            hub,
            settings: RefCell::new(settings),
            dir,
            token: Arc::new(RwLock::new(token)),
            running: RefCell::default(),
        })
    }

    fn start(&self) -> Result<(), String> {
        if self.running.borrow().is_some() {
            return Ok(());
        }
        let port = self.settings.borrow().port;
        let running = self
            .runtime
            .block_on(mcp::start(port, self.hub.clone(), self.token.clone()))
            .map_err(|e| format!("Could not start the MCP server on port {port}: {e}"))?;
        *self.running.borrow_mut() = Some(running);
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(r) = self.running.borrow_mut().take() {
            r.stop();
        }
    }

    /// The address assistants use: the running one, or the one it will start on.
    fn url(&self) -> String {
        match &*self.running.borrow() {
            Some(r) => r.url(),
            None => {
                mcp::url_for((std::net::Ipv4Addr::LOCALHOST, self.settings.borrow().port).into())
            }
        }
    }

    fn show(&self, ui: &AppWindow) {
        let running = self.running.borrow().is_some();
        ui.set_mcp_running(running);
        ui.set_mcp_url(self.url().into());
        ui.set_mcp_autostart(self.settings.borrow().autostart);
        ui.set_mcp_require_key(self.settings.borrow().require_key);
        ui.set_mcp_show_secrets(self.settings.borrow().show_secrets);
        ui.set_mcp_allow_commands(self.settings.borrow().allow_commands);
        let token = self.token.read().unwrap_or_else(|e| e.into_inner()).clone();
        let (hint, snippet) =
            mcp::client_config(ui.get_mcp_client(), &self.url(), token.as_deref());
        ui.set_mcp_hint(hint.into());
        ui.set_mcp_snippet(snippet.into());
    }

    fn save_settings(&self, ui: &AppWindow) {
        if let Err(e) = self.settings.borrow().save(&self.dir) {
            ui.set_mcp_message(format!("Could not save the setting: {e}").into());
        }
    }
}

pub fn wire(ui: &AppWindow, control: Rc<McpControl>) {
    if control.settings.borrow().autostart
        && let Err(e) = control.start()
    {
        ui.set_mcp_message(e.into());
    }
    control.show(ui);

    let weak = ui.as_weak();
    let with = move |f: &dyn Fn(&AppWindow)| {
        if let Some(ui) = weak.upgrade() {
            f(&ui);
        }
    };

    ui.on_mcp_start_stop({
        let (control, with) = (control.clone(), with.clone());
        move || {
            with(&|ui| {
                ui.set_mcp_message("".into());
                if control.running.borrow().is_some() {
                    control.stop();
                } else if let Err(e) = control.start() {
                    ui.set_mcp_message(e.into());
                }
                control.show(ui);
            });
        }
    });

    ui.on_mcp_autostart_toggled({
        let (control, with) = (control.clone(), with.clone());
        move |on| {
            with(&|ui| {
                control.settings.borrow_mut().autostart = on;
                control.save_settings(ui);
            });
        }
    });

    ui.on_mcp_allow_commands_toggled({
        let (control, with) = (control.clone(), with.clone());
        move |on| {
            with(&|ui| {
                control.settings.borrow_mut().allow_commands = on;
                control
                    .hub
                    .commands_allowed
                    .store(on, std::sync::atomic::Ordering::Relaxed);
                control.save_settings(ui);
            });
        }
    });

    ui.on_mcp_show_secrets_toggled({
        let (control, with) = (control.clone(), with.clone());
        move |on| {
            with(&|ui| {
                control.settings.borrow_mut().show_secrets = on;
                control.hub.redactor.set_on(!on);
                control.save_settings(ui);
            });
        }
    });

    ui.on_mcp_require_key_toggled({
        let (control, with) = (control.clone(), with.clone());
        move |on| {
            with(&|ui| {
                let token = if on {
                    match mcp::load_or_create_token(&control.dir) {
                        Ok(t) => Some(t),
                        Err(e) => {
                            ui.set_mcp_message(format!("Could not make a key: {e}").into());
                            control.show(ui);
                            return;
                        }
                    }
                } else {
                    None
                };
                *control.token.write().unwrap_or_else(|e| e.into_inner()) = token;
                control.settings.borrow_mut().require_key = on;
                control.save_settings(ui);
                ui.set_mcp_message(
                    if on {
                        "Access key on. Assistants set up before must be set up again with the configuration below."
                    } else {
                        "Access key off. Any app on this computer can connect; web pages still cannot."
                    }
                    .into(),
                );
                control.show(ui);
            });
        }
    });

    ui.on_mcp_client_chosen({
        let (control, with) = (control.clone(), with.clone());
        move |i| {
            with(&|ui| {
                ui.set_mcp_client(i);
                ui.set_mcp_message("".into());
                control.show(ui);
            });
        }
    });

    ui.on_mcp_copy({
        let with = with.clone();
        move || {
            with(&|ui| {
                let text = ui.get_mcp_snippet().to_string();
                let result = arboard::Clipboard::new().and_then(|mut c| c.set_text(text));
                ui.set_mcp_message(
                    match result {
                        Ok(()) => "Copied. Paste it where the steps above say.".to_owned(),
                        Err(e) => {
                            format!("Could not copy ({e}). Select the text and copy it instead.")
                        }
                    }
                    .into(),
                );
            });
        }
    });

    ui.on_mcp_new_key(move || {
        with(&|ui| {
            match mcp::new_token(&control.dir) {
                Ok(t) => {
                    *control.token.write().unwrap_or_else(|e| e.into_inner()) = Some(t);
                    ui.set_mcp_message(
                        "New key made. Assistants set up before must be set up again with the new configuration.".into(),
                    );
                }
                Err(e) => ui.set_mcp_message(format!("Could not make a new key: {e}").into()),
            }
            control.show(ui);
        });
    });
}
