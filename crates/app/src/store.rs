//! Captured traffic as the UI sees it: one entry per request, in arrival order.
//! Kept free of Slint models so the logic can be unit-tested.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Duration;

use interceptly_core::{
    CapturedBody, CapturedRequest, CapturedResponse, Direction, Header, ProxyEvent, TUNNEL_NOTE,
    decode_content,
};
use slint::SharedString;

use crate::RequestRow;

/// Longest body text handed to the UI; a text widget slows down on huge strings.
const MAX_BODY_TEXT: usize = 256 * 1024;
const HEX_PREVIEW_BYTES: usize = 512;

pub enum Outcome {
    Pending,
    Done(CapturedResponse),
    Failed(String),
}

pub struct Entry {
    pub request: CapturedRequest,
    pub outcome: Outcome,
    pub request_body: Option<CapturedBody>,
    pub response_body: Option<CapturedBody>,
    /// Waiting at a breakpoint.
    pub paused: bool,
}

/// What "Map Local from this response" needs.
#[derive(Debug)]
pub struct ResponseCopy {
    pub url: String,
    pub host: String,
    pub status: u16,
    pub content_type: Option<String>,
    /// Decoded (decompressed) body.
    pub body: Vec<u8>,
}

/// What an event changed, by position in arrival order.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Added(usize),
    Updated(usize),
}

#[derive(Default)]
pub struct Store {
    entries: Vec<Entry>,
    by_id: HashMap<u64, usize>,
}

/// The text the detail panel shows for one entry.
pub struct Detail {
    pub title: String,
    pub summary: String,
    pub request_headers: String,
    pub response_headers: String,
    pub request_body: String,
    pub response_body: String,
}

impl Store {
    pub fn apply(&mut self, event: ProxyEvent) -> Option<Change> {
        match event {
            ProxyEvent::Request(request) => {
                let idx = self.entries.len();
                self.by_id.insert(request.id, idx);
                self.entries.push(Entry {
                    request,
                    outcome: Outcome::Pending,
                    request_body: None,
                    response_body: None,
                    paused: false,
                });
                Some(Change::Added(idx))
            }
            ProxyEvent::RequestUpdated(request) => {
                let idx = *self.by_id.get(&request.id)?;
                self.entries[idx].request = request;
                Some(Change::Updated(idx))
            }
            ProxyEvent::Paused(p) => {
                let idx = *self.by_id.get(&p.id)?;
                self.entries[idx].paused = true;
                Some(Change::Updated(idx))
            }
            ProxyEvent::Resumed { id, .. } => {
                let idx = *self.by_id.get(&id)?;
                self.entries[idx].paused = false;
                Some(Change::Updated(idx))
            }
            ProxyEvent::Response(response) => {
                let idx = *self.by_id.get(&response.id)?;
                self.entries[idx].outcome = Outcome::Done(response);
                Some(Change::Updated(idx))
            }
            ProxyEvent::Body(body) => {
                let idx = *self.by_id.get(&body.id)?;
                let entry = &mut self.entries[idx];
                match body.direction {
                    Direction::Request => entry.request_body = Some(body),
                    Direction::Response => entry.response_body = Some(body),
                }
                Some(Change::Updated(idx))
            }
            ProxyEvent::Failed { id, error } => {
                let idx = *self.by_id.get(&id)?;
                self.entries[idx].outcome = Outcome::Failed(error);
                Some(Change::Updated(idx))
            }
        }
    }

    /// Every entry, oldest first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, id: u64) -> Option<&Entry> {
        self.entries.get(*self.by_id.get(&id)?)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.by_id.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn row(&self, idx: usize) -> RequestRow {
        let entry = &self.entries[idx];
        let r = &entry.request;
        let (status, status_kind, duration, size) = match &entry.outcome {
            _ if entry.paused => ("PAUSE".to_owned(), 5, String::new(), String::new()),
            Outcome::Pending => ("…".to_owned(), 0, String::new(), String::new()),
            Outcome::Failed(_) => ("ERR".to_owned(), 4, String::new(), String::new()),
            Outcome::Done(res) => (
                res.status.to_string(),
                status_kind(res.status),
                format_duration(res.duration),
                entry
                    .response_body
                    .as_ref()
                    .map(|b| b.total_size)
                    .or(res.body_size)
                    .map(format_size)
                    .unwrap_or_else(|| "—".to_owned()),
            ),
        };
        let tag = match &entry.outcome {
            Outcome::Done(res) => match res.note.as_deref() {
                Some(n) if n.starts_with("Map Local") => "MAP",
                Some(n) if n.starts_with(TUNNEL_NOTE) => "TUN",
                Some(n) if n.starts_with("Delayed") => "SLOW",
                Some(_) => "EDIT",
                None => "",
            },
            _ => "",
        };
        RequestRow {
            id: i32::try_from(r.id).unwrap_or(i32::MAX),
            tag: tag.into(),
            method: r.method.as_str().into(),
            status: status.into(),
            status_kind,
            source: r.source.as_deref().unwrap_or_default().into(),
            host: r.host.as_str().into(),
            path: r.path.as_str().into(),
            duration: duration.into(),
            size: size.into(),
        }
    }

    pub fn detail_by_id(&self, id: u64) -> Option<Detail> {
        let entry = &self.entries[*self.by_id.get(&id)?];
        let r = &entry.request;
        let request_line = format!("{} {} {}", r.method, r.path, r.http_version);
        let request_headers = format!("{request_line}\n{}", format_headers(&r.headers));
        let (summary, response_headers, response_body) = match &entry.outcome {
            Outcome::Pending if entry.paused => (
                "Paused at a breakpoint".to_owned(),
                String::new(),
                String::new(),
            ),
            Outcome::Pending => (
                "Waiting for the response…".to_owned(),
                String::new(),
                String::new(),
            ),
            Outcome::Failed(e) => (format!("Failed: {e}"), String::new(), String::new()),
            Outcome::Done(res) => {
                let mut parts = vec![res.status.to_string(), format_duration(res.duration)];
                if let Some(size) = entry
                    .response_body
                    .as_ref()
                    .map(|b| b.total_size)
                    .or(res.body_size)
                {
                    parts.push(format_size(size));
                }
                if let Some(ct) = &res.content_type {
                    parts.push(ct.clone());
                }
                if let Some(note) = &res.note {
                    parts.push(note.clone());
                }
                let body = match &entry.response_body {
                    Some(b) => format_body(b, &res.headers),
                    None if res.body_size == Some(0) => "(empty body)".to_owned(),
                    None => "Receiving the body…".to_owned(),
                };
                (parts.join("  ·  "), format_headers(&res.headers), body)
            }
        };
        let request_body = match &entry.request_body {
            Some(b) => format_body(b, &r.headers),
            None => "(no body)".to_owned(),
        };
        Some(Detail {
            title: format!("{} {}", r.method, r.url),
            summary,
            request_headers,
            response_headers,
            request_body,
            response_body,
        })
    }

    /// The URL of a request, for making a rule from it.
    /// A connection passed through without decryption: nothing inside to edit.
    pub fn is_tunnel(&self, id: u64) -> bool {
        self.entry(id).is_some_and(|e| {
            matches!(&e.outcome, Outcome::Done(r) if r.note.as_deref().is_some_and(|n| n.starts_with(TUNNEL_NOTE)))
        })
    }

    pub fn url_by_id(&self, id: u64) -> Option<String> {
        Some(self.entries[*self.by_id.get(&id)?].request.url.clone())
    }

    /// The finished response of a request, decoded. `Err` explains why there is none.
    pub fn response_copy(&self, id: u64) -> Result<ResponseCopy, String> {
        let entry = &self.entries[*self.by_id.get(&id).ok_or("That request is gone.")?];
        let Outcome::Done(res) = &entry.outcome else {
            return Err("This request has no response to copy yet.".into());
        };
        let body = match &entry.response_body {
            None if res.body_size == Some(0) => Vec::new(),
            None => return Err("The response body has not arrived yet.".into()),
            Some(b) if b.truncated || !b.complete => {
                return Err(
                    "Only part of this response body was captured, so it can't be copied.".into(),
                );
            }
            Some(b) => decode_content(header(&res.headers, "content-encoding"), &b.data)?,
        };
        Ok(ResponseCopy {
            url: entry.request.url.clone(),
            host: entry.request.host.clone(),
            status: res.status,
            content_type: res.content_type.clone(),
            body,
        })
    }
}

/// Case-insensitive match on method, host or path. `filter` must already be lowercase.
pub fn row_matches(row: &RequestRow, filter: &str) -> bool {
    filter.is_empty()
        || [&row.method, &row.host, &row.path, &row.source]
            .iter()
            .any(|field: &&SharedString| field.to_lowercase().contains(filter))
}

pub fn header<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Readable text for a body: decompressed, JSON pretty-printed, text as-is,
/// anything else as a hex preview. Notes truncation and interrupted transfers.
pub fn format_body(body: &CapturedBody, headers: &[Header]) -> String {
    let mut notes = Vec::new();
    if body.truncated {
        notes.push(format!(
            "Showing the first {} of {}.",
            format_size(body.data.len() as u64),
            format_size(body.total_size)
        ));
    }
    if !body.complete {
        notes.push("The transfer stopped before the body ended.".to_owned());
    }

    let decoded = decode_content(header(headers, "content-encoding"), &body.data);
    let bytes = match &decoded {
        Ok(d) => d.as_slice(),
        Err(e) => {
            notes.push(format!("{e}; showing the raw bytes."));
            &body.data[..]
        }
    };
    let content_type = header(headers, "content-type")
        .unwrap_or_default()
        .to_ascii_lowercase();

    let mut text = if content_type.contains("json") || looks_like_json(bytes) {
        serde_json::from_slice::<serde_json::Value>(bytes)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        s.to_owned()
    } else {
        hex_preview(bytes, &content_type)
    };

    if text.len() > MAX_BODY_TEXT {
        let mut cut = MAX_BODY_TEXT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        notes.push(format!(
            "Display limited to the first {}.",
            format_size(MAX_BODY_TEXT as u64)
        ));
    }
    if notes.is_empty() {
        text
    } else {
        format!("[{}]\n\n{text}", notes.join(" "))
    }
}

fn looks_like_json(bytes: &[u8]) -> bool {
    matches!(
        bytes.iter().find(|b| !b.is_ascii_whitespace()),
        Some(b'{' | b'[')
    )
}

fn hex_preview(bytes: &[u8], content_type: &str) -> String {
    let kind = if content_type.is_empty() {
        "binary data"
    } else {
        content_type
    };
    let mut out = format!("{kind}, {}\n\n", format_size(bytes.len() as u64));
    for (i, chunk) in bytes.chunks(16).take(HEX_PREVIEW_BYTES / 16).enumerate() {
        let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
        let ascii: String = chunk
            .iter()
            .map(|&b| {
                if b.is_ascii_graphic() || b == b' ' {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        let _ = writeln!(out, "{:08x}  {:<47}  {ascii}", i * 16, hex.join(" "));
    }
    out
}

fn status_kind(status: u16) -> i32 {
    match status {
        200..=299 => 1,
        300..=399 => 2,
        400..=499 => 3,
        500..=599 => 4,
        _ => 0,
    }
}

fn format_headers(headers: &[Header]) -> String {
    headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_duration(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.2} s", d.as_secs_f64())
    }
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{:.1} MB", b / (KB * KB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use interceptly_core::Bytes;
    use std::io::Write;
    use std::time::SystemTime;

    fn request(id: u64, method: &str, host: &str, path: &str) -> ProxyEvent {
        ProxyEvent::Request(CapturedRequest {
            id,
            started_at: SystemTime::now(),
            client: "127.0.0.1:5000".parse().unwrap(),
            method: method.into(),
            url: format!("https://{host}{path}"),
            host: host.into(),
            path: path.into(),
            http_version: "HTTP/1.1".into(),
            headers: vec![("accept".into(), "*/*".into())],
            source: None,
        })
    }

    fn response_with(id: u64, status: u16, headers: Vec<Header>) -> ProxyEvent {
        ProxyEvent::Response(CapturedResponse {
            id,
            status,
            duration: Duration::from_millis(42),
            content_type: header(&headers, "content-type").map(str::to_owned),
            headers,
            body_size: Some(2048),
            note: None,
        })
    }

    fn response(id: u64, status: u16) -> ProxyEvent {
        response_with(
            id,
            status,
            vec![("content-type".into(), "application/json".into())],
        )
    }

    fn body(id: u64, direction: Direction, data: &[u8]) -> ProxyEvent {
        ProxyEvent::Body(CapturedBody {
            id,
            direction,
            data: Bytes::copy_from_slice(data),
            total_size: data.len() as u64,
            truncated: false,
            complete: true,
        })
    }

    #[test]
    fn request_then_response_updates_the_same_row() {
        let mut store = Store::default();
        assert_eq!(
            store.apply(request(1, "GET", "api.example.com", "/users")),
            Some(Change::Added(0))
        );
        assert_eq!(store.row(0).status, "…");
        assert_eq!(store.apply(response(1, 404)), Some(Change::Updated(0)));
        let row = store.row(0);
        assert_eq!(row.status, "404");
        assert_eq!(row.status_kind, 3);
        assert_eq!(row.duration, "42 ms");
        assert_eq!(row.size, "2.0 KB");
    }

    #[test]
    fn unknown_ids_are_ignored() {
        let mut store = Store::default();
        assert_eq!(store.apply(response(9, 200)), None);
        assert_eq!(store.apply(body(9, Direction::Response, b"x")), None);
        assert_eq!(store.len(), 0);
    }

    #[test]
    fn failure_marks_row_as_error() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "down.example", "/"));
        store.apply(ProxyEvent::Failed {
            id: 1,
            error: "connection refused".into(),
        });
        assert_eq!(store.row(0).status, "ERR");
        assert!(
            store
                .detail_by_id(1)
                .unwrap()
                .summary
                .contains("connection refused")
        );
    }

    #[test]
    fn detail_includes_request_line_and_both_header_sets() {
        let mut store = Store::default();
        store.apply(request(1, "POST", "api.example.com", "/login?x=1"));
        store.apply(response(1, 200));
        let d = store.detail_by_id(1).unwrap();
        assert_eq!(d.title, "POST https://api.example.com/login?x=1");
        assert!(
            d.request_headers
                .starts_with("POST /login?x=1 HTTP/1.1\naccept: */*")
        );
        assert_eq!(d.response_headers, "content-type: application/json");
        assert!(d.summary.starts_with("200  ·  42 ms"));
        assert_eq!(d.request_body, "(no body)");
        assert_eq!(d.response_body, "Receiving the body…");
    }

    #[test]
    fn json_body_is_pretty_printed_and_size_comes_from_the_body() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "api.example.com", "/me"));
        store.apply(response(1, 200));
        store.apply(body(
            1,
            Direction::Response,
            br#"{"name":"Mint","tags":[1,2]}"#,
        ));
        let d = store.detail_by_id(1).unwrap();
        assert_eq!(
            d.response_body,
            "{\n  \"name\": \"Mint\",\n  \"tags\": [\n    1,\n    2\n  ]\n}"
        );
        assert_eq!(store.row(0).size, "28 B");
    }

    #[test]
    fn gzip_body_is_decoded_before_display() {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(b"plain text reply").unwrap();
        let gz = enc.finish().unwrap();
        let headers = vec![
            ("content-type".into(), "text/plain".into()),
            ("content-encoding".into(), "gzip".into()),
        ];
        let mut store = Store::default();
        store.apply(request(1, "GET", "h", "/"));
        store.apply(response_with(1, 200, headers));
        store.apply(body(1, Direction::Response, &gz));
        assert_eq!(
            store.detail_by_id(1).unwrap().response_body,
            "plain text reply"
        );
    }

    #[test]
    fn binary_body_shows_hex_and_notes_truncation() {
        let b = CapturedBody {
            id: 1,
            direction: Direction::Response,
            data: Bytes::from_static(&[0x89, b'P', b'N', b'G', 0, 1, 2, 0xff]),
            total_size: 4096,
            truncated: true,
            complete: false,
        };
        let text = format_body(&b, &[("content-type".into(), "image/png".into())]);
        assert!(text.starts_with("[Showing the first 8 B of 4.0 KB. The transfer stopped"));
        assert!(text.contains("image/png, 8 B"));
        assert!(text.contains("00000000  89 50 4e 47 00 01 02 ff"));
        assert!(text.contains(".PNG...."));
    }

    #[test]
    fn request_body_is_shown() {
        let mut store = Store::default();
        store.apply(request(1, "POST", "h", "/form"));
        store.apply(body(1, Direction::Request, b"ping=1"));
        assert_eq!(store.detail_by_id(1).unwrap().request_body, "ping=1");
    }

    #[test]
    fn filter_matches_method_host_or_path_case_insensitively() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "API.Example.com", "/Users"));
        let row = store.row(0);
        assert!(row_matches(&row, ""));
        assert!(row_matches(&row, "get"));
        assert!(row_matches(&row, "example"));
        assert!(row_matches(&row, "/users"));
        assert!(!row_matches(&row, "post"));
    }

    #[test]
    fn pause_shows_in_the_row_until_resumed() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "h", "/a"));
        let paused = interceptly_core::Paused {
            pause_id: 3,
            id: 1,
            stage: interceptly_core::Stage::Request,
            message: interceptly_core::EditableMessage {
                method: "GET".into(),
                url: "https://h/a".into(),
                status: 0,
                headers: vec![],
                body: Bytes::new(),
            },
        };
        assert_eq!(
            store.apply(ProxyEvent::Paused(paused)),
            Some(Change::Updated(0))
        );
        assert_eq!(store.row(0).status, "PAUSE");
        assert_eq!(
            store.detail_by_id(1).unwrap().summary,
            "Paused at a breakpoint"
        );
        store.apply(ProxyEvent::Resumed { id: 1, pause_id: 3 });
        assert_eq!(store.row(0).status, "…");
    }

    #[test]
    fn edited_request_replaces_the_shown_one() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "h", "/a"));
        let ProxyEvent::Request(mut r) = request(1, "DELETE", "h", "/b") else {
            unreachable!()
        };
        r.id = 1;
        store.apply(ProxyEvent::RequestUpdated(r));
        assert_eq!(store.row(0).method, "DELETE");
        assert_eq!(store.url_by_id(1).unwrap(), "https://h/b");
    }

    #[test]
    fn notes_tag_the_row_and_show_in_the_summary() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "h", "/a"));
        let ProxyEvent::Response(mut res) = response(1, 200) else {
            unreachable!()
        };
        res.note = Some("Map Local: /tmp/a.json".into());
        store.apply(ProxyEvent::Response(res));
        assert_eq!(store.row(0).tag, "MAP");
        assert!(
            store
                .detail_by_id(1)
                .unwrap()
                .summary
                .ends_with("Map Local: /tmp/a.json")
        );
    }

    #[test]
    fn response_copy_is_decoded_and_refuses_partial_bodies() {
        let mut store = Store::default();
        store.apply(request(1, "GET", "h", "/a?x=1"));
        assert!(store.response_copy(1).is_err());
        store.apply(response(1, 201));
        store.apply(body(1, Direction::Response, br#"{"a":1}"#));
        let copy = store.response_copy(1).unwrap();
        assert_eq!(
            (copy.status, copy.body.as_slice()),
            (201, &br#"{"a":1}"#[..])
        );
        assert_eq!(copy.content_type.as_deref(), Some("application/json"));

        store.apply(request(2, "GET", "h", "/big"));
        store.apply(response(2, 200));
        store.apply(ProxyEvent::Body(CapturedBody {
            id: 2,
            direction: Direction::Response,
            data: Bytes::from_static(b"part"),
            total_size: 99,
            truncated: true,
            complete: true,
        }));
        assert!(store.response_copy(2).unwrap_err().contains("Only part"));
    }

    #[test]
    fn formats_sizes_and_durations() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_duration(Duration::from_millis(999)), "999 ms");
        assert_eq!(format_duration(Duration::from_millis(1500)), "1.50 s");
    }
}
