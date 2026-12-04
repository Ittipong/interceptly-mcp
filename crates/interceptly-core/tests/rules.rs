//! End-to-end Map Local and Breakpoint behaviour through a real proxy and a local
//! upstream server. No internet access needed.

use std::io::Write as _;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use interceptly_core::{
    BreakpointRule, Breakpoints, Decision, MapLocalRule, ProxyEvent, ProxyHandle, ProxyOptions,
    RootCa, Rules, Stage, start_with,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

/// Answers with the request line as the body (optionally gzip-compressed) and counts hits.
async fn echo_upstream(gzip: bool) -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                let line = text.lines().next().unwrap_or_default().to_owned();
                let (body, encoding) = if gzip {
                    let mut enc =
                        flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                    enc.write_all(line.as_bytes()).unwrap();
                    (enc.finish().unwrap(), "content-encoding: gzip\r\n")
                } else {
                    (line.into_bytes(), "")
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\n{encoding}content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });
    (addr, hits)
}

struct Setup {
    proxy: ProxyHandle,
    rx: mpsc::UnboundedReceiver<ProxyEvent>,
    breakpoints: Breakpoints,
    _dir: tempfile::TempDir,
}

async fn setup(rules: Rules) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    let options = ProxyOptions {
        rules: Arc::new(RwLock::new(rules)),
        ..ProxyOptions::default()
    };
    let breakpoints = options.breakpoints.clone();
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();
    Setup {
        proxy,
        rx,
        breakpoints,
        _dir: dir,
    }
}

/// Sends a raw HTTP/1.1 request through the proxy and returns the raw reply.
async fn send(proxy: SocketAddr, request: String) -> String {
    let mut client = TcpStream::connect(proxy).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    let mut reply = Vec::new();
    timeout(Duration::from_secs(10), client.read_to_end(&mut reply))
        .await
        .expect("reply timed out")
        .unwrap();
    String::from_utf8_lossy(&reply).into_owned()
}

fn get(url: &str, host: SocketAddr) -> String {
    format!("GET {url} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n\r\n")
}

async fn next_paused(rx: &mut mpsc::UnboundedReceiver<ProxyEvent>) -> interceptly_core::Paused {
    loop {
        let ev = timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        if let ProxyEvent::Paused(p) = ev {
            return p;
        }
    }
}

/// Collects events until the channel is quiet for a moment.
async fn drain(rx: &mut mpsc::UnboundedReceiver<ProxyEvent>) -> Vec<ProxyEvent> {
    let mut out = Vec::new();
    while let Ok(Some(ev)) = timeout(Duration::from_millis(300), rx.recv()).await {
        out.push(ev);
    }
    out
}

fn bp(pattern: &str, request: bool, response: bool) -> Rules {
    Rules {
        delays: vec![],
        map_local: vec![],
        breakpoints: vec![BreakpointRule {
            enabled: true,
            pattern: pattern.into(),
            request,
            response,
        }],
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn map_local_answers_from_the_file_without_contacting_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.json");
    std::fs::write(&file, br#"{"mocked":true}"#).unwrap();
    let (up, hits) = echo_upstream(false).await;
    let mut s = setup(Rules {
        delays: vec![],
        map_local: vec![MapLocalRule {
            enabled: true,
            pattern: "*/users*".into(),
            file: file.clone(),
            status: 201,
        }],
        breakpoints: vec![],
    })
    .await;

    let reply = send(
        s.proxy.addr(),
        get(&format!("http://{up}/users?page=1"), up),
    )
    .await;
    assert!(reply.starts_with("HTTP/1.1 201"), "{reply}");
    assert!(
        reply
            .to_lowercase()
            .contains("content-type: application/json"),
        "{reply}"
    );
    assert!(reply.ends_with(r#"{"mocked":true}"#), "{reply}");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "server must not be contacted"
    );

    let events = drain(&mut s.rx).await;
    let note = events.iter().find_map(|e| match e {
        ProxyEvent::Response(r) => r.note.clone(),
        _ => None,
    });
    assert!(note.unwrap().starts_with("Map Local: "));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ProxyEvent::Body(b) if &b.data[..] == br#"{"mocked":true}"#))
    );

    // Other URLs still go to the server.
    let reply = send(s.proxy.addr(), get(&format!("http://{up}/other"), up)).await;
    assert!(reply.ends_with("GET /other HTTP/1.1"), "{reply}");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    s.proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn map_local_with_missing_file_explains_the_problem() {
    let (up, _) = echo_upstream(false).await;
    let s = setup(Rules {
        delays: vec![],
        map_local: vec![MapLocalRule {
            enabled: true,
            pattern: "*".into(),
            file: "/definitely/not/here.json".into(),
            status: 200,
        }],
        breakpoints: vec![],
    })
    .await;
    let reply = send(s.proxy.addr(), get(&format!("http://{up}/x"), up)).await;
    assert!(reply.starts_with("HTTP/1.1 502"), "{reply}");
    assert!(
        reply.contains("could not read /definitely/not/here.json"),
        "{reply}"
    );
    s.proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn request_breakpoint_can_rewrite_the_request() {
    let (up, _) = echo_upstream(false).await;
    let mut s = setup(bp("*/orig*", true, false)).await;
    let proxy = s.proxy.addr();
    let client = tokio::spawn(send(proxy, get(&format!("http://{up}/orig"), up)));

    let paused = next_paused(&mut s.rx).await;
    assert_eq!(paused.stage, Stage::Request);
    assert_eq!(paused.message.method, "GET");
    assert_eq!(paused.message.url, format!("http://{up}/orig"));
    let mut edited = paused.message.clone();
    edited.method = "DELETE".into();
    edited.url = format!("http://{up}/edited?x=1");
    assert!(
        s.breakpoints
            .resolve(paused.pause_id, Decision::Continue(edited))
    );

    let reply = client.await.unwrap();
    assert!(reply.ends_with("DELETE /edited?x=1 HTTP/1.1"), "{reply}");
    let events = drain(&mut s.rx).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ProxyEvent::Resumed { .. }))
    );
    assert!(events.iter().any(
        |e| matches!(e, ProxyEvent::RequestUpdated(r) if r.method == "DELETE" && r.path == "/edited?x=1")
    ));
    s.proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn request_breakpoint_abort_never_reaches_the_server() {
    let (up, hits) = echo_upstream(false).await;
    let mut s = setup(bp("*", true, false)).await;
    let client = tokio::spawn(send(s.proxy.addr(), get(&format!("http://{up}/pay"), up)));
    let paused = next_paused(&mut s.rx).await;
    s.breakpoints.resolve(paused.pause_id, Decision::Abort);

    let reply = client.await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 502"), "{reply}");
    assert!(reply.contains("Aborted at a breakpoint"), "{reply}");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let events = drain(&mut s.rx).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ProxyEvent::Failed { .. }))
    );
    s.proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn response_breakpoint_can_change_status_and_body() {
    let (up, _) = echo_upstream(false).await;
    let mut s = setup(bp("*/me", false, true)).await;
    let client = tokio::spawn(send(s.proxy.addr(), get(&format!("http://{up}/me"), up)));

    let paused = next_paused(&mut s.rx).await;
    assert_eq!(paused.stage, Stage::Response);
    assert_eq!(paused.message.status, 200);
    assert_eq!(&paused.message.body[..], b"GET /me HTTP/1.1");
    let mut edited = paused.message.clone();
    edited.status = 418;
    edited.body = interceptly_core::Bytes::from_static(b"patched body");
    s.breakpoints
        .resolve(paused.pause_id, Decision::Continue(edited));

    let reply = client.await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 418"), "{reply}");
    assert!(
        reply.to_lowercase().contains("content-length: 12"),
        "{reply}"
    );
    assert!(reply.ends_with("patched body"), "{reply}");
    let events = drain(&mut s.rx).await;
    let res = events.iter().find_map(|e| match e {
        ProxyEvent::Response(r) => Some(r.clone()),
        _ => None,
    });
    let res = res.unwrap();
    assert_eq!(res.status, 418);
    assert_eq!(res.note.as_deref(), Some("Edited at breakpoint"));
    s.proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn response_breakpoint_shows_gzip_bodies_decoded() {
    let (up, _) = echo_upstream(true).await;
    let mut s = setup(bp("*", false, true)).await;
    let client = tokio::spawn(send(
        s.proxy.addr(),
        get(&format!("http://{up}/zipped"), up),
    ));

    let paused = next_paused(&mut s.rx).await;
    assert_eq!(&paused.message.body[..], b"GET /zipped HTTP/1.1");
    assert!(
        !paused
            .message
            .headers
            .iter()
            .any(|(k, _)| k == "content-encoding"),
        "the editable copy is decoded"
    );
    s.breakpoints
        .resolve(paused.pause_id, Decision::ContinueUnchanged);

    let reply = client.await.unwrap();
    assert!(
        reply.ends_with("GET /zipped HTTP/1.1"),
        "client gets the decoded body: {reply}"
    );
    assert!(
        !reply.to_lowercase().contains("content-encoding"),
        "{reply}"
    );
    s.proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_changed_while_running_apply_to_the_next_request() {
    let (up, _) = echo_upstream(false).await;
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let options = ProxyOptions::default();
    let rules = options.rules.clone();
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();

    let reply = send(proxy.addr(), get(&format!("http://{up}/a"), up)).await;
    assert!(reply.ends_with("GET /a HTTP/1.1"));

    let file = dir.path().join("a.txt");
    std::fs::write(&file, "from file").unwrap();
    rules.write().unwrap().map_local.push(MapLocalRule {
        enabled: true,
        pattern: "*/a".into(),
        file,
        status: 200,
    });
    let reply = send(proxy.addr(), get(&format!("http://{up}/a"), up)).await;
    assert!(reply.ends_with("from file"), "{reply}");
    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_devices_cannot_reach_this_computers_localhost() {
    let Some(lan_ip) = interceptly_core::lan_addresses().into_iter().next() else {
        eprintln!("no network address; skipping");
        return;
    };
    let (up, hits) = echo_upstream(false).await;
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let proxy = start_with(
        "0.0.0.0:0".parse().unwrap(),
        &ca,
        tx,
        ProxyOptions::default(),
    )
    .await
    .unwrap();
    let via_lan = SocketAddr::new(lan_ip, proxy.addr().port());

    // A client on the network (not loopback) asking for this computer's localhost.
    for target in [
        format!("http://{up}/secret"),
        format!("http://localhost:{}/secret", up.port()),
    ] {
        let reply = send(via_lan, get(&target, up)).await;
        assert!(reply.starts_with("HTTP/1.1 403"), "{target}: {reply}");
    }
    let connect = format!("CONNECT {up} HTTP/1.1\r\nhost: {up}\r\n\r\n");
    let mut c = TcpStream::connect(via_lan).await.unwrap();
    c.write_all(connect.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 256];
    let n = timeout(Duration::from_secs(5), c.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 403"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // This computer itself still can.
    let local = SocketAddr::new([127, 0, 0, 1].into(), proxy.addr().port());
    let reply = send(local, get(&format!("http://{up}/ok"), up)).await;
    assert!(reply.ends_with("GET /ok HTTP/1.1"), "{reply}");
    // Also through a name, which goes through the proxy's own DNS resolver.
    let named = format!("http://localhost:{}/named", up.port());
    let reply = send(local, get(&named, up)).await;
    assert!(reply.ends_with("GET /named HTTP/1.1"), "{reply}");
    proxy.shutdown().await;
}

/// Needs the internet and curl: `cargo test -p interceptly-core -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn other_devices_still_reach_https_sites_through_a_pinned_tunnel() {
    let Some(lan_ip) = interceptly_core::lan_addresses().into_iter().next() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start_with(
        "0.0.0.0:0".parse().unwrap(),
        &ca,
        tx,
        ProxyOptions::default(),
    )
    .await
    .unwrap();
    let via_lan = format!("http://{lan_ip}:{}", proxy.addr().port());
    let cert = ca.cert_path().to_path_buf();
    let out = tokio::task::spawn_blocking(move || {
        std::process::Command::new("curl")
            .args([
                "-sS",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "-x",
                &via_lan,
            ])
            .arg("--cacert")
            .arg(&cert)
            .arg("https://example.com/")
            .output()
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "200",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The request is reported under its name, not the pinned address.
    let mut urls = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let ProxyEvent::Request(r) = event {
            urls.push(r.url);
        }
    }
    assert_eq!(urls, ["https://example.com/"]);
    proxy.shutdown().await;
}
