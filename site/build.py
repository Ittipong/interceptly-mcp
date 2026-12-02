#!/usr/bin/env python3
"""Builds docs/ (GitHub Pages) from site/template.html and site/i18n/*.json.

English goes to docs/index.html, every other language to docs/<lang>/index.html.
Run from anywhere:  python3 site/build.py
"""

import html
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent
DOCS = ROOT.parent / "docs"
SITE = "https://ittipong.github.io/mobile-debug-proxy/"

# Order of the language menu. Code, short label, og:locale, extra Google Fonts.
LANGS = [
    ("en", "EN", "en_US", ""),
    ("th", "TH", "th_TH", "&family=IBM+Plex+Sans+Thai:wght@400;500;600;700"),
    ("zh-CN", "中文", "zh_CN", ""),
    ("ja", "JA", "ja_JP", ""),
    ("ko", "KO", "ko_KR", ""),
    ("es", "ES", "es_ES", ""),
    ("pt-BR", "PT", "pt_BR", ""),
    ("de", "DE", "de_DE", ""),
    ("fr", "FR", "fr_FR", ""),
    ("vi", "VI", "vi_VN", ""),
    ("id", "ID", "id_ID", ""),
]
JS_KEYS = ["demo_user", "demo_ai_1", "demo_ai_2", "demo_ai_3", "demo_done", "copy", "copied", "copy_fail"]


def url_for(code: str) -> str:
    return SITE if code == "en" else f"{SITE}{code}/"


def plain(text: str) -> str:
    """Text without tags, entities decoded (for attributes and JSON-LD)."""
    return html.unescape(re.sub(r"<[^>]+>", "", text))


def build(code, short, locale, fonts, en, names):
    strings = {**en, **json.loads((ROOT / "i18n" / f"{code}.json").read_text("utf-8"))}
    base = "" if code == "en" else "../"
    hreflang = "\n".join(
        f'<link rel="alternate" hreflang="{c}" href="{url_for(c)}">' for c, *_ in LANGS
    ) + f'\n<link rel="alternate" hreflang="x-default" href="{SITE}">'
    menu = "".join(
        f'<li><a href="{base}{"" if c == "en" else c + "/"}" hreflang="{c}" lang="{c}"'
        f'{" aria-current=\"page\"" if c == code else ""}>{html.escape(names[c])}</a></li>'
        for c, *_ in LANGS
    )
    faq = {
        "@context": "https://schema.org",
        "@type": "FAQPage",
        "inLanguage": code,
        "mainEntity": [
            {
                "@type": "Question",
                "name": plain(strings[f"faq_{i}_q"]),
                "acceptedAnswer": {"@type": "Answer", "text": plain(strings[f"faq_{i}_a"])},
            }
            for i in range(1, 8)
        ],
    }
    special = {
        "lang": code,
        "lang_short": short,
        "og_locale": locale,
        "extra_fonts": fonts,
        "base": base,
        "home": "./",
        "canonical": url_for(code),
        "hreflang": hreflang,
        "lang_menu": menu,
        "faq_jsonld": json.dumps(faq, ensure_ascii=False).replace("</", "<\\/"),
        "demo_json": json.dumps({k: plain(strings[k]) for k in JS_KEYS}, ensure_ascii=False).replace("</", "<\\/"),
    }

    def fill(m):
        key = m.group(1)
        if key.startswith("attr:"):
            return html.escape(plain(strings[key[5:]]), quote=True)
        if key.startswith("json:"):
            return json.dumps(plain(strings[key[5:]]), ensure_ascii=False)
        if key in special:
            return special[key]
        return strings[key]

    page = re.sub(r"\{\{([a-zA-Z0-9_:\-]+)\}\}", fill, TEMPLATE)
    out = DOCS / ("index.html" if code == "en" else f"{code}/index.html")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(page, "utf-8")
    missing = sorted(set(en) - set(json.loads((ROOT / "i18n" / f"{code}.json").read_text("utf-8"))))
    return out, missing


def sitemap():
    links = "".join(
        f'\n    <xhtml:link rel="alternate" hreflang="{c}" href="{url_for(c)}"/>' for c, *_ in LANGS
    )
    urls = "".join(f"\n  <url>\n    <loc>{url_for(c)}</loc>{links}\n  </url>" for c, *_ in LANGS)
    (DOCS / "sitemap.xml").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">'
        f"{urls}\n</urlset>\n",
        "utf-8",
    )


TEMPLATE = (ROOT / "template.html").read_text("utf-8")

if __name__ == "__main__":
    en = json.loads((ROOT / "i18n" / "en.json").read_text("utf-8"))
    names = {c: json.loads((ROOT / "i18n" / f"{c}.json").read_text("utf-8"))["_lang_name"] for c, *_ in LANGS}
    for code, short, locale, fonts in LANGS:
        out, missing = build(code, short, locale, fonts, en, names)
        note = f"  (missing, English used: {', '.join(missing)})" if missing else ""
        print(f"{out.relative_to(DOCS.parent)}{note}")
    sitemap()
    print("docs/sitemap.xml")
