//! The Rules panel: Map Local and Breakpoint rules, saved to `rules.json` on
//! every change and shared live with the running proxy.

use std::path::PathBuf;
use std::rc::Rc;

use proxy_core::{BreakpointRule, MapLocalRule, Rules, SharedRules};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::store::ResponseCopy;
use crate::{AppWindow, BreakRuleRow, MapRuleRow, rules_file};

pub const PANEL_RULES: i32 = 2;

pub struct RulesState {
    pub shared: SharedRules,
    pub dir: PathBuf,
    map_rows: Rc<VecModel<MapRuleRow>>,
    break_rows: Rc<VecModel<BreakRuleRow>>,
}

impl RulesState {
    pub fn new(shared: SharedRules, dir: PathBuf) -> Self {
        Self {
            shared,
            dir,
            map_rows: Rc::default(),
            break_rows: Rc::default(),
        }
    }

    /// Changes the rules, saves them and refreshes the panel.
    pub fn update(&self, ui: &AppWindow, change: impl FnOnce(&mut Rules)) {
        let snapshot = {
            let mut rules = self.shared.write().unwrap_or_else(|e| e.into_inner());
            change(&mut rules);
            rules.clone()
        };
        if let Err(e) = rules_file::save(&self.dir, &snapshot) {
            ui.set_rules_message(format!("Could not save the rules: {e}").into());
        }
        self.show(&snapshot);
    }

    /// Puts the rules into the panel's lists (rebuilds every row).
    fn show(&self, rules: &Rules) {
        self.map_rows
            .set_vec(rules.map_local.iter().map(map_row).collect::<Vec<_>>());
        self.break_rows
            .set_vec(rules.breakpoints.iter().map(break_row).collect::<Vec<_>>());
    }

    fn snapshot(&self) -> Rules {
        self.shared
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Adds a breakpoint (both stages) for this request's endpoint.
    pub fn add_breakpoint_for(&self, ui: &AppWindow, url: &str) {
        let pattern = rules_file::pattern_for_url(url);
        self.update(ui, |r| {
            if !r.breakpoints.iter().any(|b| b.pattern == pattern) {
                r.breakpoints.push(BreakpointRule {
                    enabled: true,
                    pattern: pattern.clone(),
                    request: true,
                    response: true,
                });
            }
        });
        ui.set_rules_message(
            format!("Breakpoint added for {pattern}. The next matching request will pause.").into(),
        );
        ui.set_panel(PANEL_RULES);
    }

    /// Saves the response to a file and adds a Map Local rule that answers with it.
    pub fn map_local_from(&self, ui: &AppWindow, id: u64, copy: Result<ResponseCopy, String>) {
        let copy = match copy {
            Ok(c) => c,
            Err(e) => {
                ui.set_rules_message(format!("Map Local: {e}").into());
                ui.set_panel(PANEL_RULES);
                return;
            }
        };
        let maps = self.dir.join("maps");
        let file = rules_file::map_file_path(&maps, &copy.host, id, copy.content_type.as_deref());
        if let Err(e) =
            std::fs::create_dir_all(&maps).and_then(|()| std::fs::write(&file, &copy.body))
        {
            ui.set_rules_message(format!("Could not save {}: {e}", file.display()).into());
            ui.set_panel(PANEL_RULES);
            return;
        }
        let pattern = rules_file::pattern_for_url(&copy.url);
        self.update(ui, |r| {
            r.map_local.push(MapLocalRule {
                enabled: true,
                pattern: pattern.clone(),
                file: file.clone(),
                status: copy.status,
            });
        });
        ui.set_rules_message(
            format!(
                "Saved the response to {}. Edit that file to change what apps get for {pattern}.",
                file.display()
            )
            .into(),
        );
        ui.set_panel(PANEL_RULES);
    }
}

fn map_row(r: &MapLocalRule) -> MapRuleRow {
    MapRuleRow {
        enabled: r.enabled,
        pattern: r.pattern.as_str().into(),
        file: r.file.display().to_string().into(),
        status: r.status.to_string().into(),
    }
}

fn break_row(r: &BreakpointRule) -> BreakRuleRow {
    BreakRuleRow {
        enabled: r.enabled,
        pattern: r.pattern.as_str().into(),
        request: r.request,
        response: r.response,
    }
}

fn parse_status(text: &SharedString, fallback: u16) -> u16 {
    text.trim()
        .parse()
        .ok()
        .filter(|s| (100..=999).contains(s))
        .unwrap_or(fallback)
}

pub fn wire(ui: &AppWindow, state: Rc<RulesState>) {
    ui.set_map_rules(ModelRc::from(state.map_rows.clone()));
    ui.set_break_rules(ModelRc::from(state.break_rows.clone()));
    state.show(&state.snapshot());

    ui.on_choose_file(|| {
        rfd::FileDialog::new()
            .set_title("File to answer with")
            .pick_file()
            .map(|p| p.display().to_string().into())
            .unwrap_or_default()
    });

    let weak = ui.as_weak();
    let with = move |f: &dyn Fn(&AppWindow)| {
        if let Some(ui) = weak.upgrade() {
            f(&ui);
        }
    };

    ui.on_map_rule_added({
        let (state, with) = (state.clone(), with.clone());
        move |pattern, file, status| {
            with(&|ui| {
                let rule = MapLocalRule {
                    enabled: true,
                    pattern: pattern.trim().to_owned(),
                    file: PathBuf::from(file.trim()),
                    status: parse_status(&status, 200),
                };
                ui.set_rules_message("".into());
                state.update(ui, |r| r.map_local.push(rule.clone()));
            });
        }
    });

    // Editing a text field must not rebuild the list (that would reset the cursor),
    // so these update just the one row, then save.
    ui.on_map_rule_changed({
        let state = state.clone();
        move |i, enabled, pattern, status| {
            let Ok(i) = usize::try_from(i) else { return };
            let snapshot = {
                let mut rules = state.shared.write().unwrap_or_else(|e| e.into_inner());
                let Some(rule) = rules.map_local.get_mut(i) else {
                    return;
                };
                rule.enabled = enabled;
                rule.pattern = pattern.trim().to_owned();
                rule.status = parse_status(&status, rule.status);
                state.map_rows.set_row_data(i, map_row(rule));
                rules.clone()
            };
            let _ = rules_file::save(&state.dir, &snapshot);
        }
    });

    ui.on_map_rule_removed({
        let (state, with) = (state.clone(), with.clone());
        move |i| {
            with(&|ui| {
                state.update(ui, |r| {
                    if let Ok(i) = usize::try_from(i)
                        && i < r.map_local.len()
                    {
                        r.map_local.remove(i);
                    }
                });
            });
        }
    });

    ui.on_break_rule_added({
        let (state, with) = (state.clone(), with.clone());
        move |pattern, request, response| {
            with(&|ui| {
                ui.set_rules_message("".into());
                state.update(ui, |r| {
                    r.breakpoints.push(BreakpointRule {
                        enabled: true,
                        pattern: pattern.trim().to_owned(),
                        request,
                        response,
                    });
                });
            });
        }
    });

    ui.on_break_rule_changed({
        let state = state.clone();
        move |i, enabled, pattern, request, response| {
            let Ok(i) = usize::try_from(i) else { return };
            let snapshot = {
                let mut rules = state.shared.write().unwrap_or_else(|e| e.into_inner());
                let Some(rule) = rules.breakpoints.get_mut(i) else {
                    return;
                };
                *rule = BreakpointRule {
                    enabled,
                    pattern: pattern.trim().to_owned(),
                    request,
                    response,
                };
                state.break_rows.set_row_data(i, break_row(rule));
                rules.clone()
            };
            let _ = rules_file::save(&state.dir, &snapshot);
        }
    });

    ui.on_break_rule_removed({
        move |i| {
            with(&|ui| {
                state.update(ui, |r| {
                    if let Ok(i) = usize::try_from(i)
                        && i < r.breakpoints.len()
                    {
                        r.breakpoints.remove(i);
                    }
                });
            });
        }
    });
}
