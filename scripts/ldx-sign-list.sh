#!/usr/bin/env bash
# Signs ldx's release list (ldx/latest.json) for `ldx upgrade`, in two steps kept apart, so the signing key is never
# in the environment while cargo builds anything (a dependency's build script could read it):
#
#   scripts/ldx-sign-list.sh build <dir>
#       Builds the signer (crates/cli/examples/upgrade_key.rs) into <dir>/upgrade_key. Refuses to run when
#       LDX_UPGRADE_KEY is set.
#   LDX_UPGRADE_KEY=... scripts/ldx-sign-list.sh sign <dir>/upgrade_key <out>
#       Runs only that built signer on <out>/ldx/latest.json (from scripts/ldx-dist.sh), writing latest.json.minisig.
#       Builds nothing.
#   scripts/ldx-sign-list.sh verify <dir>/upgrade_key <out> production|dev
#       Checks <out>/ldx/latest.json.minisig against the keys compiled into ldx for that environment (the signer is
#       built from the same source) and that it names the list's version. Needs no key. Fails on an unsigned list.
#
# The release workflow runs `build` without the secret, and `sign` as a step of its own, the only one given the key.
set -euo pipefail

refuse_key() {
  if [[ -n "${LDX_UPGRADE_KEY:-}" ]]; then
    echo "LDX_UPGRADE_KEY is set: give it only to the sign step, never while building" >&2
    exit 1
  fi
}

case "${1:-}" in
  build)
    [[ $# -eq 2 ]] || { echo "usage: $0 build <dir>" >&2; exit 2; }
    refuse_key
    cargo build --quiet --release --locked -p ludix-cli --example upgrade_key
    target="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
    mkdir -p "$2"
    cp "$target/release/examples/upgrade_key" "$2/upgrade_key"
    echo "signer: $2/upgrade_key ($(sha256sum "$2/upgrade_key" | cut -c1-64))"
    ;;
  sign)
    [[ $# -eq 3 ]] || { echo "usage: $0 sign <signer> <out>" >&2; exit 2; }
    signer="$2" json="$3/ldx/latest.json"
    [[ -x "$signer" ]] || { echo "$signer not found: run '$0 build' first" >&2; exit 1; }
    [[ -f "$json" ]] || { echo "$json not found: run scripts/ldx-dist.sh first" >&2; exit 1; }
    [[ -n "${LDX_UPGRADE_KEY:-}" ]] || { echo "LDX_UPGRADE_KEY is not set" >&2; exit 1; }
    version="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$json")"
    [[ -n "$version" ]] || { echo "can't read the version from $json" >&2; exit 1; }
    "$signer" sign "$json" "$version"
    ;;
  verify)
    [[ $# -eq 4 ]] || { echo "usage: $0 verify <signer> <out> production|dev" >&2; exit 2; }
    signer="$2" json="$3/ldx/latest.json"
    [[ -x "$signer" ]] || { echo "$signer not found: run '$0 build' first" >&2; exit 1; }
    [[ -f "$json.minisig" ]] || { echo "$json.minisig not found: the list was not signed" >&2; exit 1; }
    version="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$json")"
    [[ -n "$version" ]] || { echo "can't read the version from $json" >&2; exit 1; }
    "$signer" verify "$json" "$version" "$4"
    ;;
  *)
    echo "usage: $0 build <dir> | $0 sign <signer> <out> | $0 verify <signer> <out> production|dev" >&2
    exit 2
    ;;
esac
