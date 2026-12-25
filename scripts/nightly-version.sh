#!/usr/bin/env bash
# The version tonight's build is a step towards: the workspace's, or the next
# one if that is released already (a nightly of a released version would count
# as older than it, and be offered the release as an update).
set -euo pipefail
cd "$(dirname "$0")/.."
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
  version="${version%.*}.$((${version##*.} + 1))"
fi
echo "$version"
