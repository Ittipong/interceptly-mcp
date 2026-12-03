<div align="center">

<img src="assets/icon.svg" width="128" height="128" alt="Mobile Debug Proxy icon">

# Mobile Debug Proxy

**See every request your app makes. Change any response without touching the server.**

A free, open-source HTTP/HTTPS debugging proxy for iOS, Android and Flutter developers.
Native app for macOS, Windows and Linux, built in Rust.
Made for mobile and web developers who want to watch traffic from an iPhone, Android phone,
simulator or browser, fake API responses, and pause requests to edit them on the fly.

![Rust](https://img.shields.io/badge/Rust-1.97%2B-orange?logo=rust)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-blue)
![UI](https://img.shields.io/badge/UI-Slint-6f42c1)
![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green)

<a href="https://www.buymeacoffee.com/ittipongit7"><img src="https://cdn.buymeacoffee.com/buttons/v2/default-yellow.png" alt="Buy Me a Coffee" height="40"></a>

**[Website](https://ittipong.github.io/mobile-debug-proxy/)** · **[Install](#install)** · **[Set up a device](#set-up-a-device)** · **[AI assistants (MCP)](#let-an-ai-assistant-drive-it-mcp)**

<sub>Website in: [English](https://ittipong.github.io/mobile-debug-proxy/) · [ไทย](https://ittipong.github.io/mobile-debug-proxy/th/) · [中文](https://ittipong.github.io/mobile-debug-proxy/zh-CN/) · [日本語](https://ittipong.github.io/mobile-debug-proxy/ja/) · [한국어](https://ittipong.github.io/mobile-debug-proxy/ko/) · [Español](https://ittipong.github.io/mobile-debug-proxy/es/) · [Português](https://ittipong.github.io/mobile-debug-proxy/pt-BR/) · [Deutsch](https://ittipong.github.io/mobile-debug-proxy/de/) · [Français](https://ittipong.github.io/mobile-debug-proxy/fr/) · [Tiếng Việt](https://ittipong.github.io/mobile-debug-proxy/vi/) · [Bahasa Indonesia](https://ittipong.github.io/mobile-debug-proxy/id/)</sub>

</div>

<p align="center"><img src="docs/mcp-flow.svg" width="880" alt="An AI assistant asks Mobile Debug Proxy over MCP for the checkout request, reads it, then mocks checkout with a 500 that the phone shows"></p>

<p align="center"><b>Ask your AI assistant. It watches the traffic, finds the bug and sets up the mock. You don't click a thing.</b></p>

<p align="center"><img src="assets/screenshot.jpg" alt="Mobile Debug Proxy listing HTTPS requests with a pretty-printed JSON response"></p>

---

## Why Mobile Debug Proxy

- **One native binary.** No Electron and no web server. It starts instantly and stays light,
  even with thousands of requests in the list.
- **HTTPS included.** Mobile Debug Proxy makes its own root certificate on first run, so you can read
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
| 🤖 **MCP server** | Claude Code, Cursor, VS Code or Claude Desktop can read traffic, add mocks and handle breakpoints for you. |

Rows answered by Map Local are tagged **MAP**, rows edited at a breakpoint are tagged **EDIT**, and
HTTPS connections that were passed through without decryption are tagged **TUN**.

## How it works

```mermaid
flowchart LR
    A[App on phone,<br/>simulator or browser] -- HTTP / HTTPS --> P[Mobile Debug Proxy<br/>:8899]
    P -- forwards --> S[(Real server)]
    P -. Map Local .-> F[[File on disk]]
    P -. Breakpoint .-> U((You edit it))
    P --> W[Window: list,<br/>headers, bodies]
```

For HTTPS, the device opens a tunnel through the proxy. Mobile Debug Proxy answers the TLS handshake with
a certificate for that site, signed by its own root CA. That only works when the device trusts
the CA, which is why each device needs the certificate installed once.

---

## Install

### Download the installer

Get the latest installer from the [Releases page](https://github.com/Ittipong/mobile-debug-proxy/releases)
(if there is no release yet, [build from source](#build-from-source)):

| System | File |
|---|---|
| macOS, Apple silicon (M1 and later) | `Mobile.Debug.Proxy_<version>_aarch64.dmg` |
| macOS, Intel | `Mobile.Debug.Proxy_<version>_x64.dmg` |
| Windows | `Mobile.Debug.Proxy_<version>_x64-setup.exe` (no admin rights needed) or the `_x64_en-US.msi` |
| Linux (x86-64) | `mobile-debug-proxy_<version>_amd64.deb` for Debian and Ubuntu, or the `.AppImage` for any distribution |

**macOS:** open the `.dmg` and drag **Mobile Debug Proxy** to **Applications**.
The app is not signed with an Apple Developer ID yet, so the first time macOS says it can't check it.
Click **Done**, open **System Settings › Privacy & Security**, scroll down and click **Open Anyway**
(on macOS 14 and earlier, right-click the app › **Open** › **Open** also works). From a terminal you can also run:

```bash
xattr -dr com.apple.quarantine "/Applications/Mobile Debug Proxy.app"
```

If macOS says the app **"is damaged and can't be opened"**, you have `0.1.0-beta.2` or older, whose app
bundle was not sealed. Download a newer release, or run the command above once.

**Windows:** run the setup `.exe`. If SmartScreen says "Windows protected your PC", click
**More info › Run anyway** (the installer is not code-signed yet).

**Linux:** install the `.deb` (`sudo apt install ./mobile-debug-proxy_<version>_amd64.deb`), or make the
AppImage executable and run it:

```bash
chmod +x mobile-debug-proxy_*.AppImage && ./mobile-debug-proxy_*.AppImage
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
git clone https://github.com/Ittipong/mobile-debug-proxy.git
```

```bash
cd mobile-debug-proxy
```

```bash
cargo run --release -p mobile-debug-proxy
```

The window opens and the proxy listens on **`127.0.0.1:8899`** (this computer only).
The finished binary is at `target/release/mobile-debug-proxy` (`mobile-debug-proxy.exe` on Windows).

### 3. Check that it works

From a terminal on the same computer:

```bash
curl -x http://127.0.0.1:8899 http://example.com/
```

The request shows up in the list. To check HTTPS without changing any trust settings
(macOS path shown):

```bash
curl -x http://127.0.0.1:8899 --cacert "$HOME/Library/Application Support/mobile-debug-proxy/root-ca.pem" https://example.com/
```

### Where Mobile Debug Proxy keeps its files

| | macOS | Windows | Linux |
|---|---|---|---|
| Folder | `~/Library/Application Support/mobile-debug-proxy/` | `%APPDATA%\mobile-debug-proxy\` | `~/.local/share/mobile-debug-proxy/` |
| `root-ca.pem` | Root certificate, installed on devices | same | same |
| `root-ca.key` | Its private key. **Keep it private.** | same | same |
| `rules.json` | Map Local and Breakpoint rules | same | same |
| `maps/` | Files made with **Map Local…** and by AI assistants | same | same |
| `domains.json` | Pinned domains and APIs, and which hosts are decrypted | same | same |
| `mcp-token` | Access key for AI assistants, only if you turn one on (readable by you only) | same | same |
| `mcp.json` | MCP server settings | same | same |

The certificate path is also shown in the window's status bar.

---

## Set up a device

Pick your device. Each needs two things:

1. **Send traffic to the proxy.** Point the device's HTTP proxy at Mobile Debug Proxy.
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

> While this is on, all of the Mac's traffic goes through Mobile Debug Proxy, not only the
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

Boot the simulator, then in Mobile Debug Proxy open **Device setup** and press
**Install certificate in running simulators**. Or run:

```bash
xcrun simctl keychain booted add-root-cert "$HOME/Library/Application Support/mobile-debug-proxy/root-ca.pem"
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

**1. Turn on network mode** in Mobile Debug Proxy (**Device setup**). Note the **Server** and **Port** shown,
e.g. `192.168.1.20` and `8899`.

**2. Join the same Wi-Fi** as your computer.

**3. Set the proxy.** Settings › Wi-Fi › tap ⓘ next to the network › Configure Proxy ›
**Manual**. Enter the server and port from step 1, then tap Save.

**4. Download the certificate.** Scan the QR code in **Device setup** with the Camera, or open
`http://<server>:8899/` **in Safari**. Other browsers can't install profiles. Tap
**Allow** when asked to download a configuration profile.

**5. Install the profile.** Settings › General › VPN & Device Management › **Mobile Debug Proxy Root CA** ›
Install. On recent iOS there's also a shortcut at the top of Settings: *Profile Downloaded*.

**6. Trust it (easy to miss).** Settings › General › About › Certificate Trust Settings ›
turn on **Mobile Debug Proxy Root CA**.

**7. Try it.** Open any HTTPS site in Safari. It shows up in the list.

### Real Android phone

**1. Turn on network mode** in Mobile Debug Proxy (**Device setup**). Note the **Server** and **Port**.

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
      // Debug only: accept Mobile Debug Proxy's certificates.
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

- **Turn off the device proxy.** Otherwise the device loses internet when Mobile Debug Proxy isn't running.
- **Optionally remove the certificate:**
  - iPhone: Settings › General › VPN & Device Management › the profile › Remove.
  - Android: Encryption & credentials › User credentials › remove.
  - Simulator: Device › Erase All Content and Settings.

---

## Using Map Local and Breakpoints

**Mock a response**

1. Select a request and press **Map Local…**.
2. Mobile Debug Proxy saves the response to a file in `maps/` and adds a rule for that URL.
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

Mobile Debug Proxy has a built-in [Model Context Protocol](https://modelcontextprotocol.io) server.
Connect your AI coding assistant once and it can watch requests while you use the app, read headers
and bodies, mock server answers and edit messages at breakpoints, without you setting up rules by hand.

1. Click **MCP** in the toolbar, then **Start**. Tick **Start when Mobile Debug Proxy opens** to keep it on.
2. Pick your assistant (**Claude Code**, **Cursor**, **VS Code** or **Claude Desktop**), click **Copy** and
   paste where the panel says. For Claude Code that is one terminal command:

   ```bash
   claude mcp add --scope user --transport http mobile-debug-proxy http://127.0.0.1:8900/mcp
   ```

3. Ask it things like:
   - *"Watch the login request while I sign in on the simulator and tell me why it fails."*
   - *"Mock GET /v1/profile to return a 500 so I can check the error screen."*
   - *"Pause the next /checkout response and change the total to 0."*
   - *"Help me set up my Android phone to use this proxy."*
   - *"Only show me api.example.com and decrypt nothing else."*

| Tools | What they do |
|---|---|
| `get_status`, `device_setup`, `install_simulator_certificate` | Where the proxy listens and how to point a device at it |
| `set_proxy_running`, `set_recording` | Stop or start the proxy, pause or resume listing new requests |
| `list_requests`, `get_request`, `wait_for_request` | Find requests by host, method, status, URL or body text; full headers, decoded bodies and a curl command |
| `clear_requests`, `set_ui_filter` | Tidy the list, show the developer what the assistant is looking at |
| `add_mock`, `mock_from_request` | Answer an endpoint with a chosen status and body, or start from a captured response |
| `add_breakpoint`, `wait_for_pause`, `list_paused`, `resume_paused`, `abort_paused`, `resume_all_paused` | Pause, edit and release live requests and responses |
| `list_rules`, `set_rule_enabled`, `remove_rule` | Manage mocks and breakpoints |
| `list_domains`, `pin_domains` | See every host with its count, pin or unpin domains and APIs. `list_requests` and `wait_for_request` take `pinned_only` |
| `set_decryption` | Decrypt HTTPS for all hosts, or only for listed ones. Mocks and breakpoints warn when their host isn't decrypted |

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
| "Could not switch" when turning on network mode | Another program is using port 8899. Close it, or start with `MOBILE_DEBUG_PROXY_LISTEN=0.0.0.0:9000`. |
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
- Rules and captured traffic stay on your computer. Nothing is sent anywhere else unless you connect an AI assistant, which then sees what its tools return.

---

## For developers

| Path | What it is |
|---|---|
| `crates/proxy-core` | Proxy engine: root CA, forwarding, body capture and decoding, certificate pages, events |
| `crates/proxy-core/src/rules.rs` | URL patterns, Map Local and Breakpoint rules |
| `crates/proxy-core/src/breakpoint.rs` | Pausing and resuming messages |
| `crates/app` | Desktop window (Slint): list, details, device setup, rules, paused messages |
| `crates/app/src/mcp` | MCP server and its tools for AI assistants |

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
cargo build --release -p mobile-debug-proxy && cd crates/app && cargo packager --release
```

The [Installers workflow](.github/workflows/installers.yml) builds them for macOS (Apple silicon and Intel),
Windows and Linux. Run it by hand from the Actions tab, or push a tag like `v0.2.0` to get a draft release with
the files attached.

Start listening on another address:

```bash
MOBILE_DEBUG_PROXY_LISTEN=0.0.0.0:8899 cargo run -p mobile-debug-proxy
```

## Roadmap

- [x] HTTP/HTTPS capture with readable bodies
- [x] Device setup with QR code, iOS Simulator certificate install
- [x] Map Local and Breakpoints
- [x] MCP server for AI assistants
- [x] Pinned domains and APIs, selective HTTPS decryption
- [ ] Network throttling (simulate 3G, high latency)
- [ ] Set and restore the system proxy with one click
- [ ] Save and reopen sessions (HAR export)
- [x] Installers for macOS (.dmg), Windows (.exe, .msi) and Linux (.deb, .AppImage)
- [x] Start/stop the proxy and pause recording
- [ ] Code-signed and notarized builds

## Support the project

Mobile Debug Proxy is free and open source. If it saves you time, you can buy me a coffee:

<a href="https://www.buymeacoffee.com/ittipongit7"><img src="https://cdn.buymeacoffee.com/buttons/v2/default-yellow.png" alt="Buy Me a Coffee" height="48"></a>

Stars, bug reports and pull requests help too.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
