#!/usr/bin/env bash
# Uploads what scripts/ldx-commit-dist.sh laid out to the CDN bucket, under ldx/commit/<sha>/ (the ldx area of the
# bucket; the server never writes there). Immutable and cached for a year. SHA256SUMS goes last: it marks the commit
# complete, so a reader never finds the checksum file without its binaries. A commit already published (a rerun, or a
# tag on a main commit) is left as it is.
#
# usage: scripts/ldx-commit-publish.sh <out-dir-from-ldx-commit-dist> <bucket>
# env:   AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY, AWS_ENDPOINT_URL, AWS_DEFAULT_REGION (as scripts/ldx-publish.sh)
set -euo pipefail

[[ $# -eq 2 ]] || { echo "usage: $0 <out-dir> <bucket>" >&2; exit 2; }
out="$1" bucket="$2"
: "${AWS_ACCESS_KEY_ID:?not set}" "${AWS_SECRET_ACCESS_KEY:?not set}" "${AWS_ENDPOINT_URL:?not set}"
: "${AWS_DEFAULT_REGION:?not set}"
export AWS_REQUEST_CHECKSUM_CALCULATION=when_required AWS_RESPONSE_CHECKSUM_VALIDATION=when_required

shopt -s nullglob
dirs=("$out"/ldx/commit/*/)
shopt -u nullglob
[[ ${#dirs[@]} -eq 1 ]] || { echo "expected exactly one commit under $out/ldx/commit" >&2; exit 1; }
dir="${dirs[0]%/}"
commit="$(basename "$dir")"
[[ "$commit" =~ ^[0-9a-f]{40}$ && -f "$dir/SHA256SUMS" ]] || { echo "$dir is not a laid-out commit" >&2; exit 1; }

prefix="ldx/commit/$commit"
if aws s3api head-object --bucket "$bucket" --key "$prefix/SHA256SUMS" >/dev/null 2>&1; then
  echo "ldx for $commit is already published in $bucket"
  exit 0
fi

put() {
  aws s3api put-object --bucket "$bucket" --key "$2" --body "$1" --content-type "$3" \
    --cache-control "public, max-age=31536000, immutable" >/dev/null
  echo "  s3://$bucket/$2"
}
echo "publishing ldx for $commit to $bucket"
for f in "$dir"/ldx-*; do
  put "$f" "$prefix/$(basename "$f")" application/octet-stream
done
put "$dir/SHA256SUMS" "$prefix/SHA256SUMS" "text/plain; charset=utf-8"
