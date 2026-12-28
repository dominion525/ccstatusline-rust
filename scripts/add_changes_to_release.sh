#!/usr/bin/env bash
# Adds the pull requests since the release before to the end of the notes of a
# release, as GitHub lists them.
#
#   scripts/add_changes_to_release.sh <tag>
set -euo pipefail

tag="$1"
repository="${GITHUB_REPOSITORY:-dominion525/ccstatusline-rust}"

previous="$(gh release list -R "$repository" --exclude-drafts --exclude-pre-releases \
  --limit 100 --json tagName --jq "[.[].tagName | select(. != \"$tag\")][0] // \"\"")"
# v0.1.0 only tried the publishing, so the release after it is the first
if [ -z "$previous" ] || [ "$previous" = v0.1.0 ]; then
  echo "$tag is the first release; no changes to list"
  exit 0
fi

notes="$(gh release view "$tag" -R "$repository" --json body --jq .body)"
# So that the job can run again
if [[ "$notes" == *"**Full Changelog**"* ]]; then
  echo "The changes are in the notes already"
  exit 0
fi

changes="$(gh api -X POST "repos/$repository/releases/generate-notes" \
  -f "tag_name=$tag" -f "previous_tag_name=$previous" --jq .body)"
printf '%s\n\n%s\n' "$notes" "$changes" | gh release edit "$tag" -R "$repository" --notes-file -
