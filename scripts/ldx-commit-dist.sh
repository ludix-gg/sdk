#!/usr/bin/env bash
# Builds ldx for Linux (static musl, x86_64 and aarch64) from this commit and lays it out as it goes on the CDN, so a
# deploy can download the ldx of exactly the sdk commit it pins instead of compiling it (ludix's server/Dockerfile and
# ops/web.Dockerfile):
#
#   <out>/ldx/commit/<sha>/ldx-x86_64-unknown-linux-musl
#   <out>/ldx/commit/<sha>/ldx-aarch64-unknown-linux-musl
#   <out>/ldx/commit/<sha>/SHA256SUMS
#
# Plain binaries, no archive: a Dockerfile fetches one and checks it against SHA256SUMS. Production build (ldx's
# default hosts, no LUDIX_* constants), the same ldx the Dockerfiles compiled before; they only use its local
# commands (check, stage). Publishing is scripts/ldx-commit-publish.sh.
#
# usage: scripts/ldx-commit-dist.sh --out <dir> [--commit <full sha>]   (default: HEAD)
# Needs: cargo-zigbuild + zig and the two rustup targets (scripts/ldx-dist-deps.sh installs them on Ubuntu).
set -euo pipefail

out="" commit=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --commit) commit="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[[ -n "$out" ]] || { echo "usage: $0 --out <dir> [--commit <sha>]" >&2; exit 2; }

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
[[ -n "$commit" ]] || commit="$(git rev-parse HEAD)"
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || { echo "--commit must be a full 40-character sha, got '$commit'" >&2; exit 2; }
if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
  echo "the checkout has uncommitted changes: the binary would not be commit $commit" >&2
  exit 1
fi
[[ "$(git rev-parse HEAD)" == "$commit" ]] || { echo "HEAD is not $commit" >&2; exit 1; }

unset LUDIX_API_URL LUDIX_CDN_URL LUDIX_CONSOLE_URL   # production: ldx's defaults
export LDX_DIST_KIND=commit   # pinned to this commit: `ldx upgrade` refuses to replace it
export CARGO_PROFILE_RELEASE_STRIP=true   # no symbols: about half the download (the Dockerfiles stripped too)
metadata="$(cargo metadata --format-version 1 --no-deps)"
crate_version="$(printf '%s' "$metadata" | grep -o '"name":"ludix-cli","version":"[^"]*"' | sed 's/.*"version":"\([^"]*\)"/\1/')"
target_dir="$(printf '%s' "$metadata" | grep -o '"target_directory":"[^"]*"' | sed 's/.*:"\(.*\)"/\1/' | sed 's#\\\\#/#g')"
[[ -n "$crate_version" && -n "$target_dir" ]] || { echo "could not read the ludix-cli version or target dir" >&2; exit 1; }
host="$(rustc -vV | sed -n 's/^host: //p')"

mkdir -p "$out"
out="$(cd "$out" && pwd)"
dir="$out/ldx/commit/$commit"
rm -rf "$dir"
mkdir -p "$dir"

for target in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
  echo "building ldx $crate_version at $commit for $target"
  cargo zigbuild --release --locked -p ludix-cli --bin ldx --target "$target"
  bin="$target_dir/$target/release/ldx"
  if grep -q "dev\.xpo" "$bin"; then echo "$target: the binary contains a dev.xpo host" >&2; exit 1; fi
  if [[ "$target" == "$host" || ( "$host" == x86_64-unknown-linux-gnu && "$target" == x86_64-unknown-linux-musl ) ]]; then
    said="$("$bin" --version)"
    [[ "$said" == "ldx $crate_version" ]] || { echo "$target: --version printed '$said'" >&2; exit 1; }
    echo "  $target: $said"
  fi
  cp "$bin" "$dir/ldx-$target"
  chmod 755 "$dir/ldx-$target"
done
(cd "$dir" && sha256sum -- ldx-* > SHA256SUMS)
echo "laid out under $dir:"
cat "$dir/SHA256SUMS"
