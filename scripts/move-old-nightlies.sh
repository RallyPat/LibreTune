#!/usr/bin/env bash
# Moves nightly builds with a date in their name from the nightly page to the
# page of their month, oldest month first.
#
#   scripts/move-old-nightlies.sh [--dry-run] [most files to move, default 140]
#
# GitHub can't move a file between releases, so each one is downloaded, uploaded
# to its month and deleted from the nightly page, in that order: it is deleted
# only when GitHub reports the same SHA-256 for the copy. Stopping halfway is
# safe, and the next run goes on from there.
#
# The limit keeps a run inside GitHub's 1,000 requests an hour. With nothing
# left to move it does nothing.
# Needs `gh`, with GH_TOKEN and GITHUB_REPOSITORY set, and the full git history.
set -euo pipefail
cd "$(dirname "$0")/.."

dry_run=false
if [ "${1:-}" = "--dry-run" ]; then dry_run=true; shift; fi
limit="${1:-140}"
repo="$GITHUB_REPOSITORY"
tab="$(printf '\t')"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# One line per file: month, id, SHA-256, name.
files_of() { # files_of <tag>
  local id
  id="$(gh api "repos/$repo/releases/tags/$1" --jq .id)"
  # shellcheck disable=SC2016 # $d is jq's
  gh api --paginate "repos/$repo/releases/$id/assets?per_page=100" --jq '
    .[] | select(.state == "uploaded")
    | (.name | capture("nightly-(?<y>20[0-9]{2})(?<m>[0-9]{2})[0-9]{2}")) as $d
    | ["\($d.y)-\($d.m)", (.id | tostring), (.digest // "none"), .name] | @tsv'
}

# Moves the listed files to a month's page.
move() { # move <list> <tag>
  local id digest name failed=0
  files_of "$2" > "$work/there"
  mkdir "$work/files"
  while IFS="$tab" read -r _ id digest name; do
    copied "$digest" "$name" || curl -fsSL --retry 3 -o "$work/files/$name" \
      "https://github.com/$repo/releases/download/nightly/$name"
  done < "$1"
  if [ -n "$(ls -A "$work/files")" ]; then
    gh release upload "$2" "$work/files"/* --clobber --repo "$repo" < /dev/null
    files_of "$2" > "$work/there"
  fi
  rm -r "$work/files"
  while IFS="$tab" read -r _ id digest name; do
    if copied "$digest" "$name"; then
      gh api -X DELETE "repos/$repo/releases/assets/$id" < /dev/null
      echo "  $name"
    else
      echo "::error::$name on $2 isn't the same file, so it stays on the nightly page" >&2
      failed=1
    fi
  done < "$1"
  return "$failed"
}

# Whether the month's page has this very file.
copied() { # copied <SHA-256> <name>
  [ "$1" != none ] && grep -qxF "$1$tab$2" <(cut -f3,4 "$work/there")
}

files_of nightly | sort -t "$tab" -k1,1 -k4,4 > "$work/all"
total="$(wc -l < "$work/all" | tr -d ' ')"
head -n "$limit" "$work/all" > "$work/now"
echo "$total dated files on the nightly page, moving $(wc -l < "$work/now" | tr -d ' ')"

cut -f1 "$work/now" | sort -u > "$work/months"
while read -r month; do
  awk -F '\t' -v m="$month" '$1 == m' "$work/now" > "$work/month"
  echo "$month: $(wc -l < "$work/month" | tr -d ' ') files"
  if $dry_run; then cut -f4 "$work/month" | sed 's/^/  /'; continue; fi

  # The last commit before the next month began.
  next="$(awk -F- '{ if ($2 == 12) printf "%d-01-01", $1 + 1; else printf "%d-%02d-01", $1, $2 + 1 }' <<< "$month")"
  commit="$(git rev-list -1 --before="${next}T00:00:00Z" HEAD)"
  scripts/nightly-month-page.sh "$month" "$commit" < /dev/null
  # Ten at a time, so a runner's disk never holds more than that.
  split -l 10 "$work/month" "$work/batch."
  for batch in "$work"/batch.*; do
    move "$batch" "nightly-$month"
    rm "$batch"
  done
done < "$work/months"
