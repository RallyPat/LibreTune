#!/usr/bin/env bash
# Build the documentation: the user manual (docs/src, the same pages the app
# shows under Help) and the Rust API docs.
#
#   scripts/build-docs.sh             # both
#   scripts/build-docs.sh --manual    # docs/book/, needs: cargo install mdbook
#   scripts/build-docs.sh --api       # target/doc/
#   scripts/build-docs.sh --serve     # the manual at http://localhost:3000, live
set -euo pipefail
cd "$(dirname "$0")/.."

manual() {
  command -v mdbook >/dev/null || {
    echo "build-docs.sh: the manual needs mdBook: cargo install mdbook" >&2
    exit 1
  }
  mdbook "$1" docs
}
api() { cargo doc --no-deps --document-private-items -p libretune-core -p libretune-backend; }

case "${1:-}" in
  "") manual build && api ;;
  --manual) manual build ;;
  --api) api ;;
  --serve) manual serve ;;
  *) sed -n 2,9p "$0"; exit 2 ;;
esac
