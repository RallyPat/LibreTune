#!/usr/bin/env bash
# Compare what the INI parser makes of a set of real INIs, before and after
# your change: dumps every constant, output channel, gauge, table and curve with
# the working tree and with a base git ref, then summarises the difference.
#
#   scripts/ini-corpus-diff.sh [--base origin/main] [--symbols A,B] [--out DIR] [INI or dir]...
#
# With no inputs it uses the corpus from scripts/fetch-references.sh, plus the
# MegaSquirt INIs of a locally installed registered TS if one is found.
# Full dumps and the diff are left in --out (default: target/ini-corpus-diff).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="origin/main"
SYMBOLS=""
OUT="$ROOT/target/ini-corpus-diff"
INPUTS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --base) BASE="$2"; shift 2 ;;
    --symbols) SYMBOLS="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    -h|--help) sed -n '2,11p' "$0"; exit 0 ;;
    *) INPUTS+=("$1"); shift ;;
  esac
done

if [[ ${#INPUTS[@]} -eq 0 ]]; then
  REF="${LIBRETUNE_REFERENCE_DIR:-$ROOT/reference}"
  for d in \
    "$REF/speeduino/reference" \
    "$REF/speeduino-releases" \
    "$REF/rusefi/firmware/tunerstudio/generated" \
    "$REF/fome/firmware/tunerstudio/generated" \
    /Applications/TunerStudio*.app/Contents/Java/config/ecuDef \
    "$HOME"/TunerStudioMS*/config/ecuDef; do
    [[ -d "$d" ]] && INPUTS+=("$d")
  done
  if [[ ${#INPUTS[@]} -eq 0 ]]; then
    echo "No inputs and no reference/ corpus: run scripts/fetch-references.sh first." >&2
    exit 2
  fi
fi

# Make input paths absolute: the base dump runs from another directory.
ABS=()
for p in "${INPUTS[@]}"; do ABS+=("$(cd "$(dirname "$p")" && pwd)/$(basename "$p")"); done

mkdir -p "$OUT"
TMP="$(mktemp -d)"
cleanup() {
  git -C "$ROOT" worktree remove --force "$TMP/base" >/dev/null 2>&1 || true
  rm -rf "$TMP"
}
trap cleanup EXIT

git -C "$ROOT" worktree add -q --detach "$TMP/base" "$BASE"
# The base ref may predate the dump tool: run today's copy against its parser.
cp "$ROOT/crates/libretune-core/examples/ini_corpus_dump.rs" \
  "$TMP/base/crates/libretune-core/examples/ini_corpus_dump.rs"

dump() { # <checkout> <target dir> <output file>
  (cd "$1" && CARGO_TARGET_DIR="$2" cargo run -q --release -p libretune-core \
    --example ini_corpus_dump -- --symbols "$SYMBOLS" "${ABS[@]}" 2>/dev/null) |
    LC_ALL=C sort >"$3"
}
echo "Dumping with $BASE ..." >&2
dump "$TMP/base" "$ROOT/target/ini-corpus-base" "$OUT/base.txt"
echo "Dumping with the working tree ..." >&2
dump "$ROOT" "$ROOT/target" "$OUT/head.txt"

LC_ALL=C comm -3 "$OUT/base.txt" "$OUT/head.txt" >"$OUT/diff.txt" || true

echo
echo "base: $BASE   symbols: ${SYMBOLS:-<none>}"
echo "inputs (state these, per family, in the PR):"
for p in "${ABS[@]}"; do
  if [[ -d "$p" ]]; then n="$(find "$p" -iname '*.ini' | wc -l | tr -d ' ')"; else n=1; fi
  printf '  %4s INIs  %s\n' "$n" "$p"
done
echo "items: $(wc -l <"$OUT/base.txt" | tr -d ' ') before, $(wc -l <"$OUT/head.txt" | tr -d ' ') after"
echo "parse errors: $(grep -c '|ERROR|' "$OUT/base.txt" || true) before, $(grep -c '|ERROR|' "$OUT/head.txt" || true) after"
echo
# An item is file|kind|name; classify it as changed, added or removed.
awk -F'|' '
  FNR == NR { base[$1 FS $2 FS $3] = $0; next }
  { key = $1 FS $2 FS $3; head[key] = $0 }
  END {
    for (k in head) if (!(k in base)) { split(k, p, FS); added[p[2]]++; files[p[1]]++ }
      else if (base[k] != head[k]) { split(k, p, FS); changed[p[2]]++; files[p[1]]++ }
    for (k in base) if (!(k in head)) { split(k, p, FS); removed[p[2]]++; files[p[1]]++ }
    printf "%-8s %8s %8s %8s\n", "kind", "changed", "added", "removed"
    split("const och gauge table curve ERROR", kinds, " ")
    for (i = 1; i <= 6; i++) { k = kinds[i]
      if (changed[k] + added[k] + removed[k] > 0)
        printf "%-8s %8d %8d %8d\n", k, changed[k], added[k], removed[k] }
    n = 0; for (f in files) n++
    printf "\nINIs affected: %d\n", n
  }' "$OUT/base.txt" "$OUT/head.txt"
echo
echo "Full dumps and diff: ${OUT#"$ROOT"/}/{base,head,diff}.txt"
