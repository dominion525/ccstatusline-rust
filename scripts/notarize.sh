#!/bin/bash
# Has Apple notarize the binaries in the archives that dist made for macOS.
# Usage: scripts/notarize.sh <archive>...
#
# A bare binary has no place for the ticket, so macOS asks Apple for it and the
# archives stay as they are.
#
# The key of the App Store Connect API comes from the environment: NOTARY_KEY_P8 (its
# file), NOTARY_KEY_ID and NOTARY_ISSUER_ID.
set -euo pipefail

[ $# -gt 0 ] || { echo "usage: $0 <archive>..." >&2; exit 1; }
credentials=(--key "$NOTARY_KEY_P8" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER_ID")
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/binaries"
for archive in "$@"; do
  tar -xf "$archive" -C "$work/binaries"
  directory="$work/binaries/$(basename "$archive" .tar.xz)"
  for name in ccstatusline-rust ccstatusline-rust-config; do
    # dist only warns when it has no certificate to sign with
    codesign --verify --strict "$directory/$name"
    signature="$(codesign --display --verbose=2 "$directory/$name" 2>&1)"
    if ! grep -q '^Authority=Developer ID Application: ' <<< "$signature" ||
      ! grep -q 'flags=.*runtime' <<< "$signature"; then
      echo "$name of $archive isn't signed for notarization:" >&2
      echo "$signature" >&2
      exit 1
    fi
  done
done

ditto -c -k "$work/binaries" "$work/binaries.zip"
xcrun notarytool submit "$work/binaries.zip" "${credentials[@]}" --wait --timeout 30m --output-format json > "$work/result.json" || true
cat "$work/result.json"
echo
[ "$(jq -r .status "$work/result.json")" = Accepted ] && exit
id="$(jq -r '.id // empty' "$work/result.json")"
[ -z "$id" ] || xcrun notarytool log "$id" "${credentials[@]}" >&2 || true
echo "Apple didn't notarize the binaries" >&2
exit 1
