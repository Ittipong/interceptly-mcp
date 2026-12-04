//! The Paused panel: messages held at a breakpoint, first come first served.
//! The user edits the oldest one and sends it on, or aborts it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use interceptly_core::{Breakpoints, Bytes, Decision, EditableMessage, Paused, ProxyEvent, Stage};
use slint::ComponentHandle;

use crate::AppWindow;
use crate::rules_file::{headers_to_text, text_to_headers};

pub const PANEL_PAUSED: i32 = 3;

pub struct PausedQueue {
    items: RefCell<VecDeque<Paused>>,
    breakpoints: Breakpoints,
}

/// What the user typed into the editor.
pub struct Edits<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub status: &'a str,
    pub headers: &'a str,
    pub body: &'a str,
}

impl PausedQueue {
    pub fn new(breakpoints: Breakpoints) -> Self {
        Self {
            items: RefCell::default(),
            breakpoints,
        }
    }

    /// Tracks pauses from the event stream. True if the queue changed.
    pub fn on_event(&self, event: &ProxyEvent) -> bool {
        let mut items = self.items.borrow_mut();
        match event {
            ProxyEvent::Paused(p) => {
                items.push_back(p.clone());
                true
            }
            // Resolved here, or the client went away and the proxy moved on.
            ProxyEvent::Resumed { pause_id, .. } => {
                let before = items.len();
                items.retain(|p| p.pause_id != *pause_id);
                items.len() != before
            }
            _ => false,
        }
    }

    /// The message in the editor; it changes only when that one is resolved.
    pub fn front_id(&self) -> Option<u64> {
        self.items.borrow().front().map(|p| p.pause_id)
    }

    pub fn len(&self) -> usize {
        self.items.borrow().len()
    }

    /// Sends the oldest message on with the user's edits. Unchanged fields keep the
    /// original bytes (a binary body is never round-tripped through text).
    pub fn continue_front(&self, edits: &Edits) -> Result<(), String> {
        let Some(front) = self.items.borrow().front().cloned() else {
            return Ok(());
        };
        let message = apply_edits(&front.message, front.stage, edits)?;
        let decision = if message == front.message {
            Decision::ContinueUnchanged
        } else {
            Decision::Continue(message)
        };
        self.resolve_front(front.pause_id, decision);
        Ok(())
    }

    pub fn abort_front(&self) {
        let front = self.items.borrow().front().map(|p| p.pause_id);
        if let Some(id) = front {
            self.resolve_front(id, Decision::Abort);
        }
    }

    pub fn continue_all(&self) {
        self.breakpoints.release_all();
        self.items.borrow_mut().clear();
    }

    fn resolve_front(&self, pause_id: u64, decision: Decision) {
        // False if the client already gave up; either way it is no longer waiting.
        let _ = self.breakpoints.resolve(pause_id, decision);
        self.items.borrow_mut().retain(|p| p.pause_id != pause_id);
    }

    /// Shows the oldest paused message in the editor.
    pub fn show(&self, ui: &AppWindow) {
        let items = self.items.borrow();
        ui.set_paused_count(i32::try_from(items.len()).unwrap_or(i32::MAX));
        ui.set_paused_error("".into());
        let Some(p) = items.front() else { return };
        let m = &p.message;
        let is_response = p.stage == Stage::Response;
        ui.set_paused_is_response(is_response);
        ui.set_paused_title(
            format!(
                "#{} paused before the {} {}",
                p.id,
                if is_response {
                    "response goes to the app"
                } else {
                    "request goes to the server"
                },
                if items.len() > 1 {
                    format!("({} more waiting)", items.len() - 1)
                } else {
                    String::new()
                }
            )
            .trim_end()
            .into(),
        );
        ui.set_paused_method(m.method.as_str().into());
        ui.set_paused_url(m.url.as_str().into());
        ui.set_paused_status(
            if is_response {
                m.status.to_string()
            } else {
                String::new()
            }
            .into(),
        );
        ui.set_paused_headers(headers_to_text(&m.headers).into());
        match std::str::from_utf8(&m.body) {
            Ok(text) => {
                ui.set_paused_body_editable(true);
                ui.set_paused_body(text.into());
            }
            Err(_) => {
                ui.set_paused_body_editable(false);
                ui.set_paused_body(format!("{} bytes of binary data", m.body.len()).into());
            }
        }
    }
}

/// The message to send: the original with the user's edits applied.
pub fn apply_edits(
    original: &EditableMessage,
    stage: Stage,
    e: &Edits,
) -> Result<EditableMessage, String> {
    let mut m = original.clone();
    m.headers = text_to_headers(e.headers)?;
    match stage {
        Stage::Request => {
            let method = e.method.trim();
            if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphabetic()) {
                return Err("The method must be letters only, like GET or POST.".into());
            }
            m.method = method.to_ascii_uppercase();
            let url = e.url.trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("The URL must start with http:// or https://".into());
            }
            m.url = url.to_owned();
        }
        Stage::Response => {
            m.status = e
                .status
                .trim()
                .parse()
                .ok()
                .filter(|s| (100..=999).contains(s))
                .ok_or("The status must be a number from 100 to 999.")?;
        }
    }
    if std::str::from_utf8(&original.body).is_ok()
        && e.body != std::str::from_utf8(&original.body).unwrap_or_default()
    {
        m.body = Bytes::from(e.body.to_owned());
    }
    Ok(m)
}

pub fn wire(ui: &AppWindow, queue: Rc<PausedQueue>) {
    ui.on_paused_continue({
        let ui = ui.as_weak();
        let queue = queue.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let (method, url, status, headers, body) = (
                ui.get_paused_method(),
                ui.get_paused_url(),
                ui.get_paused_status(),
                ui.get_paused_headers(),
                ui.get_paused_body(),
            );
            let edits = Edits {
                method: &method,
                url: &url,
                status: &status,
                headers: &headers,
                body: &body,
            };
            match queue.continue_front(&edits) {
                Ok(()) => after_resolve(&ui, &queue),
                Err(e) => ui.set_paused_error(e.into()),
            }
        }
    });
    ui.on_paused_abort({
        let ui = ui.as_weak();
        let queue = queue.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            queue.abort_front();
            after_resolve(&ui, &queue);
        }
    });
    ui.on_paused_continue_all({
        let ui = ui.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            queue.continue_all();
            after_resolve(&ui, &queue);
        }
    });
}

/// Shows the next message, or goes back to the request details when none is left.
fn after_resolve(ui: &AppWindow, queue: &PausedQueue) {
    queue.show(ui);
    if queue.len() == 0 && ui.get_panel() == PANEL_PAUSED {
        ui.set_panel(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(body: &[u8]) -> EditableMessage {
        EditableMessage {
            method: "GET".into(),
            url: "https://a.com/x".into(),
            status: 200,
            headers: vec![("accept".into(), "*/*".into())],
            body: Bytes::copy_from_slice(body),
        }
    }

    fn edits<'a>(m: &'a EditableMessage, headers: &'a str, body: &'a str) -> Edits<'a> {
        Edits {
            method: &m.method,
            url: &m.url,
            status: "200",
            headers,
            body,
        }
    }

    #[test]
    fn untouched_editor_gives_back_the_original() {
        let m = msg(b"hello");
        for stage in [Stage::Request, Stage::Response] {
            assert_eq!(
                apply_edits(&m, stage, &edits(&m, "accept: */*", "hello")).unwrap(),
                m
            );
        }
    }

    #[test]
    fn edits_are_applied_and_validated() {
        let m = msg(b"hello");
        let mut e = edits(&m, "accept: */*\nx-new: 1", "bye");
        e.method = "post";
        let out = apply_edits(&m, Stage::Request, &e).unwrap();
        assert_eq!(out.method, "POST");
        assert_eq!(&out.body[..], b"bye");
        assert_eq!(out.headers.len(), 2);

        e.url = "a.com/x";
        assert!(
            apply_edits(&m, Stage::Request, &e)
                .unwrap_err()
                .contains("http://")
        );
        let mut e = edits(&m, "", "hello");
        e.status = "abc";
        assert!(
            apply_edits(&m, Stage::Response, &e)
                .unwrap_err()
                .contains("status")
        );
        e.status = "404";
        assert_eq!(apply_edits(&m, Stage::Response, &e).unwrap().status, 404);
    }

    #[test]
    fn binary_body_is_kept_byte_for_byte() {
        let m = msg(&[0xff, 0x00, 0x89]);
        let out = apply_edits(
            &m,
            Stage::Response,
            &edits(&m, "accept: */*", "3 bytes of binary data"),
        )
        .unwrap();
        assert_eq!(out.body, m.body);
    }

    #[test]
    fn queue_follows_pause_and_resume_events() {
        let q = PausedQueue::new(Breakpoints::new());
        let p = Paused {
            pause_id: 7,
            id: 1,
            stage: Stage::Request,
            message: msg(b""),
        };
        assert!(q.on_event(&ProxyEvent::Paused(p)));
        assert_eq!(q.len(), 1);
        assert!(!q.on_event(&ProxyEvent::Resumed {
            id: 1,
            pause_id: 99
        }));
        assert!(q.on_event(&ProxyEvent::Resumed { id: 1, pause_id: 7 }));
        assert_eq!(q.len(), 0);
    }
}
