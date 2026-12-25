#!/usr/bin/env bash
# Uploads what scripts/ldx-dist.sh laid out to the CDN bucket, under ldx/ at the bucket root (the server only ever
# writes under p/, staging/ and private/, so it never touches these files):
#
#   1. ldx/<version>/*      immutable: refused if that version is already there, cached for a year
#   2. ldx/latest/*         stable names, short cache        } only when <version> is not older than the version
#   3. ldx/latest.json      last, so it never names files    } latest.json names now (a hotfix to an old line
#                           that aren't there yet            }  keeps latest where it is)
#
# usage: scripts/ldx-publish.sh <out-dir-from-ldx-dist> <bucket>
# env:   AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY, AWS_ENDPOINT_URL (S3 API of the bucket),
#        AWS_DEFAULT_REGION (R2: auto, Garage: garage); optional AWS_CA_BUNDLE (a private CA, e.g. the dev S3)
# Needs the AWS CLI v2.
set -euo pipefail

[[ $# -eq 2 ]] || { echo "usage: $0 <out-dir> <bucket>" >&2; exit 2; }
out="$1" bucket="$2"
: "${AWS_ACCESS_KEY_ID:?not set}" "${AWS_SECRET_ACCESS_KEY:?not set}" "${AWS_ENDPOINT_URL:?not set}"
: "${AWS_DEFAULT_REGION:?not set}"
# R2 and Garage don't take the newer default integrity headers of AWS CLI >= 2.23 on every call.
export AWS_REQUEST_CHECKSUM_CALCULATION=when_required AWS_RESPONSE_CHECKSUM_VALIDATION=when_required

json="$out/ldx/latest.json"
[[ -f "$json" ]] || { echo "$json not found: run scripts/ldx-dist.sh first" >&2; exit 1; }
version="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$json")"
[[ -n "$version" && -d "$out/ldx/$version" ]] || { echo "can't read the version from $json" >&2; exit 1; }
# `ldx upgrade` refuses an unsigned list, so one is never published (scripts/ldx-sign-list.sh signs it).
[[ -f "$json.minisig" ]] || { echo "$json.minisig not found: sign it with scripts/ldx-sign-list.sh" >&2; exit 1; }

immutable="public, max-age=31536000, immutable"
short="public, max-age=300"

content_type() {
  case "$1" in
    *.zip) echo application/zip ;;
    *.tar.gz) echo application/gzip ;;
    *.json) echo application/json ;;
    *) echo "text/plain; charset=utf-8" ;;
  esac
}

# One object per call with an explicit type: `aws s3 cp --recursive` guesses .tar.gz as a gzip-encoded tar, and a
# Content-Encoding: gzip makes browsers and curl unpack the download on the way in.
put() {
  local file="$1" key="$2" cache="$3"
  aws s3api put-object --bucket "$bucket" --key "$key" --body "$file" \
    --content-type "$(content_type "$file")" --cache-control "$cache" >/dev/null
  echo "  s3://$bucket/$key"
}

if aws s3api head-object --bucket "$bucket" --key "ldx/$version/SHA256SUMS" >/dev/null 2>&1; then
  echo "ldx $version is already published in $bucket: versions are immutable, bump the version" >&2
  exit 1
fi

echo "publishing ldx $version to $bucket"
for f in "$out/ldx/$version"/*; do
  [[ "$(basename "$f")" == SHA256SUMS ]] && continue
  put "$f" "ldx/$version/$(basename "$f")" "$immutable"
done
put "$out/ldx/$version/SHA256SUMS" "ldx/$version/SHA256SUMS" "$immutable"   # last: it marks the version complete

current=""
if aws s3 cp "s3://$bucket/ldx/latest.json" - >"$out/current-latest.json" 2>/dev/null; then
  current="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$out/current-latest.json")"
fi
rm -f "$out/current-latest.json"
# Compare the release numbers only (a dev build's -<commit> suffix says nothing about order): latest moves unless it
# already names a newer release, so the last build of the same release wins.
base_current="${current%%-*}" base_version="${version%%-*}"
if [[ -n "$current" && "$base_current" != "$base_version" \
      && "$(printf '%s\n%s\n' "$base_current" "$base_version" | sort -V | tail -1)" == "$base_current" ]]; then
  echo "latest stays at $current (newer than $version)"
  exit 0
fi

for f in "$out/ldx/latest"/*; do
  put "$f" "ldx/latest/$(basename "$f")" "$short"
done
# The signature first, then the list: between the two a client sees a mismatch and is told to try again shortly.
put "$json.minisig" "ldx/latest.json.minisig" "$short"
put "$json" "ldx/latest.json" "$short"
echo "latest is now $version"
