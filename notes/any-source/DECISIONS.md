# Decisions behind 0.2: every source, driven by AI

This version takes Mobile Debug Proxy from phones only to every source a developer or tester
works on: phones and simulators, web pages (localhost or deployed), local backend services and
the calls between them, terminal scripts, and staging behind a company proxy. All of it can be
set up, read and changed through MCP; the window is for looking.

These are the calls made while building it, the alternatives, and why. The row-by-row trail with
evidence is [`decisions.tsv`](decisions.tsv); the end-to-end runs through Claude Code are in [`e2e/`](e2e/).

## Scope

| Decision | Chosen | Alternatives | Why |
|---|---|---|---|
| Trace view in the window | Not in this version. `get_trace` is an MCP tool only | A waterfall (timeline) view | The owner cut it from this version mid-run. Nothing on the site, README or clip shows it. |
| Product name | Kept "Mobile Debug Proxy"; new tagline "See and change traffic from every source. Ask your AI." | A new name | A rename changes the bundle id, data folder, MCP server name and every link. Worth deciding separately. |
| Version | 0.2.0, released as `v0.2.0-beta.1` (pre-release, like the 0.1 betas) | `v0.1.0-beta.4` | New sources and ten new tools are a minor-version change. |

## How traffic gets to the proxy

| Decision | Chosen | Alternatives | Why |
|---|---|---|---|
| One proxy for every source | Every source goes through the same proxy engine, so mocks, breakpoints, delays, decryption and every MCP tool work the same everywhere | Chrome DevTools Protocol for the browser, a separate reverse proxy for services | The agreed direction. Also the least code: no second capture path. |
| Calls between local services | A *route* per caller and target: a listener of the app that sends plain requests to one service. `run_with_proxy` points each URL setting at a route for that run only | `HTTPS_PROXY` alone; `pf` port redirection; asking teams to change code | Go never sends `localhost` through `HTTPS_PROXY`. Routes work for every runtime, keep every service on its own port and change no file. A route is the same proxy handler with a fixed target, so no new server code. Port redirection stays a later, advanced option. |
| Who sent a request | Each run, and the browser, get a proxy listener of their own that labels its traffic. The name is also in the proxy address (`http://name@127.0.0.1:port`) for clients that send it | Only the name in the proxy address | Found in testing: Node 24.2 does not send it (curl does). A listener per source works for every runtime. |
| `make` with `-include .env` | Routed settings are passed in `MAKEFLAGS` | `make -e` (asked for in the brief) | Both beat the Makefile. `MAKEFLAGS` overrides only the named settings; `-e` lets every environment variable override the Makefile, a wider change. **Deviation from the brief.** |
| Which settings are routed | Only URLs to this computer (`localhost`, `127.0.0.1`, `0.0.0.0`, `::1`), not browser-bound ones (`NEXT_PUBLIC_`, `VITE_`, ...) | Also outside URLs | Outside calls already go through `HTTPS_PROXY`; rewriting an issuer URL could break token checks; browser-bound settings would list each call twice. |
| `NO_PROXY` for loopback | Only for a run that has routes | Always | Otherwise `curl localhost:3000` from a script is never seen. |
| Go on macOS | `HTTPS_PROXY` is left out for Go until the certificate is trusted; `trust_certificate` adds it to the login keychain (macOS asks for the password) | Always proxy HTTPS | Go ignores `SSL_CERT_FILE` on macOS, so its outside HTTPS calls would fail. Going direct keeps the service working; the warning says how to see them. |
| Certificate settings | `NODE_EXTRA_CA_CERTS` gets the proxy certificate; `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, `CURL_CA_BUNDLE` get the system roots plus it | Only the proxy certificate | Those three replace the trusted list; with only the proxy certificate, every host left encrypted would fail. |
| Where commands run | The app runs them (login shell, own process group, output kept) | Return the settings and let the assistant run the command | One tool call works from any assistant, and the app can stop it, read its output and diagnose it. `print_only` still returns shell lines. Commands end when the app quits; if the app is killed they keep running until the next `replace_running`. |
| Browser | Chrome (or Edge, Brave, Chromium) with its own kept profile, `--proxy-server`, `<-loopback>`, and the certificate accepted by SPKI | Chrome DevTools Protocol; installing the certificate | Checked: every site certificate uses the root's key, so the SPKI flag works with nothing installed. A window left from an earlier run is restarted so it points at the current listener. |
| Company proxy | `set_upstream_proxy`: everything tunnelled with `CONNECT`, plain HTTP too | Plain HTTP in absolute form with `Proxy-Authorization` | A security review found the header could reach a server through a `ws://` upgrade or a pooled connection. Cost: proxies that allow `CONNECT` only to port 443 cannot carry plain-HTTP hosts. Hosts left encrypted and WebSockets still connect directly. |
| Delays | `add_delay` with `delay_ms` and an optional `kbps` cap on the response | Latency only | QA asked for slow APIs; the cap imitates a slow network. |

## AI and privacy

| Decision | Chosen | Alternatives | Why |
|---|---|---|---|
| Secrets in MCP answers | Hidden by default: secret headers and cookies, secret and personal JSON or form fields, JWTs (expiry, issuer, audience and scope kept), e-mail addresses, card numbers. Placeholders are a keyed hash per run | Off by default; delete instead of replace | Stable placeholders let the assistant see that two requests share a token. Two security reviews hardened it: a placeholder sent back is restored only for the message it came from and the same server, searches run on the hidden form, command output and errors are hidden too. |
| Who can switch it off | Only the window (MCP panel) | An MCP tool | An assistant must not be able to turn it off. |
| Running commands for the assistant | Allowed by default; the tool is marked destructive and open-world so MCP clients ask before each run; settings that load code (`LD_*`, `DYLD_*`, `NODE_OPTIONS`, `BASH_ENV`, `PATH`, ...) are refused; a switch in the MCP panel turns it off (then only `print_only` works) | Off by default; a confirmation dialog in the app per command; only commands from `.proxy.yml` | A security review flagged shell execution over MCP. Off by default would add a click to every setup, against the brief; the assistant (Claude Code) already asks before tool calls and can run shell commands itself. **Owner call: say if it should be off by default.** |
| `get_trace` | Links by `traceparent` trace id, `X-Request-ID`, `X-Correlation-ID` and similar, then by caller and timing; reports how each hop was linked and errors a service swallowed | Inject `traceparent` at the proxy | Services must pass a header on for injection to help; many pass `X-Request-ID` already. Timing covers the rest and says so. |
| `.proxy.yml` | One file per project folder, written by `backend_setup`, no secrets, an existing different file kept unless `overwrite` | One file per repo of each service; a file in the app's data folder | Easy to review and commit for the team. |

## Process and publishing

| Decision | Chosen | Alternatives | Why |
|---|---|---|---|
| Example services | `examples/shop`: web and api-gateway (Node), orders and inventory (Go) | A real team's services | The repository is public; a neutral shop keeps any team's names out. |
| Pictures and clip | Drawn from real traffic: the window rendered headless with Slint's software renderer (`examples/screenshot.rs`), the clip a shortened replay of a real Claude Code session | A screen recording | The Mac's screen was locked during the run; the renderer also makes them rebuildable by anyone. |
| CI | `ci.yml`: fmt, clippy with warnings as errors, tests on macOS, Linux and Windows | Tag-only installer builds (as before) | There were no pull-request checks. |
| Team-name check | A local script, not committed | A committed denylist | A committed list would publish the names it protects. |

## Known limits

- A URL written into code (not read from a setting) cannot be routed.
- Node's `http`/`https` modules use the proxy from Node 24.5 or 22.21; `fetch` from Node 24.
- gRPC and HTTP/2 cleartext between services are not routed.
- The app was tested end to end on macOS. Windows and Linux build and pass the tests in CI; their
  browser and command paths are written but not tried by hand.
