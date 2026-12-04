//! The domain sidebar: pins, per-host counts, the list scope, and HTTPS
//! decryption choices. Lives on the UI thread; MCP edits arrive as commands.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use interceptly_core::{Decryption, SharedDecryption};
use serde_json::Value;
use slint::{Model, VecModel};

use crate::domains::{self, Counts, Scope, SharedPins};
use crate::store::Store;
use crate::{AppWindow, DomainRow, RequestRow};

pub struct Domains {
    pub pins: SharedPins,
    pub decryption: SharedDecryption,
    dir: PathBuf,
    scope: RefCell<Scope>,
    counts: RefCell<Counts>,
    pub model: Rc<VecModel<DomainRow>>,
}

impl Domains {
    pub fn new(pins: SharedPins, decryption: SharedDecryption, dir: PathBuf) -> Self {
        let d = Self {
            pins,
            decryption,
            dir,
            scope: RefCell::default(),
            counts: RefCell::default(),
            model: Rc::new(VecModel::default()),
        };
        d.rebuild();
        d
    }

    fn pins(&self) -> Vec<String> {
        self.pins.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn decryption(&self) -> Decryption {
        self.decryption
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Whether a list row is in the chosen scope.
    pub fn shows(&self, row: &RequestRow) -> bool {
        let scope = self.scope.borrow();
        *scope == Scope::All
            || scope.matches(
                &self.pins.read().unwrap_or_else(|e| e.into_inner()),
                &row.host,
                &row.path,
            )
    }

    /// Counts a new request. True if the sidebar must be rebuilt (a new host).
    pub fn on_request(&self, host: &str, path: &str) -> bool {
        let pins = self.pins.read().unwrap_or_else(|e| e.into_inner());
        self.counts.borrow_mut().add(&pins, host, path)
    }

    pub fn recount(&self, store: &Store) {
        let pins = self.pins();
        *self.counts.borrow_mut() = Counts::recount(
            &pins,
            store
                .entries()
                .iter()
                .map(|e| (e.request.host.as_str(), e.request.path.as_str())),
        );
    }

    pub fn rebuild(&self) {
        let rows = domains::sidebar_rows(
            &self.pins(),
            &self.counts.borrow(),
            &self.decryption(),
            &self.scope.borrow(),
        );
        self.model.set_vec(rows);
    }

    /// Updates counts without moving rows (rebuilding under the cursor would
    /// make a click land on the wrong host).
    pub fn refresh_counts(&self) {
        let fresh = domains::sidebar_rows(
            &self.pins(),
            &self.counts.borrow(),
            &self.decryption(),
            &self.scope.borrow(),
        );
        if fresh.len() != self.model.row_count() {
            self.model.set_vec(fresh);
            return;
        }
        for (i, row) in fresh.into_iter().enumerate() {
            if self.model.row_data(i).as_ref() != Some(&row) {
                self.model.set_row_data(i, row);
            }
        }
    }

    pub fn scope(&self) -> Scope {
        self.scope.borrow().clone()
    }

    pub fn set_scope(&self, scope: Scope) {
        *self.scope.borrow_mut() = scope;
        self.rebuild();
    }

    /// Changes pins and/or decryption, saves them, and keeps the scope valid.
    /// The caller recounts and refilters.
    pub fn edit(
        &self,
        f: impl FnOnce(&mut Vec<String>, &mut Decryption) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let result = {
            let mut pins = self.pins.write().unwrap_or_else(|e| e.into_inner());
            let mut decryption = self.decryption.write().unwrap_or_else(|e| e.into_inner());
            let mut new_pins = pins.clone();
            let mut new_decryption = decryption.clone();
            let value = f(&mut new_pins, &mut new_decryption)?;
            domains::save(&self.dir, &new_pins, &new_decryption)
                .map_err(|e| format!("Could not save the domain settings: {e}"))?;
            *pins = new_pins;
            *decryption = new_decryption;
            value
        };
        let pins = self.pins();
        let stale = match &*self.scope.borrow() {
            Scope::Pin(p) => !pins.contains(p),
            Scope::Pinned => pins.is_empty(),
            _ => false,
        };
        if stale {
            *self.scope.borrow_mut() = Scope::All;
        }
        Ok(result)
    }

    pub fn show_mode(&self, ui: &AppWindow) {
        ui.set_decrypt_only_listed(self.decryption().only_listed);
    }
}

/// Toggles a pin; returns a message for the user.
pub fn toggle_pin(pins: &mut Vec<String>, pin: &str) -> String {
    match pins.iter().position(|p| p == pin) {
        Some(i) => {
            pins.remove(i);
            format!("Unpinned {pin}.")
        }
        None => {
            pins.push(pin.to_owned());
            format!("Pinned {pin}.")
        }
    }
}

/// Turns decryption for a host on or off in the list; returns a message.
pub fn toggle_decrypt(d: &mut Decryption, host: &str) -> String {
    if d.entry_for(host).is_some() {
        // Remove whatever entry covers it (it may be a parent domain).
        let entry = d.entry_for(host).unwrap_or(host).to_owned();
        d.remove(&entry);
        format!("{entry} is no longer decrypted. Reconnect the app for it to take effect.")
    } else {
        d.add(host);
        format!("{host} is now decrypted. Reconnect the app for it to take effect.")
    }
}
