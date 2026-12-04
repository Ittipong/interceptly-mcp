#!/usr/bin/env python3
"""Builds the pages that send the old site (ittipong.github.io/mobile-debug-proxy/)
to the new one (ittipong.github.io/interceptly-mcp/), into site/redirect/.

Each old page gets a page at the same path with a meta refresh, a canonical link
to the new page and a script that keeps the #section. 404.html sends any other
old path (demo.mp4, og-image.png, ...) to the same path on the new site.

Where to publish it: see notes/releases/RENAME-RUNBOOK.md.
Run from anywhere:  python3 site/redirect.py
"""

import html
from pathlib import Path

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "redirect"
OLD = "/mobile-debug-proxy/"
NEW = "https://ittipong.github.io/interceptly-mcp/"
LANGS = ["", "th/", "zh-CN/", "ja/", "ko/", "es/", "pt-BR/", "de/", "fr/", "vi/", "id/"]

PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Interceptly (formerly Mobile Debug Proxy)</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="canonical" href="{url}">
<meta http-equiv="refresh" content="0; url={url}">
<meta name="robots" content="noindex, follow">
<script>location.replace({url_js} + location.search + location.hash);</script>
<style>body{{font:16px/1.5 system-ui,sans-serif;background:#14123A;color:#EEF2FF;margin:3rem 1rem;text-align:center}}a{{color:#22D3EE}}</style>
</head>
<body>
<p>Mobile Debug Proxy is now <b>Interceptly</b>.</p>
<p><a href="{url}">Go to {url_text}</a></p>
</body>
</html>
"""

NOT_FOUND = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Interceptly (formerly Mobile Debug Proxy)</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<script>
// Old links to any file of the old site go to the same file on the new one.
(function () {
  var old = "/mobile-debug-proxy/", p = location.pathname;
  if (p === old.slice(0, -1) || p.indexOf(old) === 0) {
    location.replace("https://ittipong.github.io/interceptly-mcp/" + p.slice(old.length) + location.search + location.hash);
  }
})();
</script>
<style>body{font:16px/1.5 system-ui,sans-serif;background:#14123A;color:#EEF2FF;margin:3rem 1rem;text-align:center}a{color:#22D3EE}</style>
</head>
<body>
<p>Page not found. Mobile Debug Proxy is now <b>Interceptly</b>:
<a href="https://ittipong.github.io/interceptly-mcp/">ittipong.github.io/interceptly-mcp</a></p>
</body>
</html>
"""


def main():
    for lang in LANGS:
        url = NEW + lang
        page = PAGE.format(url=html.escape(url), url_js=repr(url), url_text=html.escape(url.removeprefix("https://")))
        out = OUT / OLD.strip("/") / lang / "index.html"
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(page, "utf-8")
        print(out.relative_to(ROOT.parent))
    (OUT / "404.html").write_text(NOT_FOUND, "utf-8")
    (OUT / ".nojekyll").write_text("", "utf-8")
    print((OUT / "404.html").relative_to(ROOT.parent))


if __name__ == "__main__":
    main()
