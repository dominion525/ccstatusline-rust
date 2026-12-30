#!/usr/bin/env bash
# Opens an issue when there is a release of ccstatusline newer than the one that
# this port follows. While that issue is open, a later release updates it.
#
#   scripts/check_ccstatusline.sh [--dry-run]
#
# FOLLOWED and LATEST replace the two versions, to try it out.
set -euo pipefail

dry_run="${1:-}"
repository="${GITHUB_REPOSITORY:-dominion525/ccstatusline-rust}"
upstream=sirmalloc/ccstatusline
# How the issue is found again
prefix="ccstatusline の新しい版に対応する"

root="$(dirname "$0")/.."
followed="${FOLLOWED:-$(sed -nE 's/.*\(compatible with ccstatusline ([0-9.]+)\).*/\1/p' "$root/src/lib.rs")}"
latest="${LATEST:-$(curl -fsS --retry 3 https://registry.npmjs.org/ccstatusline/latest | jq -r .version)}"
for version in "$followed" "$latest"; do
  if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Not a version: '$version'" >&2
    exit 1
  fi
done

if [ "$(printf '%s\n' "$followed" "$latest" | sort -V | sed -n '$p')" = "$followed" ]; then
  echo "Up to date: follows $followed, the latest is $latest"
  exit 0
fi

title="${prefix}（${latest}）"
# Links only: the text of the release notes would mention people and pull requests
body="ccstatusline $latest が公開されています。いまは $followed に合わせています。

- [差分](https://github.com/$upstream/compare/v$followed...v$latest)
- [リリースノート](https://github.com/$upstream/releases)
- [npm](https://www.npmjs.com/package/ccstatusline/v/$latest)"

if [ "$dry_run" = --dry-run ]; then
  printf '%s\n\n%s\n' "$title" "$body"
  exit 0
fi

issues="$(gh issue list -R "$repository" --state all --limit 1000 --json number,state,title)"
# Closed by hand counts too: the same release is not reported twice
if jq -e --arg title "$title" 'any(.[]; .title == $title)' <<<"$issues" >/dev/null; then
  echo "There is an issue for $latest already"
  exit 0
fi

number="$(jq -r --arg prefix "$prefix" \
  '[.[] | select(.state == "OPEN" and (.title | startswith($prefix))) | .number][0] // ""' <<<"$issues")"
if [ -n "$number" ]; then
  gh issue edit "$number" -R "$repository" --title "$title" --body "$body"
  # An edit notifies nobody, a comment does
  gh issue comment "$number" -R "$repository" --body "ccstatusline $latest が公開されました。"
else
  gh issue create -R "$repository" --title "$title" --body "$body"
fi
