#!/usr/bin/env python3
"""Builds a scene for examples/screenshot.rs from a running copy of the app.

Reads the request list over MCP (start the app with "Show secrets and personal
data to the assistant" on, so the detail panel shows what the window shows),
keeps the hosts named on the command line, and picks one request for the
detail panel:

    python3 site/screenshot/scene.py --select-url /api/checkout \
        --hosts localhost,127.0.0.1,jsonplaceholder.typicode.com,api.github.com > scene.json
"""

import argparse
import json
import urllib.request

MCP = "http://127.0.0.1:8900/mcp"


def call(tool, args=None):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": {"name": tool, "arguments": args or {}}}).encode()
    req = urllib.request.Request(MCP, body, {"content-type": "application/json"})
    out = json.load(urllib.request.urlopen(req))
    return json.loads(out["result"]["content"][0]["text"])


def duration(ms):
    return f"{ms} ms" if ms < 1000 else f"{ms / 1000:.2f} s"


def size(b):
    if b is None:
        return "—"
    if b < 1024:
        return f"{b} B"
    return f"{b / 1024:.1f} KB" if b < 1024 * 1024 else f"{b / 1048576:.1f} MB"


def kind(status):
    return {2: 1, 3: 2, 4: 3, 5: 4}.get((status or 0) // 100, 0)


def tag(note):
    if not note:
        return ""
    if note.startswith("Map Local"):
        return "MAP"
    if note.startswith("Not decrypted"):
        return "TUN"
    if note.startswith("Delayed"):
        return "SLOW"
    return "EDIT"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--hosts", required=True)
    ap.add_argument("--select-url", required=True)
    ap.add_argument("--listen", default="127.0.0.1:8899")
    a = ap.parse_args()
    hosts = a.hosts.split(",")
    reqs = [r for r in call("list_requests", {"limit": 500})["requests"]
            if any(f"//{h}" in r["url"] for h in hosts)]
    rows, selected = [], -1
    for i, r in enumerate(reqs):
        scheme_host, _, path = r["url"].partition("://")[2].partition("/")
        if selected < 0 and a.select_url in r["url"] and r["method"] != "OPTIONS":
            selected = i
        rows.append({
            "id": i + 1, "tag": tag(r.get("note")), "method": r["method"],
            "status": str(r.get("status", "ERR")), "status_kind": kind(r.get("status")),
            "source": r.get("source", ""), "host": scheme_host, "path": "/" + path,
            "duration": duration(r.get("duration_ms", 0)), "size": size(r.get("size")),
        })
    full = call("get_request", {"id": reqs[selected]["id"]})
    heads = lambda hs: "\n".join(f"{k}: {v}" for k, v in hs)
    pretty = lambda b: json.dumps(json.loads(b), indent=2) if b.strip().startswith("{") else b
    res = full.get("response", {})
    counts = {}
    for r in rows:
        counts[r["host"]] = counts.get(r["host"], 0) + 1
    domains = [{"kind": 0, "label": "All requests", "count": len(rows), "pinned": False,
                "decrypted": True, "selected": True}]
    domains += [{"kind": 4, "label": h, "count": n, "pinned": False, "decrypted": True,
                 "selected": False} for h, n in sorted(counts.items(), key=lambda x: -x[1])]
    print(json.dumps({
        "width": 1440, "height": 860, "scale": 1.0, "listen": a.listen,
        "rows": rows, "selected": selected, "domains": domains,
        "detail": {
            "title": f"{full['method']} {full['url']}",
            "summary": "  ·  ".join(x for x in [str(res.get("status", "")), duration(full.get("duration_ms", 0)),
                                                size(full.get("size")), full.get("note", "")] if x),
            "request_headers": heads(full["request"]["headers"]),
            "response_headers": heads(res.get("headers", [])),
            "request_body": pretty(full["request"]["body"]) or "(no body)",
            "response_body": pretty(res.get("body", "")),
        },
    }, ensure_ascii=False, indent=1))


main()
