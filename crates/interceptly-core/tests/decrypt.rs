//! HTTPS hosts left out of decryption pass through untouched. No internet needed.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use hudsucker::rustls::pki_types::ServerName;
use hudsucker::rustls::{ClientConfig, ClientConnection, RootCertStore};
use interceptly_core::{Decryption, ProxyEvent, ProxyOptions, RootCa, TUNNEL_NOTE, start_with};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

/// The first bytes of a TLS ClientHello for `name`.
fn client_hello(name: &'static str) -> Vec<u8> {
    let provider = Arc::new(hudsucker::rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(RootCertStore::empty())
        .with_no_client_auth();
    let mut conn =
        ClientConnection::new(Arc::new(config), ServerName::try_from(name).unwrap()).unwrap();
    let mut out = Vec::new();
    conn.write_tls(&mut out).unwrap();
    out
}

/// Opens a tunnel to `target` through the proxy and starts TLS for `sni`.
/// Returns what the server at `target` received within a short wait.
async fn tunnel(decryption: Decryption, sni: &'static str) -> (Vec<u8>, Vec<ProxyEvent>) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target: SocketAddr = server.local_addr().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let ca = RootCa::load_or_create(dir.path()).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let options = ProxyOptions::default();
    *options.decryption.write().unwrap() = decryption;
    let proxy = start_with("127.0.0.1:0".parse().unwrap(), &ca, tx, options)
        .await
        .unwrap();

    let mut client = TcpStream::connect(proxy.addr()).await.unwrap();
    client
        .write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut buf = [0u8; 256];
    let n = timeout(Duration::from_secs(5), client.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200"));
    client.write_all(&client_hello(sni)).await.unwrap();

    let received = match timeout(Duration::from_millis(800), server.accept()).await {
        Ok(Ok((mut s, _))) => {
            let mut got = vec![0u8; 5];
            timeout(Duration::from_secs(2), s.read_exact(&mut got))
                .await
                .unwrap()
                .unwrap();
            got
        }
        _ => Vec::new(),
    };
    let mut events = Vec::new();
    while let Ok(Some(e)) = timeout(Duration::from_millis(200), rx.recv()).await {
        events.push(e);
    }
    proxy.shutdown().await;
    (received, events)
}

#[tokio::test(flavor = "multi_thread")]
async fn hosts_not_chosen_pass_through_still_encrypted() {
    let only = |hosts: &[&str]| Decryption {
        only_listed: true,
        hosts: hosts.iter().map(|h| h.to_string()).collect(),
    };
    let (received, events) = tunnel(only(&["api.myapp.test"]), "bank.example").await;
    assert_eq!(
        &received[..2],
        b"\x16\x03",
        "the server gets the app's own TLS hello"
    );
    let shown = events.iter().find_map(|e| match e {
        ProxyEvent::Request(r) => Some(r),
        _ => None,
    });
    let shown = shown.expect("the tunnel is listed");
    assert_eq!(
        (shown.method.as_str(), shown.host.as_str()),
        ("CONNECT", "bank.example")
    );
    assert!(events.iter().any(|e| matches!(e,
        ProxyEvent::Response(r) if r.note.as_deref().is_some_and(|n| n.starts_with(TUNNEL_NOTE)))));

    // A chosen host (or a subdomain of one) is decrypted: the proxy answers the
    // TLS hello itself, so nothing reaches the server yet.
    let (received, _) = tunnel(only(&["myapp.test"]), "api.myapp.test").await;
    assert!(received.is_empty(), "{received:?}");
    // And so is everything when no list is used.
    let (received, _) = tunnel(Decryption::default(), "bank.example").await;
    assert!(received.is_empty(), "{received:?}");
}
