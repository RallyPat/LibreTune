#!/usr/bin/env bash
# The checks CI runs, on this machine, before pushing.
#
#   scripts/pre-push.sh                  # run them
#   scripts/pre-push.sh --install-hook   # run them before every git push
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

if [ "${1:-}" = "--install-hook" ]; then
  hook="$(git rev-parse --git-path hooks)/pre-push"
  mkdir -p "$(dirname "$hook")"
  cat >"$hook" <<'HOOK'
#!/usr/bin/env bash
# Installed by scripts/pre-push.sh --install-hook. Skip it once with
# git push --no-verify.
exec ./scripts/pre-push.sh
HOOK
  chmod +x "$hook"
  echo "Installed $hook"
  exit 0
fi

failed=()
check() { # check <name> <command…>
  local name="$1"
  shift
  echo "==> $name"
  "$@" || failed+=("$name")
}

check "Format" cargo fmt --all -- --check
check "Clippy" cargo clippy --workspace -- -D warnings
check "Backend has no UI toolkit" scripts/check-backend-deps.sh
check "Tests" cargo test --workspace --quiet

echo
if [ ${#failed[@]} -gt 0 ]; then
  printf 'Failed: %s\n' "${failed[@]}" >&2
  exit 1
fi
echo "All checks passed."
