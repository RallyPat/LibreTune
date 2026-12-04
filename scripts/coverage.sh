#!/usr/bin/env bash
# Rust line coverage of the library crates, test code excluded, as Markdown.
#
#   scripts/coverage.sh                            # what CI reports
#   scripts/coverage.sh -p libretune-core --files  # one crate, per-file table
#
# The Tauri app crate is left out by default: it needs the WebKit system
# libraries to build on Linux, and its logic is moving into library crates.
# Needs cargo-llvm-cov:
#   cargo install cargo-llvm-cov --locked && rustup component add llvm-tools-preview
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v cargo-llvm-cov >/dev/null; then
    echo "coverage.sh needs cargo-llvm-cov:" >&2
    echo "  cargo install cargo-llvm-cov --locked && rustup component add llvm-tools-preview" >&2
    exit 1
fi

packages=()
summary=()
while [ $# -gt 0 ]; do
    case "$1" in
        -p | --package)
            packages+=(-p "$2")
            shift 2
            ;;
        --files)
            summary+=(--files)
            shift
            ;;
        *)
            echo "unknown argument: $1" >&2
            exit 2
            ;;
    esac
done
if [ ${#packages[@]} -eq 0 ]; then
    packages=(--workspace --exclude libretune-app)
fi

out=target/coverage
mkdir -p "$out"
# Test output and progress go to stderr, so stdout is only the Markdown.
cargo llvm-cov "${packages[@]}" --lcov --output-path "$out/lcov.info" 1>&2
python3 scripts/coverage-summary.py "$out/lcov.info" ${summary[@]+"${summary[@]}"}
