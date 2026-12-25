#!/usr/bin/env python3
"""Build the LibreTune website: the landing page, and the manual as web pages.

    python3 website/build.py           writes target/site
    python3 website/build.py --serve   and shows it at http://localhost:8787

Needs mdBook (https://rust-lang.github.io/mdBook/) on the PATH, or in $MDBOOK.
"""
import functools
import html
import http.server
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "site"
URL = "https://rallypat.github.io/LibreTune/"
PORT = 8787


def plain(fragment):
    """The text of a piece of HTML, on one line."""
    return " ".join(html.unescape(re.sub(r"<[^>]+>", "", fragment)).split())


def summary(body):
    """The first real paragraph, short enough for a search result."""
    for found in re.findall(r"<p>(.*?)</p>", body, re.S):
        text = plain(found)
        if len(text) > 40:
            return text if len(text) <= 158 else text[:157].rsplit(" ", 1)[0].rstrip(",;:.") + "…"
    return "The LibreTune manual."


def build():
    if OUT.exists():
        shutil.rmtree(OUT)
    shutil.copytree(ROOT / "website", OUT, ignore=shutil.ignore_patterns("build.py", ".DS_Store", "__pycache__"))
    mdbook = os.environ.get("MDBOOK", "mdbook")
    subprocess.run([mdbook, "build", str(ROOT / "docs"), "-d", str(OUT / "manual")], check=True)
    manual = OUT / "manual"

    # The chapters, in the manual's order, with the part each one belongs to.
    chapters, part = [], "Manual"
    for line in (ROOT / "docs/src/SUMMARY.md").read_text(encoding="utf-8").splitlines():
        if line.startswith("# ") and line != "# Summary":
            part = line[2:].strip()
        elif link := re.search(r"\[(.+?)\]\(\./(.+?)\.md\)", line):
            chapters.append((link[1], link[2] + ".html", part))

    search, urls = [], [URL]
    for title, page, part in chapters:
        file = manual / page
        text = file.read_text(encoding="utf-8")
        body = text.split("<main>", 1)[1].split("</main>", 1)[0]
        address = URL + "manual/" + page
        tags = f'<link rel="canonical" href="{address}">\n        <meta name="description" content="{html.escape(summary(body))}">'
        text, found = re.subn(r'<meta name="description" content="[^"]*">', lambda _: tags, text, count=1)
        if not found:
            sys.exit(f"{page}: no description to replace; has mdBook's page changed?")
        home = "../" * (page.count("/") + 1)
        text, found = re.subn(
            r'<h1 class="menu-title">(.*?)</h1>',
            lambda _: f'<p class="menu-title"><a href="{home}index.html"><img src="{home}img/logo.svg" alt="" width="24" height="24">LibreTune</a></p>',
            text,
            count=1,
        )
        if not found:
            sys.exit(f"{page}: no title bar to put the way home in; has mdBook's page changed?")
        file.write_text(text, encoding="utf-8")
        urls.append(address)
        search.append({"t": title, "u": "manual/" + page, "s": part, "x": plain(body).lower()})
        for anchor, heading in re.findall(r'<h2 id="([^"]+)">(.*?)</h2>', body, re.S):
            search.append({"t": plain(heading), "u": f"manual/{page}#{anchor}", "s": title, "h": 1})

    (OUT / "manual-pages.json").write_text(json.dumps(search, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    entries = "\n".join(f"<url><loc>{u}</loc></url>" for u in urls)
    (OUT / "sitemap.xml").write_text(f'<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n{entries}\n</urlset>\n', encoding="utf-8")
    print(f"{OUT}: the landing page and {len(chapters)} manual pages")


if __name__ == "__main__":
    build()
    if "--serve" in sys.argv:
        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(OUT))
        print(f"http://localhost:{PORT}")
        http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler).serve_forever()
