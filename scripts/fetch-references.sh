#!/usr/bin/env bash
# Fetch the open-source firmware LibreTune is checked against into the
# gitignored reference/ directory (shallow, pinned checkouts).
#
#   scripts/fetch-references.sh            # pinned commits (reproducible)
#   scripts/fetch-references.sh --latest   # default-branch HEAD instead
#
# Layout afterwards:
#   reference/speeduino/                 Speeduino firmware (GPL-2.0)
#   reference/speeduino-releases/*.ini   reference/speeduino.ini at each release tag
#   reference/rusefi/                    rusEFI firmware (GPL-3.0)
#   reference/fome/                      FOME firmware (GPL-3.0)
#
# These are references for behaviour and data formats only. Never copy
# code from them: they are separate projects with their own copyright
# holders (Speeduino GPL-2.0, rusEFI/FOME GPL-3.0).
# See .github/skills/firmware-reference/SKILL.md.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${LIBRETUNE_REFERENCE_DIR:-$ROOT/reference}"
LATEST=0
[[ "${1:-}" == "--latest" ]] && LATEST=1

# name | url | pinned commit (bump deliberately, and say so in the PR)
REPOS=(
  "speeduino|https://github.com/speeduino/speeduino|af8563db5205a5e8d9b53bf3e0268a547932b434"
  "rusefi|https://github.com/rusefi/rusefi|3613934f1f0c00141c0c6345c9283064aa9310ac"
  "fome|https://github.com/FOME-Tech/fome-fw|38ff6d5d1df9c6554e73adf15e8238382cc5cecd"
)

# Speeduino releases whose INI layouts differ in ways the parser must handle
# (e.g. 202012-202108 numeric load scale, 202201-202207 bare-identifier scale,
# master braced-expression scale).
SPEEDUINO_RELEASES=(202012 202103 202108 202201 202202 202207.2 202305 202310 202402.3 202501.7)

fetch() {
  local name="$1" url="$2" ref="$3" dir="$DEST/$1"
  if [[ ! -d "$dir/.git" ]]; then
    git init -q "$dir"
    git -C "$dir" remote add origin "$url"
  fi
  if [[ "$LATEST" == 1 ]]; then
    ref="HEAD"
  elif [[ "$(git -C "$dir" rev-parse -q --verify HEAD 2>/dev/null || true)" == "$ref" ]]; then
    echo "$name: already at ${ref:0:10}"
    return
  fi
  echo "$name: fetching ${ref:0:10} from $url"
  git -C "$dir" fetch -q --depth 1 origin "$ref"
  git -C "$dir" checkout -q --detach FETCH_HEAD
  echo "$name: $(git -C "$dir" log -1 --format='%h %cs %s')"
}

mkdir -p "$DEST"
for entry in "${REPOS[@]}"; do
  IFS='|' read -r name url ref <<<"$entry"
  fetch "$name" "$url" "$ref"
done

mkdir -p "$DEST/speeduino-releases"
for tag in "${SPEEDUINO_RELEASES[@]}"; do
  out="$DEST/speeduino-releases/$tag.ini"
  [[ -s "$out" ]] && continue
  git -C "$DEST/speeduino" fetch -q --depth 1 origin "refs/tags/$tag:refs/tags/$tag"
  git -C "$DEST/speeduino" show "$tag:reference/speeduino.ini" >"$out"
  echo "speeduino-releases: $tag.ini"
done

echo
echo "INI corpus (pass these to scripts/ini-corpus-diff.sh):"
for d in \
  "$DEST/speeduino/reference" \
  "$DEST/speeduino-releases" \
  "$DEST/rusefi/firmware/tunerstudio/generated" \
  "$DEST/fome/firmware/tunerstudio/generated"; do
  [[ -d "$d" ]] && printf '  %-70s %3d INIs\n' "${d#"$ROOT"/}" "$(find "$d" -name '*.ini' | wc -l)"
done

# A legally installed copy of TS (free or registered) ships the MegaSquirt
# INIs. Point at them in place; do not copy them into the repository.
for d in \
  /Applications/TunerStudio*.app/Contents/Java/config/ecuDef \
  "$HOME"/TunerStudioMS*/config/ecuDef \
  "/c/Program Files (x86)/EFIAnalytics/TunerStudioMS/config/ecuDef" \
  "/c/Program Files/EFIAnalytics/TunerStudioMS/config/ecuDef"; do
  [[ -d "$d" ]] && printf '  %-70s %3d INIs (local TS install, MegaSquirt)\n' "$d" "$(find "$d" -name '*.ini' | wc -l)"
done
exit 0
