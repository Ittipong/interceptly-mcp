//! One user action followed across services: the requests that share a trace or
//! request id, plus calls made by a service while it was answering one of them.
//!
//! Two ways a hop is linked, reported with each hop so the assistant knows how
//! far to trust it:
//! - `header`: it carries the same `traceparent` trace id, `X-Correlation-ID`,
//!   `X-Request-ID` (or similar) as the request asked about.
//! - `timing`: it was sent by a service (known from its route or proxy name)
//!   while that service was answering a request already in the trace.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

use interceptly_core::Header;

use crate::store::{Entry, Outcome};

/// Headers that carry an id shared by every hop of one action.
const ID_HEADERS: [&str; 7] = [
    "traceparent",
    "x-correlation-id",
    "x-request-id",
    "request-id",
    "x-b3-traceid",
    "x-amzn-trace-id",
    "x-cloud-trace-context",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Asked,
    Header,
    Timing,
}

impl Link {
    pub fn as_str(self) -> &'static str {
        match self {
            Link::Asked => "asked",
            Link::Header => "header",
            Link::Timing => "timing",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Hop {
    pub id: u64,
    pub parent: Option<u64>,
    pub depth: usize,
    pub from: String,
    pub to: String,
    pub link: Link,
    pub start: SystemTime,
    pub duration: Option<Duration>,
}

#[derive(Debug)]
pub struct Trace {
    /// The shared ids found, as `header: value`.
    pub keys: Vec<String>,
    /// In start order, each after its parent.
    pub hops: Vec<Hop>,
}

/// Names for the ends of a hop.
pub struct Names<'a> {
    /// Local services by port.
    pub services: &'a BTreeMap<u16, String>,
}

impl Names<'_> {
    pub fn from(&self, e: &Entry) -> String {
        e.request
            .source
            .clone()
            .unwrap_or_else(|| "client".to_owned())
    }

    /// The service a request went to: its name when it is a local service we know.
    pub fn to(&self, e: &Entry) -> String {
        let r = &e.request;
        if let Some(name) = self.local_service(&r.url) {
            return name;
        }
        authority(&r.url).unwrap_or_else(|| r.host.clone())
    }

    fn local_service(&self, url: &str) -> Option<String> {
        let (_, host, port) = crate::launch::env::local_origin(url)?;
        let _ = host;
        self.services.get(&port).cloned()
    }
}

fn authority(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    Some(rest.split(['/', '?', '#']).next()?.to_owned())
}

/// The trace ids an entry carries in its request or response headers.
pub fn ids(e: &Entry) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    let response: &[Header] = match &e.outcome {
        Outcome::Done(r) => &r.headers,
        _ => &[],
    };
    for (k, v) in e.request.headers.iter().chain(response) {
        let k = k.to_ascii_lowercase();
        if !ID_HEADERS.contains(&k.as_str()) {
            continue;
        }
        let v = v.trim();
        let id = match k.as_str() {
            // 00-<trace id>-<parent span>-<flags>: hops share only the trace id.
            "traceparent" => v.split('-').nth(1).unwrap_or(v),
            "x-amzn-trace-id" => v
                .split(';')
                .find_map(|p| p.trim().strip_prefix("Root="))
                .unwrap_or(v),
            "x-cloud-trace-context" => v.split('/').next().unwrap_or(v),
            _ => v,
        };
        if id.len() >= 4 {
            out.insert((k, id.to_ascii_lowercase()));
        }
    }
    out
}

fn end(e: &Entry) -> Option<SystemTime> {
    match &e.outcome {
        Outcome::Done(r) => Some(e.request.started_at + r.duration),
        _ => None,
    }
}

/// Whether `inner` started while `outer` was waiting for its answer.
fn during(outer: &Entry, inner: &Entry) -> bool {
    let start = outer.request.started_at;
    let stop = end(outer).unwrap_or_else(|| SystemTime::now() + Duration::from_secs(3600));
    inner.request.started_at >= start && inner.request.started_at <= stop
}

pub fn build(entries: &[Entry], id: u64, names: &Names<'_>) -> Option<Trace> {
    let asked = entries.iter().find(|e| e.request.id == id)?;
    let keys = ids(asked);
    let mut linked: BTreeMap<u64, Link> = BTreeMap::new();
    linked.insert(id, Link::Asked);
    if !keys.is_empty() {
        for e in entries {
            if e.request.id != id && ids(e).iter().any(|k| keys.contains(k)) {
                linked.insert(e.request.id, Link::Header);
            }
        }
    }
    let by_id: BTreeMap<u64, &Entry> = entries.iter().map(|e| (e.request.id, e)).collect();

    // Grow by timing until nothing new: calls a service made while answering a hop
    // (down), and the request a service was answering when it made a hop (up).
    loop {
        let mut added = Vec::new();
        for &hid in linked.keys() {
            let hop = by_id[&hid];
            let callee = names.to(hop);
            let caller = names.from(hop);
            for e in entries {
                if linked.contains_key(&e.request.id) {
                    continue;
                }
                // A request carrying ids of its own, none of them ours, belongs to
                // another action however well its timing fits.
                let theirs = ids(e);
                if !keys.is_empty() && !theirs.is_empty() && theirs.is_disjoint(&keys) {
                    continue;
                }
                let down = e.request.source.as_deref() == Some(callee.as_str()) && during(hop, e);
                let up = hop.request.source.is_some() && names.to(e) == caller && during(e, hop);
                if down || up {
                    added.push(e.request.id);
                }
            }
        }
        if added.is_empty() {
            break;
        }
        for a in added {
            linked.entry(a).or_insert(Link::Timing);
        }
        if linked.len() > 500 {
            break;
        }
    }

    // Parent: the hop to the caller's service that was open when this one started,
    // the latest such if several.
    let members: Vec<&Entry> = linked.keys().map(|i| by_id[i]).collect();
    let mut parent: BTreeMap<u64, Option<u64>> = BTreeMap::new();
    for e in &members {
        let caller = names.from(e);
        let p = members
            .iter()
            .filter(|p| p.request.id != e.request.id)
            .filter(|p| names.to(p) == caller && during(p, e))
            .max_by_key(|p| p.request.started_at)
            .map(|p| p.request.id);
        parent.insert(e.request.id, p);
    }

    let mut hops = Vec::new();
    let mut roots: Vec<&Entry> = members
        .iter()
        .copied()
        .filter(|e| parent[&e.request.id].is_none())
        .collect();
    roots.sort_by_key(|e| (e.request.started_at, e.request.id));
    for root in roots {
        push_subtree(root, None, 0, &members, &parent, &linked, names, &mut hops);
    }
    Some(Trace {
        keys: keys.into_iter().map(|(k, v)| format!("{k}: {v}")).collect(),
        hops,
    })
}

#[allow(clippy::too_many_arguments)]
fn push_subtree(
    e: &Entry,
    parent_id: Option<u64>,
    depth: usize,
    members: &[&Entry],
    parent: &BTreeMap<u64, Option<u64>>,
    linked: &BTreeMap<u64, Link>,
    names: &Names<'_>,
    out: &mut Vec<Hop>,
) {
    if out.iter().any(|h| h.id == e.request.id) {
        return;
    }
    out.push(Hop {
        id: e.request.id,
        parent: parent_id,
        depth,
        from: names.from(e),
        to: names.to(e),
        link: linked[&e.request.id],
        start: e.request.started_at,
        duration: match &e.outcome {
            Outcome::Done(r) => Some(r.duration),
            _ => None,
        },
    });
    let mut children: Vec<&Entry> = members
        .iter()
        .copied()
        .filter(|c| parent[&c.request.id] == Some(e.request.id))
        .collect();
    children.sort_by_key(|c| (c.request.started_at, c.request.id));
    for c in children {
        push_subtree(
            c,
            Some(e.request.id),
            depth + 1,
            members,
            parent,
            linked,
            names,
            out,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use interceptly_core::{CapturedRequest, CapturedResponse};

    use super::*;

    fn at(ms: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_millis(1_000_000 + ms)
    }

    fn entry(
        id: u64,
        source: Option<&str>,
        url: &str,
        start: u64,
        took: u64,
        headers: &[(&str, &str)],
    ) -> Entry {
        let client: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        Entry {
            request: CapturedRequest {
                id,
                started_at: at(start),
                client,
                method: "GET".into(),
                url: url.into(),
                host: String::new(),
                path: String::new(),
                http_version: "HTTP/1.1".into(),
                headers: headers
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect(),
                source: source.map(Into::into),
            },
            outcome: Outcome::Done(CapturedResponse {
                id,
                status: 200,
                duration: Duration::from_millis(took),
                headers: vec![],
                content_type: None,
                body_size: None,
                note: None,
            }),
            request_body: None,
            response_body: None,
            paused: false,
        }
    }

    fn services() -> BTreeMap<u16, String> {
        BTreeMap::from([
            (3000, "api-gateway".to_owned()),
            (8081, "orders".to_owned()),
            (8082, "inventory".to_owned()),
        ])
    }

    #[test]
    fn hops_with_the_same_request_id_form_one_tree() {
        let entries = vec![
            entry(
                1,
                Some("browser"),
                "http://localhost:3000/api/checkout",
                0,
                300,
                &[("X-Request-ID", "req-7f2a")],
            ),
            entry(
                2,
                Some("api-gateway"),
                "http://localhost:8081/orders",
                20,
                250,
                &[("x-request-id", "req-7f2a")],
            ),
            entry(
                3,
                Some("orders"),
                "http://localhost:8082/stock/42",
                40,
                50,
                &[("X-Request-Id", "req-7f2a")],
            ),
            entry(
                4,
                Some("browser"),
                "http://localhost:3000/api/other",
                10,
                30,
                &[("X-Request-ID", "req-other")],
            ),
        ];
        let s = services();
        let t = build(&entries, 3, &Names { services: &s }).unwrap();
        assert_eq!(t.keys, ["x-request-id: req-7f2a"]);
        let shape: Vec<(u64, usize, &str, &str)> = t
            .hops
            .iter()
            .map(|h| (h.id, h.depth, h.from.as_str(), h.to.as_str()))
            .collect();
        assert_eq!(
            shape,
            [
                (1, 0, "browser", "api-gateway"),
                (2, 1, "api-gateway", "orders"),
                (3, 2, "orders", "inventory"),
            ]
        );
        assert_eq!(t.hops[2].link, Link::Asked);
        assert_eq!(t.hops[0].link, Link::Header);
    }

    #[test]
    fn traceparent_hops_share_the_trace_id_not_the_span() {
        let entries = vec![
            entry(
                1,
                Some("browser"),
                "http://localhost:3000/a",
                0,
                100,
                &[(
                    "traceparent",
                    "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
                )],
            ),
            entry(
                2,
                Some("api-gateway"),
                "http://localhost:8081/b",
                10,
                50,
                &[(
                    "traceparent",
                    "00-4bf92f3577b34da6a3ce929d0e0e4736-b7ad6b7169203331-01",
                )],
            ),
        ];
        let s = services();
        let t = build(&entries, 1, &Names { services: &s }).unwrap();
        assert_eq!(t.hops.len(), 2);
    }

    #[test]
    fn without_ids_calls_made_while_answering_are_linked_by_timing() {
        let entries = vec![
            entry(
                1,
                Some("browser"),
                "http://localhost:3000/api/checkout",
                0,
                300,
                &[],
            ),
            entry(
                2,
                Some("api-gateway"),
                "http://localhost:8081/orders",
                20,
                250,
                &[],
            ),
            entry(
                3,
                Some("orders"),
                "https://payments.example.com/charge",
                40,
                100,
                &[],
            ),
            // Made by orders, but after the checkout was answered: not part of it.
            entry(
                4,
                Some("orders"),
                "http://localhost:8082/stock/1",
                900,
                20,
                &[],
            ),
        ];
        let s = services();
        let t = build(&entries, 2, &Names { services: &s }).unwrap();
        let got: Vec<(u64, Link)> = t.hops.iter().map(|h| (h.id, h.link)).collect();
        assert_eq!(
            got,
            [(1, Link::Timing), (2, Link::Asked), (3, Link::Timing)]
        );
        assert_eq!(t.hops[2].to, "payments.example.com");
        assert_eq!(t.hops[2].parent, Some(2));
    }
}
