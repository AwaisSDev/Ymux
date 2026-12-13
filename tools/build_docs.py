#!/usr/bin/env python3
"""Builds the generated parts of the site. Vercel has no build step, so run this
after editing docs.md, index.md, privacy.md or the FAQ in index.html, and commit
the results:

    pip install markdown
    python3 tools/build_docs.py

- docs.html: the /docs page, from docs.md.
- llms-full.txt: index.md + docs.md + privacy.md, for AI agents that want the whole
  site in one request.
- index.html: the FAQPage JSON-LD (<script id="faq-ld">), from the visible FAQ, so
  the structured data always matches the page; and the WebPage dateModified.
- sitemap.xml: each page's <lastmod>, from git.
"""
import datetime
import html
import json
import pathlib
import re
import subprocess

import markdown

ROOT = pathlib.Path(__file__).resolve().parent.parent
SITE = "https://www.ymux.site"


def last_changed(path: pathlib.Path) -> str:
    """The date the file last changed in git, or today if it has uncommitted changes."""
    rel = str(path.relative_to(ROOT))
    dirty = subprocess.run(["git", "status", "--porcelain", "--", rel], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    if not dirty:
        out = subprocess.run(["git", "log", "-1", "--format=%cs", "--", rel], cwd=ROOT, capture_output=True, text=True).stdout.strip()
        if out:
            return out
    return datetime.date.today().isoformat()


def build_docs() -> None:
    src = ROOT / "docs.md"
    text = src.read_text(encoding="utf-8")
    md = markdown.Markdown(extensions=["tables", "fenced_code", "toc", "sane_lists"], extension_configs={"toc": {"toc_depth": "2-2"}})
    body = md.convert(text)
    # The H1 goes in the page header; drop it from the body.
    body = re.sub(r"<h1[^>]*>.*?</h1>\s*", "", body, count=1, flags=re.S)
    # toc_depth 2-2: the tokens are the H2 sections.
    toc = "".join(f'<li><a href="#{t["id"]}">{html.escape(t["name"], quote=False)}</a></li>' for t in md.toc_tokens)
    # The first paragraph after the H1 is the summary.
    first_para = next(b for b in text.split("\n\n") if b.strip() and not b.startswith("#")).strip()
    desc = "YMUX documentation: install YMUX on Windows, macOS and Linux, run Claude Code, Codex and Gemini CLI side by side, keyboard shortcuts, agent-to-agent messaging, fan-out and prompt caching."
    modified = last_changed(src)
    ld = {
        "@context": "https://schema.org",
        "@graph": [
            {
                "@type": "TechArticle",
                "@id": f"{SITE}/docs#article",
                "headline": "YMUX documentation",
                "description": desc,
                "abstract": first_para,
                "url": f"{SITE}/docs",
                "inLanguage": "en",
                "dateModified": modified,
                "image": f"{SITE}/og.jpg",
                "author": {"@id": f"{SITE}/#org"},
                "publisher": {"@id": f"{SITE}/#org"},
                "isPartOf": {"@id": f"{SITE}/#website"},
                "about": {"@id": f"{SITE}/#software"},
                "proficiencyLevel": "Beginner",
            },
            {
                "@type": "BreadcrumbList",
                "itemListElement": [
                    {"@type": "ListItem", "position": 1, "name": "YMUX", "item": f"{SITE}/"},
                    {"@type": "ListItem", "position": 2, "name": "Documentation", "item": f"{SITE}/docs"},
                ],
            },
        ],
    }
    page = TEMPLATE.format(
        desc=html.escape(desc),
        ld=json.dumps(ld, ensure_ascii=False, indent=1).replace("</", "<\\/"),
        toc=toc,
        # The summary comes first, then the contents.
        intro=body.split("<h2", 1)[0].strip(),
        body="<h2" + body.split("<h2", 1)[1],
        modified=modified,
        modified_h=datetime.date.fromisoformat(modified).strftime("%B %-d, %Y"),
    )
    (ROOT / "docs.html").write_text(page, encoding="utf-8")


def build_llms_full() -> None:
    parts = []
    for name, url in (("index.md", "/"), ("docs.md", "/docs"), ("privacy.md", "/privacy")):
        parts.append(f"<!-- Source: {SITE}{url} -->\n\n" + (ROOT / name).read_text(encoding="utf-8").strip())
    head = (
        "# YMUX: the complete site for AI agents\n\n"
        "> Everything on https://www.ymux.site in one Markdown file: the overview and FAQ, the full documentation and the privacy policy. "
        "The short index is https://www.ymux.site/llms.txt.\n"
    )
    (ROOT / "llms-full.txt").write_text(head + "\n" + "\n\n---\n\n".join(parts) + "\n", encoding="utf-8")


def strip_tags(fragment: str) -> str:
    text = re.sub(r"<[^>]+>", "", fragment)
    return re.sub(r"\s+", " ", html.unescape(text)).strip()


def sync_index() -> None:
    path = ROOT / "index.html"
    page = path.read_text(encoding="utf-8")
    faq = re.search(r'<div class="faq">(.*?)</div>', page, re.S).group(1)
    items = re.findall(r"<summary>(.*?)<span class=\"pm\".*?</summary>\s*<p>(.*?)</p>\s*</details>", faq, re.S)
    assert items, "no FAQ entries found in index.html"
    ld = {
        "@context": "https://schema.org",
        "@type": "FAQPage",
        "@id": f"{SITE}/#faq",
        "isPartOf": {"@id": f"{SITE}/#webpage"},
        "mainEntity": [
            {"@type": "Question", "name": strip_tags(q), "acceptedAnswer": {"@type": "Answer", "text": strip_tags(a)}}
            for q, a in items
        ],
    }
    block = json.dumps(ld, ensure_ascii=False, indent=1).replace("</", "<\\/")
    page = re.sub(r'(<script type="application/ld\+json" id="faq-ld">).*?(</script>)', lambda m: f"{m.group(1)}\n{block}\n{m.group(2)}", page, count=1, flags=re.S)
    path.write_text(page, encoding="utf-8")
    # Now that the FAQ is in place, stamp the page's modified date.
    page = re.sub(r'("@id": "https://www.ymux.site/#webpage",.*?"dateModified": ")[0-9-]+(")', lambda m: m.group(1) + last_changed(path) + m.group(2), page, count=1, flags=re.S)
    path.write_text(page, encoding="utf-8")
    print(f"index.html: {len(items)} FAQ entries in the FAQPage JSON-LD")


def sync_sitemap() -> None:
    path = ROOT / "sitemap.xml"
    xml = path.read_text(encoding="utf-8")
    pages = {f"{SITE}/": "index.html", f"{SITE}/docs": "docs.md", f"{SITE}/privacy": "privacy.html"}
    for url, file in pages.items():
        xml = re.sub(rf"(<loc>{re.escape(url)}</loc>\s*<lastmod>)[0-9-]+(</lastmod>)", lambda m: m.group(1) + last_changed(ROOT / file) + m.group(2), xml)
    path.write_text(xml, encoding="utf-8")


TEMPLATE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<!-- Generated from docs.md by tools/build_docs.py. Edit docs.md, then run the script. -->
<title>YMUX documentation: install, shortcuts, agent messaging and prompt caching</title>
<meta name="description" content="{desc}">
<meta name="robots" content="index, follow, max-snippet:-1, max-image-preview:large, max-video-preview:-1">
<link rel="canonical" href="https://www.ymux.site/docs">
<link rel="alternate" type="text/markdown" href="https://www.ymux.site/docs.md" title="YMUX documentation (Markdown)">
<link rel="describedby" type="text/markdown" href="https://www.ymux.site/llms.txt">
<meta property="og:type" content="article">
<meta property="og:site_name" content="YMUX">
<meta property="og:title" content="YMUX documentation">
<meta property="og:description" content="{desc}">
<meta property="og:url" content="https://www.ymux.site/docs">
<meta property="og:image" content="https://www.ymux.site/og.jpg">
<meta property="og:image:width" content="1440">
<meta property="og:image:height" content="900">
<meta property="og:image:alt" content="The YMUX window running four AI coding agents side by side">
<meta property="og:locale" content="en_US">
<meta property="article:modified_time" content="{modified}">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="YMUX documentation">
<meta name="twitter:description" content="{desc}">
<meta name="twitter:image" content="https://www.ymux.site/og.jpg">
<meta name="theme-color" content="#f4f3f0" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#0d0d0c" media="(prefers-color-scheme: dark)">
<link rel="icon" href="/favicon.ico" sizes="32x32">
<link rel="icon" type="image/png" href="/icon-192.png" sizes="192x192">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<link rel="manifest" href="/site.webmanifest">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600&family=Geist+Mono:wght@400&display=swap">
<script type="application/ld+json">
{ld}
</script>
<style>
:root {{ --page: #f4f3f0; --ink: #232220; --ink-2: #5f5e5a; --rule: rgba(35,34,32,.12); --code: rgba(35,34,32,.06); --pre: #ecebe7; color-scheme: light; }}
@media (prefers-color-scheme: dark) {{ :root {{ --page: #0d0d0c; --ink: #ededeb; --ink-2: #a3a29e; --rule: rgba(255,255,255,.1); --code: rgba(255,255,255,.07); --pre: #171716; color-scheme: dark; }} }}
html, body {{ margin: 0; }}
html {{ scroll-behavior: smooth; }}
body {{ background: var(--page); color: var(--ink); font: 16px/1.65 "Inter", ui-sans-serif, system-ui, sans-serif; -webkit-font-smoothing: antialiased; }}
main {{ max-width: 760px; margin: 0 auto; padding: 56px max(20px, env(safe-area-inset-right, 0px)) 96px max(20px, env(safe-area-inset-left, 0px)); }}
a {{ color: inherit; }}
nav.top {{ display: flex; gap: 18px; font-size: 14px; }}
nav.top a {{ color: var(--ink-2); text-decoration: none; }}
nav.top a:hover {{ color: var(--ink); }}
h1 {{ font-size: 40px; letter-spacing: -0.04em; line-height: 1.1; margin: 24px 0 8px; }}
h2 {{ font-size: 24px; letter-spacing: -0.03em; margin: 56px 0 10px; scroll-margin-top: 20px; }}
h3 {{ font-size: 17px; letter-spacing: -0.02em; margin: 32px 0 6px; scroll-margin-top: 20px; }}
p, li {{ color: var(--ink-2); }}
strong {{ color: var(--ink); font-weight: 600; }}
.meta {{ color: var(--ink-2); font-size: 14px; }}
code {{ font: 14px "Geist Mono", ui-monospace, monospace; background: var(--code); padding: 1px 6px; border-radius: 6px; color: var(--ink); }}
pre {{ background: var(--pre); border-radius: 12px; padding: 14px 16px; overflow-x: auto; line-height: 1.55; }}
pre code {{ background: none; padding: 0; font-size: 13.5px; white-space: pre; }}
ul, ol {{ padding-left: 20px; }}
table {{ width: 100%; border-collapse: collapse; font-size: 14.5px; margin: 14px 0; display: block; overflow-x: auto; }}
th, td {{ text-align: left; vertical-align: top; padding: 9px 14px 9px 0; border-bottom: 1px solid var(--rule); }}
th {{ font-weight: 600; color: var(--ink); }}
td {{ color: var(--ink-2); }}
td code {{ white-space: nowrap; }}
.toc {{ margin: 28px 0 0; padding: 18px 22px; border: 1px solid var(--rule); border-radius: 14px; }}
.toc b {{ font-size: 13px; letter-spacing: .05em; text-transform: uppercase; }}
.toc ol {{ margin: 8px 0 0; columns: 2; column-gap: 32px; font-size: 14.5px; }}
.toc a {{ text-decoration: none; }}
.toc a:hover {{ text-decoration: underline; }}
@media (max-width: 600px) {{ .toc ol {{ columns: 1; }} h1 {{ font-size: 32px; }} }}
hr {{ border: 0; border-top: 1px solid var(--rule); margin: 48px 0 24px; }}
a:focus-visible {{ outline: 2px solid #3A8CEC; outline-offset: 3px; }}
</style>
</head>
<body>
<main>
<nav class="top" aria-label="Breadcrumb"><a href="/">← YMUX</a><a href="/#download">Download</a><a href="https://github.com/AwaisSDev/Ymux">GitHub</a></nav>
<article>
<h1>YMUX documentation</h1>
<p class="meta">Updated <time datetime="{modified}">{modified_h}</time> · Also as <a href="/docs.md">Markdown</a></p>
{intro}
<nav class="toc" aria-label="Contents"><b>Contents</b><ol>{toc}</ol></nav>
{body}
</article>
<hr>
<p class="meta"><a href="/">YMUX</a> · <a href="/#download">Download</a> · <a href="/privacy">Privacy</a> · <a href="https://github.com/AwaisSDev/Ymux/issues">Report an issue</a> · © 2026 Eris Labs, MIT license</p>
</main>
</body>
</html>
"""

if __name__ == "__main__":
    build_docs()
    build_llms_full()
    sync_index()
    sync_sitemap()
    print("wrote docs.html, llms-full.txt, index.html JSON-LD and sitemap.xml dates")
