#!/usr/bin/env bash
# Makes sure the page that keeps one month's nightly builds exists.
#
#   scripts/nightly-month-page.sh <YYYY-MM> <commit>
#
# The page is a pre-release tagged `nightly-<YYYY-MM>`. GitHub sorts releases
# by the date of their commit, so <commit> should be one from that month.
# Needs `gh`, with GH_TOKEN and GITHUB_REPOSITORY set.
set -euo pipefail

month="$1"
commit="$2"
repo="$GITHUB_REPOSITORY"
tag="nightly-$month"
[[ "$month" =~ ^20[0-9]{2}-(0[1-9]|1[0-2])$ ]] || { echo "not a month: $month" >&2; exit 1; }

if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
  exit 0
fi

names=(January February March April May June July August September October November December)
title="Nightly builds, ${names[10#${month#*-} - 1]} ${month%-*}"
notes="Every nightly build of this month, for going back to an older one. The date is in the file's name.

For the newest build, go to the [nightly page](https://github.com/$repo/releases/tag/nightly)."

create() {
  gh release create "$tag" --repo "$repo" --target "$1" --title "$title" \
    --notes "$notes" --prerelease --latest=false
}
# GitHub may refuse a workflow's token a tag on a commit whose workflow files
# differ from today's. The page then gets the newest commit: only its place in
# the list of releases is different.
create "$commit" || create "$(gh api "repos/$repo" --jq .default_branch)"
