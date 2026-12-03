# End-to-end runs through real Claude Code

Each file is one `claude -p` session (model `claude-sonnet-5-5`) allowed to use
only the `mobile-debug-proxy` MCP tools, against a debug build of the app with
its own data folder (`MOBILE_DEBUG_PROXY_DATA_DIR=/tmp/demo/mdp-data`, proxy on
`127.0.0.1:8899`, MCP on `:8900`) and a copy of `examples/shop` in `/tmp/demo/shop`.
The files list the tool calls in order and the assistant's answer (in Thai,
the language of that machine's Claude Code settings). Run on 2026-12-04 at
commit 4f774b7 plus the diagnose and browser-flag commit after it.

| Run | Source | Prompt (short) | What it shows | Result |
|---|---|---|---|---|
| [c-backend](c-backend.txt) | Local services (Go, Node) and a terminal curl | Set up `/tmp/demo/shop`, start every service through the proxy, POST a B-2 order with curl, find the faulty service | `backend_setup` wrote `.proxy.yml`; four `run_with_proxy` runs, `make run` included; `get_trace` linked 5 hops by `X-Request-ID` and the assistant named `orders` for swallowing inventory's 409 | Pass |
| [a-web](a-web.txt) | Web page on localhost in the debug browser | Open `http://localhost:5173/#order=A-1`, show the checkout, slow inventory by 2 s, confirm, remove the delay | `open_browser`, `wait_for_request` with `source: browser`, e-mail in the body shown as a placeholder, `add_delay` made the checkout 2069 ms, `remove_rule` | Pass |
| [b-https](b-https.txt) | Outside HTTPS site in the debug browser | Open `https://httpbin.org/json`, mock it, open again, confirm, remove the mock | Decrypted without installing the certificate (SPKI flag); mock answered with `x-mobile-debug-proxy: map-local` in 0 ms | Pass |
| [e-simulator](e-simulator.txt) | iOS Simulator (iPhone 16, iOS 18.4) | Install the certificate, decrypt only example.com, wait for a request | `install_simulator_certificate`, `set_decryption`, request from Mobile Safari captured and decrypted. The Mac's proxy was pointed at 8899 for about 20 s, then put back | Pass |

| [final](final.txt) | Local services and a localhost page, on the final build | Set up and start the shop, open `/#order=B-2`, find the faulty service, run `diagnose` | Same answer (`orders`); `diagnose` reported the Go keychain and Node 24.2 limits, one finding each | Pass |

| [b-final](b-final.txt) | Outside HTTPS page and a mock, on the final build | Same as b-https | Decrypted, mocked (`x-mobile-debug-proxy: map-local`), removed | Pass |

Runs a, b, c and e used commit 4f774b7 plus the diagnose and browser-flag commit. Later commits gave
each run its own labelled listener, added the guards on `run_with_proxy`, and changed docs. The two
"final" runs repeat the local-services, browser and HTTPS-mock paths on the final build. The simulator
path (e) was not run again: nothing on it changed after the run.

The terminal case (d) is the curl in `c-backend`: its request is listed with
source `terminal`, and the hops it caused with their callers.
