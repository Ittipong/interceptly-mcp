<div align="center">

<img src="assets/icon.svg" width="128" height="128" alt="Interceptly icon">

# Interceptly

**The open-source Proxyman alternative your AI agent can drive.**

## Your AI agent inspects and manipulates API traffic over MCP. Zero clicks.

Web apps on localhost or staging, backend services and the calls between them, mobile apps, terminal scripts.
Tell Claude Code, Cursor or VS Code what to see, mock or break. It sets up the proxy, follows the request and changes it for you.

<sub>After a one-time install, everything else is a prompt.</sub>

![Rust](https://img.shields.io/badge/Rust-1.97%2B-orange?logo=rust)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-blue)
![MCP server](https://img.shields.io/badge/MCP-server-6f42c1)
![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green)

**[Website](https://ittipong.github.io/interceptly-mcp/)** · **[Install](#install)** · **[Every source](#every-source-set-up-by-your-ai)** · **[AI assistants (MCP)](#let-an-ai-assistant-drive-it-mcp)** · **[vs Proxyman](#interceptly-vs-proxyman)**

<sub>Website in: [English](https://ittipong.github.io/interceptly-mcp/) · [ไทย](https://ittipong.github.io/interceptly-mcp/th/) · [中文](https://ittipong.github.io/interceptly-mcp/zh-CN/) · [日本語](https://ittipong.github.io/interceptly-mcp/ja/) · [한국어](https://ittipong.github.io/interceptly-mcp/ko/) · [Español](https://ittipong.github.io/interceptly-mcp/es/) · [Português](https://ittipong.github.io/interceptly-mcp/pt-BR/) · [Deutsch](https://ittipong.github.io/interceptly-mcp/de/) · [Français](https://ittipong.github.io/interceptly-mcp/fr/) · [Tiếng Việt](https://ittipong.github.io/interceptly-mcp/vi/) · [Bahasa Indonesia](https://ittipong.github.io/interceptly-mcp/id/)</sub>

</div>

<p align="center"><a href="https://ittipong.github.io/interceptly-mcp/demo.mp4"><img src="docs/demo.gif" width="880" alt="Claude Code starts four local services through Interceptly, places an order with curl, follows it across the services and names the one that swallowed the error"></a><br><sub>A shortened replay of a real Claude Code session: it starts four services through the proxy, follows one order across them and names the service that swallowed the error (<a href="notes/any-source/e2e/c-backend.txt">every tool call</a>). <a href="https://ittipong.github.io/interceptly-mcp/demo.mp4">MP4</a></sub></p>

## Quick start

1. [Download Interceptly](#install) for macOS, Windows or Linux and open it.
2. Click **MCP**, then **Start**.
3. Connect your AI agent. For Claude Code:

   ```bash
   claude mcp add --transport http interceptly http://127.0.0.1:8900/mcp
   ```

   Cursor, VS Code and Claude Desktop: copy the snippet from the **MCP** panel ([details](#let-an-ai-assistant-drive-it-mcp)).
4. Ask: *"Make /checkout return 500 and show me what the app sends."*

<p align="center"><img src="docs/mcp-flow.svg" width="880" alt="An AI agent drives Interceptly over MCP; traffic from a web app, backend services, a mobile app and a terminal goes through the proxy"></p>

<p align="center"><img src="assets/screenshot.jpg" alt="Interceptly listing requests from a browser, an API gateway, an orders service and a terminal, with a From column and SLOW tags"></p>

## Interceptly vs Proxyman

[Proxyman](https://proxyman.com) is a polished HTTP debugging proxy, and it has an MCP server too.
This table only lists what Proxyman's own documentation and pricing page say (checked 4 December 2026);
anything we could not confirm there is left out.

| | Interceptly | Proxyman |
|---|---|---|
| MCP server for AI agents | ✅ Built in, over HTTP, on macOS, Windows and Linux | ✅ Built in, including a headless mode; the docs describe it for the macOS app ([docs](https://docs.proxyman.com/mcp)) |
| Agent sets up the traffic source | ✅ Opens a browser window, starts local services and commands through the proxy, installs the simulator certificate | ✅ Terminal with proxy variables, guided setup for browsers and Android emulators ([docs](https://docs.proxyman.com/mcp)) |
| Secrets hidden from the AI | ✅ On by default | ✅ "Redact Sensitive Data Before Sending to AI" ([docs](https://docs.proxyman.com/mcp)) |
| License and price | Open source (MIT / Apache-2.0), free | Free to start; perpetual licenses from $89 per seat ([pricing](https://proxyman.com/pricing)) |
| Platforms | macOS, Windows, Linux | macOS, Windows, Linux ([pricing](https://proxyman.com/pricing)) |

Also in Interceptly: one action followed across your local services (`get_trace`), and calls
between local services routed through the proxy without editing `.env` files.

---

## Why Interceptly

- **Every source in one list.** A browser window it opens for you (`localhost` and staging
  included), local backend services and the calls they make to each other and to outside APIs,
  phones and simulators, scripts and `curl`, and staging behind a company proxy. The **From**
  column says who sent it.
- **Your AI assistant does the setup.** Over MCP it starts your services through the proxy without
  changing a file, opens the browser, follows one action across services, and tells you why
  something doesn't show up.
- **Secrets stay out of the AI.** Tokens, cookies, passwords, e-mail addresses and card numbers reach
  the assistant as placeholders. The window still shows everything.
- **One native binary.** No Electron and no web server. It starts instantly and stays light,
  even with thousands of requests in the list.
- **HTTPS included.** Interceptly makes its own root certificate on first run, so you can read
  encrypted traffic from devices that trust it.
- **Phone setup in under a minute.** Scan a QR code to get the certificate. The app shows
  exactly what to type into the phone's Wi-Fi settings.
- **Mock APIs without a mock server.** Map Local answers a request from a file on your disk.
  Edit the file, and the app gets the new response on its next request.
- **Your AI assistant can drive it.** A built-in MCP server lets Claude Code, Cursor or VS Code
  read requests, mock endpoints and edit paused messages, so dev, QA and security work is a prompt away.
- **Focus on your own APIs.** Pin the domains and endpoints you work on, and decrypt HTTPS only for
  the hosts you choose. Everything else passes through untouched.
- **Breakpoints.** Stop a request before it reaches the server, or a response before it reaches
  the app. Change the URL, status, headers or body, then send it on.

## Features

| | |
|---|---|
| 🔍 **Live traffic** | Method, status, host, path, time and size, updated as traffic flows. Filter by method, host or path. |
| 🔓 **HTTPS decryption** | MITM with a local root CA. Certificates for each site are generated on the fly. |
| 📦 **Readable bodies** | gzip, deflate, Brotli and zstd are decompressed. JSON is pretty-printed. Binary bodies get a hex preview. |
| 📱 **Device setup** | Network mode, QR code for the certificate, and steps for iPhone, Android, the Android Emulator and the iOS Simulator. |
| 🗂️ **Map Local** | Answer matching URLs from a file. One click turns a captured response into a mock. |
| ⏸️ **Breakpoints** | Pause requests and/or responses. Edit, continue, abort, or continue all. |
| 📌 **Pins and domains** | A sidebar lists every host with its request count. Pin a domain or an API path (`api.example.com/v1/orders`) to keep it on top, or show pinned traffic only. |
| 🎯 **Selective decryption** | Decrypt HTTPS for every host, or only for the hosts you list. Other hosts are tunnelled untouched and tagged **TUN**. |
| ⏯️ **Start, stop, pause** | Stop the proxy without quitting, or pause recording while traffic keeps flowing. Your AI assistant can do both. |
| 💾 **Saved rules** | Rules are kept between runs in `rules.json`. |
| 🤖 **MCP server** | Claude Code, Cursor, VS Code or Claude Desktop can set up sources, read traffic, add mocks and delays and handle breakpoints for you. |
| 🌐 **Browser window** | A Chrome (or Edge, Brave, Chromium) window with its own kept profile that sends everything, `localhost` included, through the proxy and accepts its certificate without installing it. |
| 🧩 **Local services** | Run a service through the proxy: its calls to other local services go through *routes* and its calls to the internet through the proxy, all labelled with its name. No `.env` or code change. |
| 🧭 **Follow one action** | `get_trace` links the hops of one action by `traceparent`, `X-Request-ID` or `X-Correlation-ID`, or by timing, and spots errors a service swallowed. |
| 🐢 **Delays** | Hold matching requests for a set time and cap the bandwidth, to test loading states, timeouts and slow networks. |
| 🏢 **Upstream proxy** | Send traffic on through a company proxy to reach staging or PPE behind a VPN. |
| 🙈 **Secrets hidden from AI** | MCP answers carry placeholders for secrets and personal data; edits sent back with placeholders get the real values. |

Rows answered by Map Local are tagged **MAP**, rows edited at a breakpoint are tagged **EDIT**, rows
slowed by a delay are tagged **SLOW**, and HTTPS connections that were passed through without
decryption are tagged **TUN**.

## How it works

```mermaid
flowchart LR
    B[Browser window<br/>open_browser] -- its own listener --> P[Interceptly<br/>:8899]
    G[api-gateway] -- ORDERS_URL → route --> P
    A[Phone or simulator] -- proxy setting --> P
    T[Script or curl<br/>run_with_proxy] -- HTTPS_PROXY --> P
    P -- forwards --> O[orders]
    P -- forwards --> S[(Internet, staging)]
    P -. Map Local, delays .-> F[[Answered or slowed here]]
    P --> W[Window and MCP:<br/>who sent what]
    AI((AI assistant)) -- MCP :8900 --> W
```

Every source ends up in the same proxy, so mocks, breakpoints, delays and decryption work the same
for all of them. A *route* is a listener that sends plain requests to one service: when a service is
started with `run_with_proxy`, each setting that points at another local service (`ORDERS_URL=http://localhost:8081`)
is pointed at a route for that run, which is how calls between services are seen even from Go,
which never sends `localhost` through `HTTPS_PROXY`.

For HTTPS, the device opens a tunnel through the proxy. Interceptly answers the TLS handshake with
a certificate for that site, signed by its own root CA. That only works when the device trusts
the CA, which is why each device needs the certificate installed once.

---

## Install

### Download the installer

Get the latest installer from the [Releases page](https://github.com/Ittipong/interceptly-mcp/releases)
(if there is no release yet, [build from source](#build-from-source)):

| System | File |
|---|---|
| macOS, Apple silicon (M1 and later) | `Interceptly_<version>_aarch64.dmg` |
| macOS, Intel | `Interceptly_<version>_x64.dmg` |
| Windows | `Interceptly_<version>_x64-setup.exe` (no admin rights needed) or the `_x64_en-US.msi` |
| Linux (x86-64) | `Interceptly_<version>_amd64.deb` for Debian and Ubuntu, or the `.AppImage` for any distribution |

**macOS:** open the `.dmg` and drag **Interceptly** to **Applications**.
The app is not signed with an Apple Developer ID yet, so the first time macOS says it can't check it.
Click **Done**, open **System Settings › Privacy & Security**, scroll down and click **Open Anyway**
(on macOS 14 and earlier, right-click the app › **Open** › **Open** also works). From a terminal you can also run:

```bash
xattr -dr com.apple.quarantine "/Applications/Interceptly.app"
```

If macOS says the app **"is damaged and can't be opened"**, you have `0.1.0-beta.2` or older, whose app
bundle was not sealed. Download a newer release, or run the command above once.

**Windows:** run the setup `.exe`. If SmartScreen says "Windows protected your PC", click
**More info › Run anyway** (the installer is not code-signed yet).

**Linux:** install the `.deb` (`sudo apt install ./Interceptly_<version>_amd64.deb`), or make the
AppImage executable and run it:

```bash
chmod +x Interceptly_*.AppImage && ./Interceptly_*.AppImage
```

### Build from source

It takes a couple of minutes the first time.

### 1. Install Rust (1.97 or newer)

**macOS**

```bash
xcode-select --install
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

**Linux** (Debian/Ubuntu package names; other distributions have the same libraries)

```bash
sudo apt install build-essential pkg-config libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-dev libgtk-3-dev libwayland-dev
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

**Windows**

Install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
with the "Desktop development with C++" workload, then
[rustup-init.exe](https://rustup.rs).

Already have Rust? Update it:

```bash
rustup update stable
```

### 2. Build and run

```bash
git clone https://github.com/Ittipong/interceptly-mcp.git
```

```bash
cd interceptly-mcp
```

```bash
cargo run --release -p interceptly
```

The window opens and the proxy listens on **`127.0.0.1:8899`** (this computer only).
The finished binary is at `target/release/interceptly` (`interceptly.exe` on Windows).

### 3. Check that it works

From a terminal on the same computer:

```bash
curl -x http://127.0.0.1:8899 http://example.com/
```

The request shows up in the list. To check HTTPS without changing any trust settings
(macOS path shown):

```bash
curl -x http://127.0.0.1:8899 --cacert "$HOME/Library/Application Support/interceptly/root-ca.pem" https://example.com/
```

### Where Interceptly keeps its files

| | macOS | Windows | Linux |
|---|---|---|---|
| Folder | `~/Library/Application Support/interceptly/` | `%APPDATA%\interceptly\` | `~/.local/share/interceptly/` |
| `root-ca.pem` | Root certificate, installed on devices | same | same |
| `root-ca.key` | Its private key. **Keep it private.** | same | same |
| `rules.json` | Map Local and Breakpoint rules | same | same |
| `maps/` | Files made with **Map Local…** and by AI assistants | same | same |
| `domains.json` | Pinned domains and APIs, and which hosts are decrypted | same | same |
| `mcp-token` | Access key for AI assistants, only if you turn one on (readable by you only) | same | same |
| `mcp.json` | MCP server settings | same | same |

The certificate path is also shown in the window's status bar.

---

## Every source, set up by your AI

Connect your assistant once ([MCP](#let-an-ai-assistant-drive-it-mcp)), then ask in plain words.
Each source has one tool; nothing in your project or system settings is changed.

| Source | Ask for | Tool | What happens |
|---|---|---|---|
| Web page, local or deployed | *"Open http://localhost:5173 in the debug browser"* | `open_browser` | A browser window of its own, profile kept between runs, everything through the proxy (`localhost` too), listed as **browser**. HTTPS works without installing the certificate. |
| Local services | *"Set up the backend in ~/code/shop and start everything through the proxy"* | `backend_setup`, `run_with_proxy` | Finds the services, ports, start commands and which settings point at each other, writes `.interceptly.yml`, then runs each one with routes for its local calls and the proxy for the rest. Already running? `replace_running` restarts it on the same port. |
| Phone, simulator, emulator | *"Set up the iOS Simulator"* | `device_setup`, `install_simulator_certificate` | As before: see [Set up a device](#set-up-a-device). |
| Terminal and scripts | *"Run `npm test` through the proxy"* | `run_with_proxy` | `HTTPS_PROXY` and the certificate settings for Node, Python, curl and OpenSSL tools. `print_only` gives shell lines to run it yourself. |
| Staging or PPE behind a VPN | *"Use the company proxy proxy.corp.example:3128"* | `set_upstream_proxy` | The proxy's own connections go through it; this computer's services stay direct. |
| Anything missing | *"Why don't I see the calls from orders?"* | `diagnose` | Checks the proxy, recording, held breakpoints, commands that exited, decryption, rules, a company proxy the Mac uses, Go and Node limits, and recent failures, and says how to fix each one (`fix: true` applies the safe fixes). |

Then: *"Follow that checkout across the services"* (`get_trace`), *"make inventory 2 seconds slow"*
(`add_delay`), *"return 409 from /reserve"* (`add_mock`).

[`examples/shop`](examples/shop) has four small services (Node and Go) to try it on.

**`.interceptly.yml`** is what `backend_setup` writes: services, ports, start commands and the settings that
point at other services. No secrets, so you can commit it for your team:

```yaml
version: 1
services:
  api-gateway:
    dir: api-gateway
    port: 3000
    run: npm run dev
    calls:
      ORDERS_URL: http://localhost:8081
  orders:
    dir: orders
    port: 8081
    run: make run
    calls:
      INVENTORY_URL: http://localhost:8082
```

**Good to know**

- Services keep their usual ports. A URL written into the code (not read from a setting) can't be
  routed; its calls go direct and are not seen.
- `make`: the routed settings are passed in `MAKEFLAGS`, so a Makefile that does `-include .env`
  can't override them.
- Go on macOS only trusts certificates in the keychain, so a Go service's HTTPS calls to the internet
  go direct until you ask for `trust_certificate` (macOS asks for your password once). Its calls to
  other local services are seen either way.
- Node sends `fetch()` through the proxy from Node 24; the `http`/`https` modules (axios, got) from
  Node 24.5 or 22.21.
- Commands started for the assistant stop when the app quits. If the app is killed, they keep
  running; the next `run_with_proxy` with `replace_running` takes their port back.
- Through an upstream proxy, everything is tunnelled with `CONNECT` (plain HTTP too). Hosts left
  encrypted and WebSockets still connect directly.

## Set up a device

Pick your device. Each needs two things:

1. **Send traffic to the proxy.** Point the device's HTTP proxy at Interceptly.
2. **Trust the certificate.** Needed for HTTPS only.

| Device | Proxy address | Network mode needed? |
|---|---|---|
| [iOS Simulator](#ios-simulator-macos) | The Mac's own proxy setting, `127.0.0.1:8899` | No |
| [Android Emulator](#android-emulator) | `10.0.2.2:8899` | No |
| [Real iPhone / iPad](#real-iphone-or-ipad) | Your computer's IP, port `8899` | **Yes** |
| [Real Android phone](#real-android-phone) | Your computer's IP, port `8899` | **Yes** |

> **Network mode.** Real devices connect over Wi-Fi, so the proxy must accept connections from
> the network. In the app, open **Device setup** and tick
> **Let devices on this network use the proxy**. The panel then shows the address to enter and a
> QR code for the certificate. Turn it off again on shared or public Wi-Fi.
> The first time, macOS may ask whether to allow incoming connections. Choose **Allow**.

### iOS Simulator (macOS)

The simulator has no proxy setting of its own. It uses the Mac's network settings.

**1. Point the Mac at the proxy**

System Settings › Network › Wi-Fi (or your active network) › Details… › Proxies. Turn on
**Web proxy (HTTP)** and **Secure web proxy (HTTPS)** with server `127.0.0.1` and port `8899`.

Or from the terminal (use `Ethernet` or your service name instead of `Wi-Fi` if needed):

```bash
networksetup -setwebproxy Wi-Fi 127.0.0.1 8899 && networksetup -setsecurewebproxy Wi-Fi 127.0.0.1 8899
```

Not sure which service is active? `route get default | grep interface` names the interface (e.g.
`en0`), and `networksetup -listallhardwareports` maps it to a service name. Hosts in the
service's **Bypass proxy settings** list (`networksetup -getproxybypassdomains Wi-Fi`) skip the
proxy and won't show up.

> While this is on, all of the Mac's traffic goes through Interceptly, not only the
> simulator's. Mac apps that don't trust the proxy's certificate fail on HTTPS hosts while they are
> decrypted. To keep the Mac working, decrypt only the hosts you're debugging: tick
> **Decrypt HTTPS only for chosen domains** in the domain sidebar and switch those hosts to **TLS**
> (or ask your AI assistant to use `set_decryption`). Everything else is passed through untouched.
>
> `-setwebproxy` overwrites any proxy server you had set before. Note it first with
> `networksetup -getwebproxy Wi-Fi` and `networksetup -getsecurewebproxy Wi-Fi` if you want it back.
> When you're done, turn it off:
>
> ```bash
> networksetup -setwebproxystate Wi-Fi off && networksetup -setsecurewebproxystate Wi-Fi off
> ```

**2. Install the certificate**

Boot the simulator, then in Interceptly open **Device setup** and press
**Install certificate in running simulators**. Or run:

```bash
xcrun simctl keychain booted add-root-cert "$HOME/Library/Application Support/interceptly/root-ca.pem"
```

The simulator doesn't need a restart: Safari loads HTTPS pages without a warning right away.
Apps that were already open may keep old connections, so relaunch them. Installing again is
harmless. The certificate stays until you erase the simulator, and each simulator needs it once.

**3. Try it.** Open Safari in the simulator and go to any HTTPS site. It shows up in the list
with its body decrypted. You can also open a page from the terminal:
`xcrun simctl openurl booted https://example.com`.

Checked with Xcode 26.1.1 on iOS 18.5 (iPhone 16) and iOS 26.1 (iPhone 17). Safari on iOS 26
reports `iPhone OS 18_7` in its user agent, so don't rely on the user agent to tell versions apart.

### Android Emulator

The emulator reaches your computer at the special address `10.0.2.2`, so network mode is not needed.

**1. Set the proxy.** Use one of these:

- In the emulator: Settings › Network & internet › Internet › the Wi-Fi network (e.g.
  *AndroidWifi*) › ✏️ › Advanced › Proxy: **Manual**, hostname `10.0.2.2`, port `8899`.
- Or in the emulator window: **⋯ (Extended controls)** › Settings › Proxy › Manual proxy
  configuration: host `127.0.0.1`, port `8899`.
- Or start it from the command line:

  ```bash
  emulator -avd <your_avd_name> -http-proxy http://127.0.0.1:8899
  ```

**2. Get the certificate.** Open Chrome in the emulator and go to **`http://cert.debugproxy/`**.
Tap the download link.

**3. Install it.** Settings › Security & privacy › More security settings › Encryption &
credentials › Install a certificate › **CA certificate** › Install anyway › choose the
downloaded file. Menu names differ slightly between Android versions. If you can't find it,
search Settings for "CA certificate".

**4. Let your app trust it.** See [Android apps and user certificates](#android-apps-and-user-certificates).

### Real iPhone or iPad

**1. Turn on network mode** in Interceptly (**Device setup**). Note the **Server** and **Port** shown,
e.g. `192.168.1.20` and `8899`.

**2. Join the same Wi-Fi** as your computer.

**3. Set the proxy.** Settings › Wi-Fi › tap ⓘ next to the network › Configure Proxy ›
**Manual**. Enter the server and port from step 1, then tap Save.

**4. Download the certificate.** Scan the QR code in **Device setup** with the Camera, or open
`http://<server>:8899/` **in Safari**. Other browsers can't install profiles. Tap
**Allow** when asked to download a configuration profile.

**5. Install the profile.** Settings › General › VPN & Device Management › **Interceptly Root CA** ›
Install. On recent iOS there's also a shortcut at the top of Settings: *Profile Downloaded*.

**6. Trust it (easy to miss).** Settings › General › About › Certificate Trust Settings ›
turn on **Interceptly Root CA**.

**7. Try it.** Open any HTTPS site in Safari. It shows up in the list.

### Real Android phone

**1. Turn on network mode** in Interceptly (**Device setup**). Note the **Server** and **Port**.

**2. Join the same Wi-Fi** as your computer.

**3. Set the proxy.** Settings › Network & internet › Internet › tap the network › ✏️ (or long-press › Modify)
› Advanced options › Proxy: **Manual**. Enter the server and port, then save.

**4. Download the certificate.** Scan the QR code in **Device setup**, or open
`http://<server>:8899/` in Chrome, and tap the download link.

**5. Install it.** Settings › Security & privacy › More security settings › Encryption &
credentials › Install a certificate › **CA certificate** › choose the downloaded file.
Opening the file from the browser is not enough on Android 11 and later.

**6. Let your app trust it.** See the next section.

### Android apps and user certificates

Since Android 7, apps ignore certificates the user installed unless the app opts in. Browsers
such as Chrome accept them, but **your own app needs this in its debug build**:

`android/app/src/main/res/xml/network_security_config.xml`

```xml
<?xml version="1.0" encoding="utf-8"?>
<network-security-config>
    <debug-overrides>
        <trust-anchors>
            <certificates src="user" />
        </trust-anchors>
    </debug-overrides>
</network-security-config>
```

`AndroidManifest.xml`

```xml
<application
    android:networkSecurityConfig="@xml/network_security_config"
    ... >
```

`debug-overrides` applies to debuggable builds only, so release builds are unaffected.

### Flutter apps

Dart's `HttpClient`, which `package:http` and `dio` use by default, **ignores the device's proxy
setting**. On Android it also ignores user-installed certificates. Point it at the proxy yourself,
in debug builds only:

```dart
import 'dart:io';
import 'package:flutter/foundation.dart';

class DebugProxy extends HttpOverrides {
  DebugProxy(this.address); // e.g. '192.168.1.20:8899', or '10.0.2.2:8899' on the emulator
  final String address;

  @override
  HttpClient createHttpClient(SecurityContext? context) {
    return super.createHttpClient(context)
      ..findProxy = (uri) => 'PROXY $address; DIRECT'
      // Debug only: accept Interceptly's certificates.
      ..badCertificateCallback = (cert, host, port) => kDebugMode;
  }
}

void main() {
  if (kDebugMode) HttpOverrides.global = DebugProxy('192.168.1.20:8899');
  runApp(const MyApp());
}
```

React Native, native iOS (`URLSession`) and native Android (OkHttp) use the system proxy, so they
need only the steps above.

### When you're done

- **Turn off the device proxy.** Otherwise the device loses internet when Interceptly isn't running.
- **Optionally remove the certificate:**
  - iPhone: Settings › General › VPN & Device Management › the profile › Remove.
  - Android: Encryption & credentials › User credentials › remove.
  - Simulator: Device › Erase All Content and Settings.

---

## Using Map Local and Breakpoints

**Mock a response**

1. Select a request and press **Map Local…**.
2. Interceptly saves the response to a file in `maps/` and adds a rule for that URL.
3. Edit the file. The next matching request gets the file's contents and never reaches the server.

Removing a rule also deletes its file when the file is in `maps/` and no other rule uses it.
Files you picked yourself from elsewhere are never deleted.

**Pause and edit**

1. Select a request and press **Breakpoint**, or add a pattern in **Rules**.
2. The next matching request pauses, and the **Paused** panel opens.
3. Change the method, URL, status, headers or body, then press **Continue**, **Abort** (the app
   gets a 502), or **Continue all**.

**Patterns**

- `*` matches anything, and `?` matches one character.
- Case is ignored.
- Without `http://` or `https://`, a pattern matches both, e.g. `api.example.com/users*`.

**Notes**

- Compressed responses are shown decoded and sent on uncompressed.
- Bodies over 32 MB can't be edited.
- Closing the window lets every paused message continue unchanged.

---

## Let an AI assistant drive it (MCP)

Interceptly has a built-in [Model Context Protocol](https://modelcontextprotocol.io) server.
Connect your AI coding assistant once and it can watch requests while you use the app, read headers
and bodies, mock server answers and edit messages at breakpoints, without you setting up rules by hand.

1. Click **MCP** in the toolbar, then **Start**. Tick **Start when Interceptly opens** to keep it on.
2. Pick your assistant (**Claude Code**, **Cursor**, **VS Code** or **Claude Desktop**), click **Copy** and
   paste where the panel says. For Claude Code that is one terminal command:

   ```bash
   claude mcp add --scope user --transport http interceptly http://127.0.0.1:8900/mcp
   ```

3. Ask it things like:
   - *"Start the services in ~/code/shop through the proxy, place an order and tell me which service fails."*
   - *"Open staging.example.com in the debug browser and show me what the login page calls."*
   - *"Make /search 3 seconds slow so QA can check the spinner."*
   - *"Watch the login request while I sign in on the simulator and tell me why it fails."*
   - *"Mock GET /v1/profile to return a 500 so I can check the error screen."*
   - *"Pause the next /checkout response and change the total to 0."*
   - *"Help me set up my Android phone to use this proxy."*
   - *"Only show me api.example.com and decrypt nothing else."*

| Tools | What they do |
|---|---|
| `get_status`, `device_setup`, `install_simulator_certificate` | Where the proxy listens, how to point a device at it, and whether a newer version is out |
| `set_proxy_running`, `set_recording` | Stop or start the proxy, pause or resume listing new requests |
| `list_requests`, `get_request`, `wait_for_request` | Find requests by host, method, status, URL or body text; full headers, decoded bodies and a curl command |
| `clear_requests`, `set_ui_filter` | Tidy the list, show the developer what the assistant is looking at |
| `add_mock`, `mock_from_request` | Answer an endpoint with a chosen status and body, or start from a captured response |
| `add_breakpoint`, `wait_for_pause`, `list_paused`, `resume_paused`, `abort_paused`, `resume_all_paused` | Pause, edit and release live requests and responses |
| `list_rules`, `set_rule_enabled`, `remove_rule` | Manage mocks and breakpoints |
| `list_domains`, `pin_domains` | See every host with its count, pin or unpin domains and APIs. `list_requests` and `wait_for_request` take `pinned_only` |
| `set_decryption` | Decrypt HTTPS for all hosts, or only for listed ones. Mocks and breakpoints warn when their host isn't decrypted |
| `open_browser` | A browser window of its own that sends everything, `localhost` included, through the proxy |
| `backend_setup` | Find a project's services, ports, start commands and calls between them; write `.interceptly.yml` |
| `run_with_proxy`, `list_processes`, `stop_process` | Run a service, script or curl through the proxy with routes for its local calls; read its output; stop it |
| `get_trace` | Follow one action across services by trace or request id, or by timing, with errors a service swallowed |
| `add_delay` | Slow matching requests, optionally capping bandwidth |
| `set_upstream_proxy` | Send outgoing traffic through a company proxy |
| `trust_certificate` | macOS: trust the proxy's certificate for this user, for Go and other programs that use only the system's trust |
| `diagnose` | Why traffic is missing or failing, with the fix for each problem |

`list_requests` and `wait_for_request` also filter by `source` (`browser`, a service name, `terminal`, ...).

Secrets and personal data (tokens, cookies, passwords, e-mail addresses, card numbers, JWTs with their
expiry and issuer kept) reach the assistant as placeholders like `[hidden:token:7f3a2c]`. The same value
always gets the same placeholder, and a placeholder sent back in a breakpoint edit to the same server
becomes the real value again. Only you can switch this off, with **Show secrets and personal data to the
assistant** in the MCP panel.

The server listens on `127.0.0.1` only (port 8900, or the next free one), even in network mode, and
checks `Host` and `Origin` so web pages cannot reach it. No access key is needed by default. If other
people use your computer, tick **Require an access key** in the panel; the copied snippets then include
it, and **New access key** replaces it. An assistant cannot turn network mode on, and its mocks are
always saved inside the app's `maps/` folder.

---

## Troubleshooting

| Problem | Try this |
|---|---|
| Phone can't connect at all | Same Wi-Fi as the computer? Network mode on? macOS firewall allowed it? Some office and café Wi-Fi block devices from talking to each other. Try a phone hotspot. |
| Wrong IP shown, e.g. `100.x.x.x` | That's a VPN interface. Use the computer's Wi-Fi IP, or turn the VPN off. |
| HTTPS sites show certificate errors | The certificate isn't trusted yet. On iPhone, check step 6 (Certificate Trust Settings). |
| Browser works, but my Android app shows nothing or fails | Add the [network security config](#android-apps-and-user-certificates). |
| Flutter app traffic doesn't appear | Dart ignores the system proxy. See [Flutter apps](#flutter-apps). |
| One specific app always fails over HTTPS | It probably uses certificate pinning, which no debugging proxy can get around without changing the app. |
| "Could not switch" when turning on network mode | Another program is using port 8899. Close it, or start with `INTERCEPTLY_LISTEN=0.0.0.0:9000`. |
| Device has no internet after testing | Turn the proxy off in its Wi-Fi settings. |

## Security

- **`root-ca.key` can impersonate any website** to a device that trusts the certificate.
  Keep it private, never commit it, and remove the certificate from devices you no longer test on.
- **Network mode lets anyone on the same network use the proxy.** Use it on networks you trust.
  Requests from other devices to this computer's loopback or link-local addresses (`localhost`,
  `127.0.0.1`, `169.254.x.x`, …) are refused, so services that listen only locally stay private.
  This holds against DNS rebinding too (a name that answers with a public address when checked
  and `127.0.0.1` a moment later): the proxy's own DNS lookup refuses local addresses for every
  name another device has asked for, and tunnels (`CONNECT`) and `ws://` connections are sent to
  the exact address that was checked. Still, don't leave network mode on with untrusted devices around.
- **The MCP server gives AI assistants your captured traffic**, which can include tokens and cookies.
  Only add it to assistants you trust. It only accepts connections from this computer, and checks `Host` and `Origin`
  so web pages cannot reach it. Any program running as you can reach it, so turn on
  **Require an access key** if you share the computer.
- **`run_with_proxy` runs commands for the assistant**, in your login shell, as you. Only connect
  assistants you trust, and read what they ask to run (the tool is marked destructive, so assistants
  ask first). Settings that make programs load extra code (`LD_PRELOAD`, `DYLD_*`, `NODE_OPTIONS`, ...)
  are refused. Untick **Let the assistant run commands through the proxy** in the MCP panel to turn it off.
- **Secrets are hidden from assistants by default** (see [MCP](#let-an-ai-assistant-drive-it-mcp)). Searches
  run on the hidden form, so a search can't be used to guess a value.
- **`trust_certificate` makes your Mac trust the proxy's certificate** for every program you run. Undo it
  with `trust_certificate` and `remove: true` when you no longer need it.
- Rules and captured traffic stay on your computer. Nothing is sent anywhere else unless you connect an AI assistant, which then sees what its tools return.
- **New versions.** Once a day at most, the app asks the GitHub API for this repository's releases
  and shows a notice when a newer version is out (a beta build also hears about newer betas). That
  request is all it sends: no telemetry, no identifiers. It never downloads or installs anything.
  Untick **Check for new versions** in the status bar to turn it off. Offline, it stays quiet.

---

## For developers

| Path | What it is |
|---|---|
| `crates/interceptly-core` | Proxy engine: root CA, forwarding, body capture and decoding, certificate pages, events |
| `crates/interceptly-core/src/rules.rs` | URL patterns, Map Local and Breakpoint rules |
| `crates/interceptly-core/src/breakpoint.rs` | Pausing and resuming messages |
| `crates/app` | Desktop window (Slint): list, details, device setup, rules, paused messages |
| `crates/app/src/mcp` | MCP server and its tools for AI assistants |
| `crates/interceptly-core/src/upstream.rs` | Sending traffic on through a company proxy |
| `crates/app/src/launch` | The browser window, commands run through the proxy, routes and their settings |
| `crates/app/src/redact.rs` | Hiding secrets and personal data from assistants |
| `crates/app/src/trace.rs`, `project.rs` | `get_trace` and `.interceptly.yml` |
| `crates/app/src/update.rs` | The once-a-day check for a newer version on GitHub |
| `examples/shop` | Four small local services (Node, Go) to try every source on |
| `notes/any-source` | Decisions behind this version and end-to-end runs through Claude Code |

Built on [hudsucker](https://crates.io/crates/hudsucker) (MITM proxy), [Slint](https://slint.dev)
(native UI) and [rcgen](https://crates.io/crates/rcgen) (certificates).

Run the tests. They use a local test server and need no internet:

```bash
cargo test --workspace
```

Build the installers on your own machine (macOS gives `.app` + `.dmg`, Windows a setup `.exe` + `.msi`,
Linux a `.deb` + `.AppImage`, in `target/installers/`):

```bash
cargo install cargo-packager --locked
```

```bash
cargo build --release -p interceptly && cd crates/app && cargo packager --release
```

The [Installers workflow](.github/workflows/installers.yml) builds them for macOS (Apple silicon and Intel),
Windows and Linux. Run it by hand from the Actions tab, or push a tag like `v0.2.0` to get a draft release with
the files attached.

Redraw the screenshot and the demo clip from real traffic (no screen needed; the window is drawn with
Slint's software renderer):

```bash
python3 site/screenshot/scene.py --select-url /orders --hosts localhost > scene.json   # app running, MCP on
cargo run -p interceptly --example screenshot -- scene.json shot.ppm
FRAMES=/folder/with/app0-5.png sh site/demo/render.sh
```

`INTERCEPTLY_DATA_DIR` runs a second copy with its own certificate, rules and settings.

Start listening on another address:

```bash
INTERCEPTLY_LISTEN=0.0.0.0:8899 cargo run -p interceptly
```

## Roadmap

- [x] HTTP/HTTPS capture with readable bodies
- [x] Device setup with QR code, iOS Simulator certificate install
- [x] Map Local and Breakpoints
- [x] MCP server for AI assistants
- [x] Pinned domains and APIs, selective HTTPS decryption
- [x] Network throttling: delays and bandwidth caps
- [x] Every source: browser window, local services and the calls between them, scripts, upstream proxy
- [x] Secrets hidden from AI assistants
- [ ] Redirect URLs written into code (no setting) to routes
- [ ] Set and restore the system proxy with one click
- [ ] Save and reopen sessions (HAR export)
- [x] Installers for macOS (.dmg), Windows (.exe, .msi) and Linux (.deb, .AppImage)
- [x] Start/stop the proxy and pause recording
- [ ] Code-signed and notarized builds

## Support the project

Interceptly is free and open source. If it saves you time, you can buy me a coffee:

<a href="https://www.buymeacoffee.com/ittipongit7"><img src="https://cdn.buymeacoffee.com/buttons/v2/default-yellow.png" alt="Buy Me a Coffee" height="48"></a>

Stars, bug reports and pull requests help too.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
