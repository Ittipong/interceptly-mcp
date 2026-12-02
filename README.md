# Proxy App

Desktop HTTP/HTTPS debugging proxy for macOS and Windows, written in Rust.
The proxy engine uses [hudsucker](https://crates.io/crates/hudsucker) and the UI uses [Slint](https://slint.dev).

## What it does

- Captures HTTP and decrypted HTTPS traffic and lists it live (method, status, host, path, time, size).
- Shows request and response headers and bodies. Bodies are decompressed (gzip, deflate, br, zstd)
  and JSON is pretty-printed; binary bodies show a hex preview. The first 2 MB of each body is kept.
- Device setup panel: lets phones on the same Wi-Fi use the proxy, shows the address to enter,
  a QR code for the certificate page, and steps for iPhone, Android, the Android emulator and the
  iOS Simulator (including a button that installs the certificate in running simulators).
- **Map Local**: answers matching requests from a file on disk, without contacting the server.
  Select a request and press **Map Local…** to save its response to a file and add a rule for
  it; edit the file to change what apps get. Rows answered this way are tagged `MAP`.
- **Breakpoints**: pause matching requests before they go to the server and/or responses before
  they reach the app. The Paused panel lets you edit the method, URL, status, headers and body,
  then Continue, Abort (the app gets a 502), or Continue all. Edited responses are tagged `EDIT`.
  Compressed responses are shown decoded and sent on uncompressed. Bodies over 32 MB (after
  decoding) can't be edited; such a message gets a 502 instead. Closing the window lets every
  paused message continue unchanged.

Rules live in the **Rules** panel and are saved to `rules.json` next to the root CA. Patterns
use `*` (anything) and `?` (one character), ignore case, and match both http and https when
they leave out the scheme, e.g. `api.example.com/users*`.

Not built yet: network throttling, setting the system proxy, saving sessions.

## Layout

| Path | What it is |
|---|---|
| `crates/proxy-core` | MITM proxy engine: root CA, forwarding, body capture, certificate pages, one event per request/response/body |
| `crates/proxy-core` › `rules.rs`, `breakpoint.rs` | URL patterns, Map Local and Breakpoint rules, pausing and resuming messages |
| `crates/app` | Desktop window (Slint): request list, filter, headers/body tabs, device setup, rules, paused messages |

## Run

Needs Rust 1.97 or newer.

```bash
cargo run -p proxy-app
```

The proxy listens on `127.0.0.1:8899` (this computer only). Turn on
**Device setup › Let devices on this network use the proxy** to listen on all interfaces;
anyone on that network can then use the proxy, so leave it off on shared Wi-Fi. Other devices
are refused when they ask for this computer's `localhost` (or any loopback or link-local
address), so services that listen only locally stay private.
To start in that mode, set `PROXY_APP_LISTEN=0.0.0.0:8899`.

## HTTPS and the certificate

On first start the app creates a root CA in the user's app data folder and shows its path in
the status bar:

- macOS: `~/Library/Application Support/proxy-app/root-ca.pem`
- Windows: `%APPDATA%\proxy-app\root-ca.pem`

Map Local files made from a response go into the `maps` folder there.

Devices download it from the proxy itself:

- `http://<this computer's IP>:8899/` works without setting a proxy (the QR code opens this).
- `http://cert.proxyapp/` works once the device already uses the proxy (also the Android emulator).

These pages are not shown in the request list. Keep `root-ca.key` private: anyone with it can
impersonate any site to a device that trusts the CA.

To try HTTPS from a terminal without changing system trust:

```bash
curl --proxy http://127.0.0.1:8899 --cacert "$HOME/Library/Application Support/proxy-app/root-ca.pem" https://example.com/
```

## Test

```bash
cargo test --workspace
```

The proxy tests run a local upstream server, so they need no internet access.
