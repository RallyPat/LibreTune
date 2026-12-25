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


def structured_data(kind, **fields):
    data = {"@context": "https://schema.org", "@type": kind, **fields}
    # Keep a literal closing script tag in chapter or FAQ text from ending the block.
    payload = json.dumps(data, ensure_ascii=False).replace("<", r"\u003c")
    return f'<script type="application/ld+json">{payload}</script>'


def add_faq(index):
    text = index.read_text(encoding="utf-8")
    section = text.split('id="questions"', 1)[-1].split("</section>", 1)[0]
    questions = []
    for heading, answer in re.findall(r"<h3>(.*?)</h3>\s*<p>(.*?)</p>", section, re.S):
        # Exclude the trailing link to further reading.
        answer = re.sub(r'<a [^>]+>[^<]+</a>\s*$', '', answer)
        questions.append({
            "@type": "Question",
            "name": plain(heading),
            "acceptedAnswer": {"@type": "Answer", "text": plain(answer)},
        })
    if not questions or len(questions) != section.count("<h3>"):
        sys.exit("Check the FAQ markup: could not read every question and answer.")
    faq = structured_data("FAQPage", url=URL + "#questions", mainEntity=questions)
    index.write_text(text.replace("</head>", faq + "\n</head>", 1), encoding="utf-8")


def chapter_metadata(title, page, address, description):
    trail = [("LibreTune", URL)]
    if page != "introduction.html":
        trail.append(("User manual", URL + "manual/introduction.html"))
    trail.append((title, address))
    breadcrumbs = structured_data("BreadcrumbList", itemListElement=[
        {"@type": "ListItem", "position": position, "name": name, "item": link}
        for position, (name, link) in enumerate(trail, 1)
    ])
    description = html.escape(description)
    return "\n        ".join([
        f'<link rel="canonical" href="{address}">',
        f'<meta name="description" content="{description}">',
        '<meta property="og:type" content="article">',
        '<meta property="og:site_name" content="LibreTune">',
        f'<meta property="og:title" content="{html.escape(title)} – LibreTune User Manual">',
        f'<meta property="og:description" content="{description}">',
        f'<meta property="og:url" content="{address}">',
        f'<meta property="og:image" content="{URL}img/social.png">',
        '<meta property="og:image:alt" content="LibreTune dashboard and fuel table in the desktop app">',
        '<meta name="twitter:card" content="summary_large_image">',
        breadcrumbs,
    ])


def build():
    if OUT.exists():
        shutil.rmtree(OUT)
    shutil.copytree(ROOT / "website", OUT, ignore=shutil.ignore_patterns("build.py", ".DS_Store", "__pycache__"))
    add_faq(OUT / "index.html")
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
        tags = chapter_metadata(title, page, address, summary(body))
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

    # mdBook also serves the introduction at /manual/. Keep one canonical URL.
    shutil.copyfile(manual / "introduction.html", manual / "index.html")
    # Project Pages serves /LibreTune/robots.txt below the host root, where
    # crawlers won't consult it. Mirror the temporary review block in HTML.
    robots = OUT / "robots.txt"
    preview = robots.exists() and robots.read_text(encoding="utf-8").splitlines() == ["User-agent: *", "Disallow: /"]
    pages = OUT.rglob("*.html") if preview else (manual / name for name in ("print.html", "404.html", "toc.html"))
    noindex = '<meta name="robots" content="noindex">'
    for file in pages:
        if file.exists():
            text = file.read_text(encoding="utf-8")
            if noindex not in text:  # mdBook already marks some utility pages.
                file.write_text(text.replace("<head>", f"<head>\n        {noindex}", 1), encoding="utf-8")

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
