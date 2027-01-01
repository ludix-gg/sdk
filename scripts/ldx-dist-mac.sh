#!/usr/bin/env bash
# Builds ldx for Mac: one program for Apple silicon and Intel, packed as scripts/ldx-dist.sh packs the others.
#
#   <out>/ldx-universal-apple-darwin.tar.gz          ldx + licenses
#   <out>/ldx-universal-apple-darwin.tar.gz.commit   production only: the commit it was built from and the archive's
#                                                    SHA-256, for scripts/ldx-mac-archive.sh
#
# Runs on a Mac (Apple's linker and lipo), as a normal user: no sudo, no keychain. The program is signed for no one
# ("ad hoc"), which Apple silicon needs to run it at all. Until it is signed with a Developer ID and notarized, macOS
# stops a copy that was downloaded with a browser once; `ldx upgrade` is not affected.
#
# usage: scripts/ldx-dist-mac.sh --env production|dev --out <dir>
# Needs: RUST_VERSION of scripts/ldx-dist-deps.sh with the targets aarch64-apple-darwin and x86_64-apple-darwin, and
# Xcode's command line tools. Rosetta is only needed to check the Intel half, which is skipped without it.
set -euo pipefail

[[ "$(uname -s)" == Darwin ]] || { echo "ldx-dist-mac: runs on a Mac only" >&2; exit 1; }
[[ -z "${LDX_UPGRADE_KEY:-}" ]] || { echo "LDX_UPGRADE_KEY is set: never while building" >&2; exit 1; }
env_name="" out=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --env) env_name="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[[ -n "$env_name" && -n "$out" ]] || { echo "usage: $0 --env production|dev --out <dir>" >&2; exit 2; }

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
commit=""
# A production build is one commit and nothing else, files git doesn't know included.
clean() {
  [[ "$env_name" == production ]] || return 0
  local now
  now="$(git -C "$root" rev-parse HEAD)" || { echo "a production build needs a git checkout" >&2; exit 1; }
  [[ -z "$(git -C "$root" status --porcelain)" ]] || { echo "the checkout has changes: the build would not be commit $now" >&2; exit 1; }
  [[ -z "$commit" || "$commit" == "$now" ]] || { echo "the checkout moved from $commit to $now during the build" >&2; exit 1; }
  commit="$now"
}
clean
mkdir -p "$out"
out="$(cd "$out" && pwd)"
archive="$out/ldx-universal-apple-darwin.tar.gz"
rm -f "$archive" "$archive.commit"
cd "$root"
# shellcheck source=scripts/ldx-env.sh
source scripts/ldx-env.sh
ldx_env "$env_name"
ldx_metadata
want="$(sed -n 's/^RUST_VERSION=\([0-9.]*\).*/\1/p' scripts/ldx-dist-deps.sh)"
have="$(rustc -V | cut -d' ' -f2)"
[[ -n "$want" && "$have" == "$want" ]] || { echo "ldx-dist-mac: ldx is built with Rust $want, found $have" >&2; exit 1; }

export LDX_DIST_KIND=release
# Not the folders of whoever built it: they are in the program's error messages otherwise.
export RUSTFLAGS="--remap-path-prefix=$root=ldx --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$HOME=home"
export MACOSX_DEPLOYMENT_TARGET=11.0   # the oldest macOS it starts on, for both halves
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
halves=()
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  echo "building ldx $crate_version ($env_name) for $target"
  cargo build --release --locked -p ludix-cli --bin ldx --target "$target"
  halves+=("$target_dir/$target/release/ldx")
done
clean
mkdir "$work/stage"
ldx="$work/stage/ldx"
lipo -create -output "$ldx" "${halves[@]}"
archs="$(lipo -archs "$ldx" | tr " " "\n" | sort | xargs)"
[[ "$archs" == "arm64 x86_64" ]] || { echo "the program is for: $archs" >&2; exit 1; }
codesign --force --sign - --identifier gg.ludix.ldx "$ldx"
codesign --verify --strict "$ldx"

if grep -q "$HOME" "$ldx"; then echo "the program names the folder $HOME" >&2; exit 1; fi

if [[ "$env_name" == production ]]; then
  expected="ldx $crate_version"
  if grep -q "dev\.xpo" "$ldx"; then echo "the production program contains a dev.xpo host" >&2; exit 1; fi
else
  expected="ldx $crate_version (non-production build for $api)"
  grep -q "$api" "$ldx" || { echo "the dev program lacks $api" >&2; exit 1; }
fi
for arch in arm64 x86_64; do
  if ! arch "-$arch" /usr/bin/true 2>/dev/null; then
    echo "warning: this Mac can't run $arch, so that half was not started" >&2
    continue
  fi
  said="$(arch "-$arch" "$ldx" --version)"
  [[ "$said" == "$expected" ]] || { echo "$arch: --version printed '$said', expected '$expected'" >&2; exit 1; }
  echo "  $arch: $said"
done

cp LICENSE-MIT LICENSE-APACHE "$work/stage/"
chmod 755 "$ldx"
chmod 644 "$work/stage/LICENSE-MIT" "$work/stage/LICENSE-APACHE"
# No Mac-only extras (._ files, extended attributes) and nobody's name in it.
COPYFILE_DISABLE=1 tar -C "$work/stage" --no-xattrs --uid 0 --gid 0 --uname "" --gname "" \
  -czf "$archive" ldx LICENSE-MIT LICENSE-APACHE
sha="$(shasum -a 256 "$archive" | cut -d' ' -f1)"
[[ -z "$commit" ]] || echo "$commit $sha" > "$archive.commit"
echo "$sha  $(wc -c < "$archive" | tr -d ' ') bytes  $archive"
