#!/usr/bin/env bash
# What a nightly's update prompt says is new: the last merged features and
# fixes, newest first, in Markdown. Housekeeping is left out.
set -euo pipefail
cd "$(dirname "$0")/.."
echo "The newest changes first:"
echo
git log --first-parent -80 --format=%H | while read -r commit; do
  title="$(git log -1 --format=%s "$commit")"
  # A merge's own title only names the branch: the pull request's is below it.
  if [[ "$title" =~ ^Merge\ pull\ request\ (#[0-9]+) ]]; then
    title="$(git log -1 --format=%b "$commit" | sed -n '/./{p;q;}') (${BASH_REMATCH[1]})"
  fi
  if [[ "$title" =~ ^(feat|fix|perf)(\([^\)]*\))?!?:\ (.*)$ ]]; then
    case "${BASH_REMATCH[1]}" in feat) kind=New ;; fix) kind=Fixed ;; *) kind=Faster ;; esac
    echo "- $(git log -1 --format=%cs "$commit") **$kind:** ${BASH_REMATCH[3]}"
  fi
done >"${TMPDIR:-/tmp}/nightly-notes.$$"
sed -n 1,15p "${TMPDIR:-/tmp}/nightly-notes.$$"
rm "${TMPDIR:-/tmp}/nightly-notes.$$"
