#!/usr/bin/env bash
# libretune-session must not depend on a UI toolkit: the Tauri app and the
# planned GPUI app both sit on top of it. Fails if one shows up anywhere in
# its (non-dev) dependency tree.
set -euo pipefail
cd "$(dirname "$0")/.."

toolkits='^(tauri|tauri-[a-z-]+|wry|tao|gpui|gpui-[a-z-]+)$'
found="$(cargo tree -q -p libretune-session -e normal --prefix none --format '{p}' |
  awk '{print $1}' | sort -u | grep -E "$toolkits" || true)"
if [[ -n "$found" ]]; then
  echo "libretune-session depends on a UI toolkit:" >&2
  echo "$found" | sed 's/^/  /' >&2
  echo "Keep toolkit code in the app crates; see crates/libretune-session/src/lib.rs." >&2
  exit 1
fi
echo "libretune-session: no UI toolkit dependencies"
