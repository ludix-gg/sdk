#!/usr/bin/env bash
# Installs the AWS CLI the ldx publish jobs upload with: one pinned version, checked two ways before it runs.
#   1. AWS's PGP signature (.sig next to the zip) against AWS's published key, kept in scripts/keys/aws-cli.asc and
#      pinned here by fingerprint (key "AWS CLI Team <aws-cli@amazon.com>", expires 2027-07-01: AWS publishes the
#      extended key on the install page; replace the file and check the fingerprint there when it changes).
#   2. The sha256 below, recorded when the version was pinned, so a re-signed different file is refused too.
#
# usage: scripts/ldx-awscli.sh [--check]   --check downloads and verifies only (ci.yml runs it on every change here)
#
# To move to a newer version: set AWSCLI_VERSION, run `bash scripts/ldx-awscli.sh --print-sha` (it verifies the PGP
# signature and prints the zip's sha256), put that in AWSCLI_SHA256, and run --check.
set -euo pipefail

AWSCLI_VERSION=2.44.8
AWSCLI_SHA256=26bcf80dd4a42ea441b4d0e6a993bc517814e4aa2af56d9b943996148cbeae32
AWS_KEY_FINGERPRINT=FB5DB77FD5C118B80511ADA8A6310ACC4672475C

mode="${1:-install}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if ! command -v gpg >/dev/null; then
  apt-get update -qq && apt-get install -y -qq gnupg >/dev/null
fi

url="https://awscli.amazonaws.com/awscli-exe-linux-x86_64-${AWSCLI_VERSION}.zip"
curl -fsSL -o "$work/awscli.zip" "$url"
curl -fsSL -o "$work/awscli.zip.sig" "$url.sig"

export GNUPGHOME="$work/gnupg"
mkdir -m 700 "$GNUPGHOME"
gpg --batch --quiet --import "$root/scripts/keys/aws-cli.asc"
# gpg's output is kept whole before it is searched: under pipefail, a reader that stops early (grep -q, awk exit)
# can make gpg fail on a closed pipe at random.
keys="$(gpg --batch --with-colons --fingerprint)"
got="$(awk -F: '$1 == "fpr" { print $10; exit }' <<<"$keys")"
[[ "$got" == "$AWS_KEY_FINGERPRINT" ]] || { echo "aws-cli.asc has fingerprint '$got', expected $AWS_KEY_FINGERPRINT" >&2; exit 1; }
status="$(gpg --batch --status-fd 1 --verify "$work/awscli.zip.sig" "$work/awscli.zip" 2>/dev/null || true)"
grep -q "^\[GNUPG:\] VALIDSIG $AWS_KEY_FINGERPRINT " <<<"$status" \
  || { echo "the AWS CLI $AWSCLI_VERSION download has no valid signature from AWS's key" >&2; exit 1; }
echo "AWS CLI $AWSCLI_VERSION: PGP signature good ($AWS_KEY_FINGERPRINT)"

if [[ "$mode" == --print-sha ]]; then
  sha256sum "$work/awscli.zip" | cut -d' ' -f1
  exit 0
fi
echo "${AWSCLI_SHA256}  $work/awscli.zip" | sha256sum -c --quiet - \
  || { echo "the AWS CLI $AWSCLI_VERSION download does not match the pinned sha256" >&2; exit 1; }
echo "AWS CLI $AWSCLI_VERSION: sha256 matches the pin"

[[ "$mode" == --check ]] && exit 0
unzip -q "$work/awscli.zip" -d "$work" && "$work/aws/install" --update
