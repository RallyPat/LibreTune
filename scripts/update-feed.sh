#!/usr/bin/env bash
# Write the latest.json that LibreTune's update check reads: which version is
# the newest, what changed, and the signed file that updates each kind of
# install. The release and nightly workflows run this.
#
#   scripts/update-feed.sh --version 0.3.0 --url <where the files are> \
#     --notes notes.md --out latest.json <key>=<file> …
#
# A key is "<system>-<arch>[-<installer>]", as `updates.rs` looks them up. Each
# file needs its .sig beside it. Every signature is checked against the public
# key the app ships with, so a wrong key stops here and not on a user's
# machine. Needs minisign and jq.
set -euo pipefail

version="" url="" notes="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="$2"; shift 2 ;;
    --url) url="$2"; shift 2 ;;
    --notes) notes="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    -h | --help) sed -n '2,14p' "$0"; exit 0 ;;
    --*) echo "update-feed.sh: unknown option $1" >&2; exit 2 ;;
    *) break ;;
  esac
done
[ -n "$version" ] && [ -n "$url" ] && [ -f "$notes" ] && [ -n "$out" ] && [ $# -gt 0 ] || {
  echo "update-feed.sh: see --help" >&2
  exit 2
}

key="${LIBRETUNE_UPDATE_KEY_FILE:-$(dirname "$0")/../packaging/updater.pub}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
base64 -d <"$key" >"$work/key.pub"

: >"$work/platforms"
for entry in "$@"; do
  name="${entry%%=*}" file="${entry#*=}"
  [ -f "$file" ] || { echo "::error::no file for $name: $file" >&2; exit 1; }
  [ -f "$file.sig" ] || { echo "::error::missing signature $file.sig" >&2; exit 1; }
  base64 -d <"$file.sig" >"$work/sig"
  minisign -Vq -p "$work/key.pub" -x "$work/sig" -m "$file" || {
    echo "::error::the signature of $file does not match the app's key" >&2
    exit 1
  }
  jq -n --arg k "$name" --arg sig "$(cat "$file.sig")" --arg url "$url/$(basename "$file")" \
    '{($k): {signature: $sig, url: $url}}' >>"$work/platforms"
done

jq -n --arg version "$version" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --rawfile notes "$notes" --slurpfile p "$work/platforms" \
  '{version: $version, pub_date: $date, notes: $notes, platforms: ($p | add)}' >"$out"
[ "$(jq '.platforms | length' "$out")" -eq $# ] || {
  echo "::error::a key was given twice" >&2
  exit 1
}
cat "$out"
