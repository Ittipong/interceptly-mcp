//! Traffic from sources other than a phone: services reached through a route,
//! clients that name themselves, slowed responses, and a company proxy upstream.

use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use interceptly_core::{
    DelayRule, Listener, ProxyEvent, ProxyOptions, RootCa, Rules, Upstream, start_listener,
    start_with,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

/// Answers every connection with `body`, and keeps the head of each request it got.
async fn server(body: &'static str) -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let res = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(res.as_bytes()).await;
            });
        }
    });
    (addr, seen)
}

/// Sends raw HTTP/1.1 text to `addr` and returns the whole reply.
async fn send(addr: std::net::SocketAddr, request: &str) -> String {
    let mut client = TcpStream::connect(addr).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    timeout(Duration::from_secs(10), client.read_to_string(&mut reply))
        .await
        .expect("reply in time")
        .unwrap();
    reply
}

async fn request_event(
    rx: &mut mpsc::UnboundedReceiver<ProxyEvent>,
) -> interceptly_core::CapturedRequest {
    loop {
        let event = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("an event in time")
            .expect("channel open");
        if let ProxyEvent::Request(r) = event {
            return r;
        }
    }
}

async fn response_event(
    rx: &mut mpsc::UnboundedReceiver<ProxyEvent>,
) -> interceptly_core::CapturedResponse {
    loop {
        let event = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("an event in time")
            .expect("channel open");
        if let ProxyEvent::Response(r) = event {
            return r;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_sends_plain_requests_to_its_service_and_names_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (inventory, seen) = server("in stock").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let route = start_listener(
        "127.0.0.1:0".parse().unwrap(),
        &ca,
        tx,
        ProxyOptions::default(),
        Listener {
            source: Some("orders".into()),
            target: Some(format!("http://{inventory}")),
        },
    )
    .await
    .unwrap();

    // What a service sends when its INVENTORY_URL points at the route.
    let reply = send(
        route.addr(),
        &format!(
            "GET /stock/42?full=1 HTTP/1.1\r\nhost: {}\r\nx-request-id: abc\r\nconnection: close\r\n\r\n",
            route.addr()
        ),
    )
    .await;
    assert!(reply.ends_with("in stock"), "caller got: {reply}");

    let r = request_event(&mut rx).await;
    assert_eq!(r.url, format!("http://{inventory}/stock/42?full=1"));
    assert_eq!(r.source.as_deref(), Some("orders"));
    let head = seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(
        head.starts_with("get /stock/42?full=1 http/1.1"),
        "service got: {head}"
    );
    assert!(
        head.contains(&format!("host: {inventory}")),
        "Host must name the service, not the route: {head}"
    );
    route.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_named_in_the_proxy_address_is_the_source_and_the_name_is_not_forwarded() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (api, seen) = server("ok").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start_with(
        "127.0.0.1:0".parse().unwrap(),
        &ca,
        tx,
        ProxyOptions::default(),
    )
    .await
    .unwrap();

    // HTTPS_PROXY=http://nightly-job@127.0.0.1:8899 makes clients send this header.
    let reply = send(
        proxy.addr(),
        &format!(
            "GET http://{api}/report HTTP/1.1\r\nhost: {api}\r\nproxy-authorization: Basic bmlnaHRseS1qb2I6\r\nconnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(reply.ends_with("ok"));
    let r = request_event(&mut rx).await;
    assert_eq!(r.source.as_deref(), Some("nightly-job"));
    assert!(
        !seen.lock().unwrap()[0]
            .to_ascii_lowercase()
            .contains("proxy-authorization"),
        "the label stays in the proxy"
    );
    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delay_rule_holds_the_request_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (api, _) = server("slow answer").await;
    let rules = Rules {
        delays: vec![DelayRule {
            enabled: true,
            pattern: "*/search*".into(),
            delay_ms: 700,
            kbps: None,
        }],
        ..Rules::default()
    };
    let options = ProxyOptions {
        rules: Arc::new(RwLock::new(rules)),
        ..ProxyOptions::default()
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();

    let started = Instant::now();
    let reply = send(
        proxy.addr(),
        &format!(
            "GET http://{api}/search?q=x HTTP/1.1\r\nhost: {api}\r\nconnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(reply.ends_with("slow answer"));
    assert!(started.elapsed() >= Duration::from_millis(700));
    let res = response_event(&mut rx).await;
    assert_eq!(res.note.as_deref(), Some("Delayed 700 ms"));

    let started = Instant::now();
    send(
        proxy.addr(),
        &format!("GET http://{api}/other HTTP/1.1\r\nhost: {api}\r\nconnection: close\r\n\r\n"),
    )
    .await;
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "other URLs are not slowed"
    );
    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bandwidth_limit_slows_the_response_body() {
    const BODY: &str = concat!(
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
    );
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (api, _) = server(BODY).await;
    let rules = Rules {
        delays: vec![DelayRule {
            enabled: true,
            pattern: "*".into(),
            delay_ms: 0,
            // 700 bytes at 4 kbps (500 bytes a second) takes over a second.
            kbps: Some(4),
        }],
        ..Rules::default()
    };
    let options = ProxyOptions {
        rules: Arc::new(RwLock::new(rules)),
        ..ProxyOptions::default()
    };
    let (tx, _rx) = mpsc::unbounded_channel();
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();
    let started = Instant::now();
    let reply = send(
        proxy.addr(),
        &format!("GET http://{api}/big HTTP/1.1\r\nhost: {api}\r\nconnection: close\r\n\r\n"),
    )
    .await;
    assert!(reply.ends_with(BODY), "the whole body still arrives");
    assert!(
        started.elapsed() >= Duration::from_millis(1000),
        "took {:?}",
        started.elapsed()
    );
    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upstream_proxy_carries_traffic_for_outside_hosts_only() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (company_proxy, seen) = server("from the company proxy").await;
    let (local_api, local_seen) = server("local").await;
    let upstream = Upstream::parse(&format!("http://qa:s3cret@{company_proxy}"), &[]).unwrap();
    let options = ProxyOptions {
        upstream: Arc::new(RwLock::new(Some(upstream))),
        ..ProxyOptions::default()
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();

    let reply = send(
        proxy.addr(),
        "GET http://staging.example.test/health HTTP/1.1\r\nhost: staging.example.test\r\nconnection: close\r\n\r\n",
    )
    .await;
    // The stand-in answers the CONNECT itself, so the tunnel carries no real server.
    assert!(reply.starts_with("HTTP/1.1 502"), "got: {reply}");
    let head = seen.lock().unwrap()[0].clone();
    assert!(
        head.starts_with("CONNECT staging.example.test:80 HTTP/1.1"),
        "plain HTTP is tunnelled too: {head}"
    );
    assert!(
        head.lines()
            .any(|l| l.eq_ignore_ascii_case("proxy-authorization: Basic cWE6czNjcmV0")),
        "credentials go to the proxy only: {head}"
    );
    let r = request_event(&mut rx).await;
    assert_eq!(r.url, "http://staging.example.test/health");

    let reply = send(
        proxy.addr(),
        &format!(
            "GET http://{local_api}/ HTTP/1.1\r\nhost: {local_api}\r\nconnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(
        reply.ends_with("local"),
        "this computer is reached directly"
    );
    assert_eq!(local_seen.lock().unwrap().len(), 1);
    assert_eq!(seen.lock().unwrap().len(), 1);
    proxy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upstream_proxy_is_asked_to_tunnel_https() {
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (company_proxy, seen) = server("not a tunnel").await;
    let upstream = Upstream::parse(&format!("http://{company_proxy}"), &[]).unwrap();
    let options = ProxyOptions {
        upstream: Arc::new(RwLock::new(Some(upstream))),
        ..ProxyOptions::default()
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();
    // The decrypted request inside a client's tunnel, as the proxy forwards it.
    let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
    client
        .write_all(
            b"CONNECT staging.example.test:443 HTTP/1.1\r\nhost: staging.example.test:443\r\n\r\n",
        )
        .await
        .unwrap();
    let mut buf = [0u8; 256];
    let n = client.read(&mut buf).await.unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200"));
    let connector = tokio_rustls_client(&ca);
    let tls = connector
        .connect("staging.example.test".try_into().unwrap(), client)
        .await
        .unwrap();
    let mut tls = tls;
    tls.write_all(
        b"GET /health HTTP/1.1\r\nhost: staging.example.test\r\nconnection: close\r\n\r\n",
    )
    .await
    .unwrap();
    let mut reply = Vec::new();
    let _ = timeout(Duration::from_secs(10), tls.read_to_end(&mut reply)).await;
    let reply = String::from_utf8_lossy(&reply);
    assert!(reply.starts_with("HTTP/1.1 502"), "got: {reply}");

    let head = seen.lock().unwrap()[0].clone();
    assert!(
        head.starts_with("CONNECT staging.example.test:443"),
        "HTTPS goes through the company proxy as a tunnel: {head}"
    );
    loop {
        let event = timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        if let ProxyEvent::Failed { .. } = event {
            break;
        }
    }
    proxy.shutdown().await;
}

fn tokio_rustls_client(ca: &RootCa) -> tokio_rustls::TlsConnector {
    use hudsucker::rustls;
    use hudsucker::rustls::pki_types::CertificateDer;
    use hudsucker::rustls::pki_types::pem::PemObject;
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(ca.cert_pem().as_bytes()).unwrap())
        .unwrap();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    tokio_rustls::TlsConnector::from(Arc::new(config))
}
