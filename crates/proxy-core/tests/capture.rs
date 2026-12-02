//! End-to-end: a real request goes client -> proxy -> local server and back,
//! and the proxy reports it. No internet access needed.

use std::time::Duration;

use proxy_core::{ProxyEvent, RootCa, start};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

const BODY: &str = "hello from upstream";

/// Answers every connection with one fixed HTTP/1.1 response.
async fn upstream() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let res = format!(
                    "HTTP/1.1 201 Created\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nx-test: yes\r\nconnection: close\r\n\r\n{BODY}",
                    BODY.len()
                );
                let _ = sock.write_all(res.as_bytes()).await;
            });
        }
    });
    addr
}

async fn next(rx: &mut mpsc::UnboundedReceiver<ProxyEvent>) -> ProxyEvent {
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("timed out waiting for a proxy event")
        .expect("event channel closed")
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_request_and_response_and_forwards_body() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start("127.0.0.1:0".parse().unwrap(), &ca, tx)
        .await
        .unwrap();
    let up = upstream().await;

    let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
    let req = format!(
        "POST http://{up}/items?page=2 HTTP/1.1\r\nhost: {up}\r\nx-client: test\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    );
    client.write_all(req.as_bytes()).await.unwrap();
    let mut reply = String::new();
    timeout(Duration::from_secs(5), client.read_to_string(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(reply.starts_with("HTTP/1.1 201"), "client got: {reply}");
    assert!(
        reply.ends_with(BODY),
        "body must pass through unchanged: {reply}"
    );

    let ProxyEvent::Request(r) = next(&mut rx).await else {
        panic!("first event must be the request")
    };
    assert_eq!(r.id, 1);
    assert_eq!(r.method, "POST");
    assert_eq!(r.host, "127.0.0.1");
    assert_eq!(r.path, "/items?page=2");
    assert_eq!(r.url, format!("http://{up}/items?page=2"));
    assert!(
        r.headers
            .iter()
            .any(|(k, v)| k == "x-client" && v == "test")
    );

    let ProxyEvent::Response(s) = next(&mut rx).await else {
        panic!("second event must be the response")
    };
    assert_eq!(s.id, 1);
    assert_eq!(s.status, 201);
    assert_eq!(s.content_type.as_deref(), Some("text/plain"));
    assert_eq!(s.body_size, Some(BODY.len() as u64));
    assert!(s.headers.iter().any(|(k, v)| k == "x-test" && v == "yes"));

    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_failure_when_upstream_is_unreachable() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start("127.0.0.1:0".parse().unwrap(), &ca, tx)
        .await
        .unwrap();

    // Bind then drop, so nothing listens on this port.
    let dead = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();

    let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
    let req = format!("GET http://{dead}/ HTTP/1.1\r\nhost: {dead}\r\nconnection: close\r\n\r\n");
    client.write_all(req.as_bytes()).await.unwrap();
    let mut reply = String::new();
    let _ = timeout(Duration::from_secs(5), client.read_to_string(&mut reply)).await;
    assert!(reply.starts_with("HTTP/1.1 502"), "client got: {reply}");

    assert!(matches!(next(&mut rx).await, ProxyEvent::Request(_)));
    let ProxyEvent::Failed { id, error } = next(&mut rx).await else {
        panic!("second event must be the failure")
    };
    assert_eq!(id, 1);
    assert!(!error.is_empty());

    proxy.shutdown().await;
}

#[tokio::test]
async fn port_in_use_is_reported_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = start(taken.local_addr().unwrap(), &ca, tx)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("could not listen"), "{err}");
}

/// Collects events for request 1 until its response body arrives.
async fn events_until_response_body(
    rx: &mut mpsc::UnboundedReceiver<ProxyEvent>,
) -> Vec<ProxyEvent> {
    let mut seen = Vec::new();
    loop {
        let ev = next(rx).await;
        let done =
            matches!(&ev, ProxyEvent::Body(b) if b.direction == proxy_core::Direction::Response);
        seen.push(ev);
        if done {
            return seen;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn captures_request_and_response_bodies() {
    use proxy_core::Direction;
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start("127.0.0.1:0".parse().unwrap(), &ca, tx)
        .await
        .unwrap();
    let up = upstream().await;

    let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
    let req = format!(
        "POST http://{up}/form HTTP/1.1\r\nhost: {up}\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: 6\r\nconnection: close\r\n\r\nping=1"
    );
    client.write_all(req.as_bytes()).await.unwrap();
    let mut reply = String::new();
    timeout(Duration::from_secs(5), client.read_to_string(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(reply.ends_with(BODY), "{reply}");

    let events = events_until_response_body(&mut rx).await;
    let bodies: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            ProxyEvent::Body(b) => Some(b),
            _ => None,
        })
        .collect();
    let req_body = bodies
        .iter()
        .find(|b| b.direction == Direction::Request)
        .expect("request body");
    let res_body = bodies
        .iter()
        .find(|b| b.direction == Direction::Response)
        .expect("response body");
    assert_eq!(&req_body.data[..], b"ping=1");
    assert_eq!(&res_body.data[..], BODY.as_bytes());
    assert_eq!(res_body.total_size, BODY.len() as u64);
    assert!(res_body.complete && !res_body.truncated);
    assert!(events.iter().all(|e| e.id() == 1));

    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_certificate_page_directly_without_listing_it() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start("127.0.0.1:0".parse().unwrap(), &ca, tx)
        .await
        .unwrap();

    for (request, expect) in [
        ("GET /ca.pem HTTP/1.1\r\nhost: phone\r\nconnection: close\r\n\r\n".to_owned(), "-----BEGIN CERTIFICATE-----"),
        ("GET / HTTP/1.1\r\nhost: phone\r\nconnection: close\r\n\r\n".to_owned(), "Mobile Debug Proxy root certificate"),
        (
            format!("GET http://{}/ca.pem HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n", proxy.addr()),
            "-----BEGIN CERTIFICATE-----",
        ),
        ("GET http://cert.debugproxy/ HTTP/1.1\r\nhost: cert.debugproxy\r\nconnection: close\r\n\r\n".to_owned(), "Mobile Debug Proxy root certificate"),
    ] {
        let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
        client.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        timeout(Duration::from_secs(5), client.read_to_string(&mut reply))
            .await
            .unwrap()
            .unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{request}\n{reply}");
        assert!(reply.contains(expect), "{request}\n{reply}");
    }
    assert!(
        rx.try_recv().is_err(),
        "certificate pages must not appear as traffic"
    );

    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_frees_the_port_even_with_an_idle_connection_open() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let proxy = start("127.0.0.1:0".parse().unwrap(), &ca, tx.clone())
        .await
        .unwrap();
    let addr = proxy.addr();
    // A client that connects and never sends anything keeps a connection open.
    let _idle = TcpStream::connect(addr).await.unwrap();

    timeout(Duration::from_secs(5), proxy.shutdown())
        .await
        .expect("shutdown must not hang on idle connections");
    let again = start(addr, &ca, tx)
        .await
        .expect("port must be free after shutdown");
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn request_ids_continue_across_a_restart() {
    use proxy_core::{ProxyOptions, start_with};
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let options = ProxyOptions::default();
    let up = upstream().await;

    let mut seen = Vec::new();
    for _ in 0..2 {
        let proxy = start_with(
            "127.0.0.1:0".parse().unwrap(),
            &ca,
            tx.clone(),
            options.clone(),
        )
        .await
        .unwrap();
        let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
        let req = format!("GET http://{up}/ HTTP/1.1\r\nhost: {up}\r\nconnection: close\r\n\r\n");
        client.write_all(req.as_bytes()).await.unwrap();
        let mut reply = String::new();
        let _ = timeout(Duration::from_secs(5), client.read_to_string(&mut reply)).await;
        let ProxyEvent::Request(r) = next(&mut rx).await else {
            panic!("expected the request first")
        };
        seen.push(r.id);
        proxy.shutdown().await;
        while rx.try_recv().is_ok() {}
    }
    assert_eq!(seen, vec![1, 2]);
}
