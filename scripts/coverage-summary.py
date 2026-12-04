#!/usr/bin/env python3
"""Summarise an lcov report as Markdown: Rust line coverage, test code excluded.

    scripts/coverage-summary.py target/coverage/lcov.info [--files]

`cargo llvm-cov` counts every instrumented line, including the inline
`#[cfg(test)] mod tests` blocks that sit at the bottom of most Rust files.
Those are always 100% covered, so leaving them in inflates the number. This
drops them, and anything else under `#[cfg(test)]`, before counting.

Relies on rustfmt layout (CI checks it): an item's closing brace sits at the
indentation its first line started at.

Prints a per-crate table; with --files, also a per-file table for each crate
(in a collapsed <details> block, so a job summary stays short).
"""

import argparse
import os
import re
import sys
from collections import defaultdict

CFG_TEST = re.compile(r"^\s*#\[cfg\(test\)\]\s*$")
ATTRIBUTE = re.compile(r"^\s*#\[")
EXTERNAL_MOD = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")


def parse_lcov(path):
    """{source file: {line: hit count}}"""
    files, current = {}, None
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line.startswith("SF:"):
                current = files.setdefault(line[3:], {})
            elif line.startswith("DA:") and current is not None:
                number, hits = line[3:].split(",")[:2]
                current[int(number)] = current.get(int(number), 0) + int(hits)
    return files


def test_only(source_lines):
    """Line numbers (1-based) under #[cfg(test)], and the names of test-only
    modules kept in their own files (`#[cfg(test)] mod fixtures;`)."""
    excluded, external = set(), set()
    i = 0
    while i < len(source_lines):
        if not CFG_TEST.match(source_lines[i]):
            i += 1
            continue
        start = i
        j = i + 1
        while j < len(source_lines) and ATTRIBUTE.match(source_lines[j]):
            j += 1  # further attributes on the same item
        if j >= len(source_lines):
            break
        item = source_lines[j]
        m = EXTERNAL_MOD.match(item)
        if m:
            external.add(m.group(1))
            end = j
        elif item.rstrip().endswith((";", ",")) or (
            "{" in item and item.count("{") == item.count("}")
        ):
            end = j  # a one-line item: `use`, a field, `fn f() {}`
        else:
            # The item ends at the first closing brace back at its own
            # indentation, wherever its opening brace is (a long signature
            # puts it lines later).
            indent = item[: len(item) - len(item.lstrip())]
            end = j
            for k in range(j + 1, len(source_lines)):
                if source_lines[k].startswith(indent + "}"):
                    end = k
                    break
        excluded.update(range(start + 1, end + 2))
        i = end + 1
    return excluded, external


def crate_of(path):
    parts = path.replace("\\", "/").split("/")
    if "crates" in parts:
        k = parts.index("crates")
        if k + 1 < len(parts):
            return parts[k + 1]
    return "?"


def is_test_file(path):
    name = os.path.basename(path)
    parts = path.replace("\\", "/").split("/")
    return name == "tests.rs" or name.endswith("_tests.rs") or "tests" in parts[:-1]


def summarise(files):
    """{crate: [(relative path, covered, total)]}"""
    sources = {}
    for path in files:
        try:
            with open(path) as f:
                sources[path] = f.read().split("\n")
        except OSError:
            sources[path] = None

    # A test-only module in its own file is declared by its parent, which may
    # have no instrumented lines (a `lib.rs` of `mod` lines) and so be missing
    # from the report. Read every source file of the reported crates.
    roots = {p.replace("\\", "/").split("/src/", 1)[0] + "/src" for p in files if "/src/" in p.replace("\\", "/")}
    declaring = {}
    for root in roots:
        for here, _, names in os.walk(root):
            for name in names:
                if name.endswith(".rs"):
                    path = os.path.join(here, name)
                    if path in sources:
                        declaring[path] = sources[path]
                        continue
                    try:
                        with open(path) as f:
                            declaring[path] = f.read().split("\n")
                    except OSError:
                        pass

    test_files = set()
    for path, lines in declaring.items():
        if lines is None:
            continue
        _, external = test_only(lines)
        here = os.path.dirname(path)
        stem = os.path.splitext(os.path.basename(path))[0]
        # `mod x;` in lib.rs/main.rs/mod.rs lives beside it; elsewhere, in a
        # folder named after the declaring file.
        base = here if stem in ("lib", "main", "mod") else os.path.join(here, stem)
        for name in external:
            test_files.add(os.path.normpath(os.path.join(base, name + ".rs")))
            test_files.add(os.path.normpath(os.path.join(base, name, "mod.rs")))

    crates = defaultdict(list)
    for path, hits in files.items():
        norm = os.path.normpath(path)
        if "/src/" not in path.replace("\\", "/") or is_test_file(path) or norm in test_files:
            continue
        lines = sources.get(path)
        excluded = test_only(lines)[0] if lines else set()
        counted = {n: h for n, h in hits.items() if n not in excluded}
        if not counted:
            continue
        covered = sum(1 for h in counted.values() if h > 0)
        rel = path.replace("\\", "/").split("/src/", 1)[1]
        crates[crate_of(path)].append((rel, covered, len(counted)))
    return crates


def pct(covered, total):
    return f"{100 * covered / total:.1f}%" if total else "n/a"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("lcov")
    ap.add_argument("--files", action="store_true", help="add a per-file table for each crate")
    args = ap.parse_args()

    crates = summarise(parse_lcov(args.lcov))
    if not crates:
        sys.exit("no Rust sources under crates/*/src in the report")

    out = ["## Rust line coverage", "", "Test code (`#[cfg(test)]`) excluded.", ""]
    out += ["| Crate | Lines covered | |", "|---|---:|---:|"]
    for crate, rows in sorted(crates.items()):
        covered = sum(r[1] for r in rows)
        total = sum(r[2] for r in rows)
        out.append(f"| {crate} | {covered} / {total} | {pct(covered, total)} |")

    if args.files:
        for crate, rows in sorted(crates.items()):
            out += ["", f"<details><summary>{crate}, per file</summary>", ""]
            out += ["| File | Lines covered | |", "|---|---:|---:|"]
            for rel, covered, total in sorted(rows):
                out.append(f"| `{rel}` | {covered} / {total} | {pct(covered, total)} |")
            out += ["", "</details>"]

    print("\n".join(out))


if __name__ == "__main__":
    main()
