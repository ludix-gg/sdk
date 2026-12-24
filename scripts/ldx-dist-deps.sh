#!/usr/bin/env bash
# Installs what scripts/ldx-dist.sh needs on an x86_64 Ubuntu machine (the Gitea runner, or `docker run ubuntu`):
# mingw-w64 for Windows, zig + cargo-zigbuild for the static Linux builds, zip, and the rustup targets.
# Rust itself must already be installed, at RUST_VERSION (the workflows use dtolnay/rust-toolchain@<RUST_VERSION>).
# Runs as root, or with sudo when it is there.
#
# Every tool of the ldx build is pinned, Rust included, so a new release of any of them can't break a release job:
# Rust 1.101.0 started passing -mfix-cortex-a53-843419 to the aarch64-musl linker, which cargo-zigbuild 0.24.1 hands to
# zig 0.13.0 unchanged, and zig refuses it ("Unknown Clang option"). Bump them together, on a pull request: ci.yml's
# ldx-linux job builds both Linux targets.
set -euo pipefail

RUST_VERSION=1.100.1   # keep in step with dtolnay/rust-toolchain@<version> in ldx-commit.yml, ldx-release.yml, ci.yml

ZIG_VERSION=0.13.0
ZIG_SHA256=d45312e61ebcc48032b77bc4cf7fd6915c11fa16e4aad116b66c9468211230ea   # zig-linux-x86_64-0.13.0.tar.xz
ZIGBUILD_VERSION=0.24.1

have="$(rustc --version 2>/dev/null | awk '{ print $2 }' || true)"
[[ "$have" == "$RUST_VERSION" ]] || {
  echo "ldx-dist-deps: the ldx build is pinned to Rust $RUST_VERSION, found '${have:-no rustc}' (dtolnay/rust-toolchain@$RUST_VERSION in the workflow)" >&2
  exit 1
}

sudo=""
[[ "$(id -u)" == 0 ]] || sudo=sudo

export DEBIAN_FRONTEND=noninteractive
$sudo apt-get update -qq
$sudo apt-get install -y -qq --no-install-recommends gcc-mingw-w64-x86-64 zip unzip xz-utils curl ca-certificates build-essential

if ! command -v zig >/dev/null || [[ "$(zig version)" != "$ZIG_VERSION" ]]; then
  tmp="$(mktemp -d)"
  curl -fsSL -o "$tmp/zig.tar.xz" "https://ziglang.org/download/$ZIG_VERSION/zig-linux-x86_64-$ZIG_VERSION.tar.xz"
  echo "$ZIG_SHA256  $tmp/zig.tar.xz" | sha256sum -c -
  $sudo rm -rf /opt/zig
  $sudo mkdir -p /opt/zig
  $sudo tar -xJf "$tmp/zig.tar.xz" -C /opt/zig --strip-components=1
  $sudo ln -sf /opt/zig/zig /usr/local/bin/zig
  rm -rf "$tmp"
fi

if [[ "$(cargo zigbuild --version 2>/dev/null)" != "cargo-zigbuild $ZIGBUILD_VERSION" ]]; then
  cargo install --locked "cargo-zigbuild@$ZIGBUILD_VERSION"
fi
rustup target add x86_64-pc-windows-gnu x86_64-unknown-linux-musl aarch64-unknown-linux-musl
