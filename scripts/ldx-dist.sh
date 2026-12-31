#!/usr/bin/env bash
# Builds ldx for every release target and lays the files out exactly as they go on the CDN:
#
#   <out>/ldx/<version>/ldx-<target>.zip | .tar.gz   one archive per target (ldx + licenses); immutable once published
#   <out>/ldx/<version>/SHA256SUMS
#   <out>/ldx/latest/ldx-<target>.zip | .tar.gz      the same archives, same names; moves with each release
#   <out>/ldx/latest/SHA256SUMS
#   <out>/ldx/latest.json                            what the newest version is, with urls and hashes
#
# The version is only in the folder, never in a file name (/ldx/0.3.0/ldx-x86_64-pc-windows-gnu.zip).
#
# The environment is baked in at build time (never a run-time flag): `production` builds with ldx's defaults
# (api/cdn/console.ludix.gg), `dev` builds for the dev deployment (ludix-*.dev.xpo). Every binary is checked for the
# environment it claims before it is packaged. Publishing is scripts/ldx-publish.sh.
#
# usage: scripts/ldx-dist.sh --env production|dev --out <dir> [--tag ldx-v<version>] [--suffix <id>] [--targets "<t> ..."]
#                             [--mac <archive> | --without-mac]
#   --tag      fail unless the tag names ldx's version in crates/cli/Cargo.toml (release builds)
#   --suffix   publish as <version>-<suffix> (dev builds of an untagged commit)
#   --mac      the archive scripts/ldx-dist-mac.sh made: the list names it for Apple silicon and Intel
#   --without-mac   a release without one, on purpose: `ldx upgrade` on a Mac then says that it isn't available for Mac
#              yet. A production release (--tag) needs one of the two; any other build doesn't
#   --targets  default: x86_64-pc-windows-gnu x86_64-unknown-linux-musl aarch64-unknown-linux-musl
#
# Needs: rustup targets for each target, cargo-zigbuild + zig (musl), mingw-w64 (windows-gnu), zip, sha256sum.
# scripts/ldx-dist-deps.sh installs them on Ubuntu.
# LDX_SIGN_COMMAND (optional): signs each Windows exe before it is archived (see sign_windows).
# latest.json is left unsigned: scripts/ldx-sign-list.sh signs it afterwards, in a step of its own, so the signing key
# is never in the environment while this builds. This refuses to run with LDX_UPGRADE_KEY set.
set -euo pipefail

if [[ -n "${LDX_UPGRADE_KEY:-}" ]]; then
  echo "LDX_UPGRADE_KEY is set: give it only to scripts/ldx-sign-list.sh sign, never while building" >&2
  exit 1
fi

env_name="" out="" tag="" suffix="" mac="" without_mac=""
targets="x86_64-pc-windows-gnu x86_64-unknown-linux-musl aarch64-unknown-linux-musl"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --env) env_name="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --tag) tag="$2"; shift 2 ;;
    --suffix) suffix="$2"; shift 2 ;;
    --targets) targets="$2"; shift 2 ;;
    --mac) mac="$2"; shift 2 ;;
    --without-mac) without_mac=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[[ -n "$env_name" && -n "$out" ]] || { echo "usage: $0 --env production|dev --out <dir> [--tag ...] [--suffix ...] [--targets ...]" >&2; exit 2; }

[[ -z "$mac" || -z "$without_mac" ]] || { echo "--mac and --without-mac can't go together" >&2; exit 2; }
if [[ "$env_name" == production && -n "$tag" && -z "$mac" && -z "$without_mac" ]]; then
  echo "a production release needs --mac <archive>, or --without-mac to leave Mac out on purpose" >&2
  exit 2
fi
if [[ -n "$mac" ]]; then
  [[ -f "$mac" ]] || { echo "$mac not found" >&2; exit 2; }
  mac="$(cd "$(dirname "$mac")" && pwd)/$(basename "$mac")"
fi

# A release build: `ldx upgrade` replaces only these (a per-commit or source build refuses).
export LDX_DIST_KIND=release

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

# shellcheck source=scripts/ldx-env.sh
source scripts/ldx-env.sh
ldx_env "$env_name"
ldx_metadata

if [[ -n "$tag" && "$tag" != "ldx-v$crate_version" ]]; then
  echo "tag $tag does not match ldx $crate_version in crates/cli/Cargo.toml (expected ldx-v$crate_version)" >&2
  exit 1
fi
if [[ -n "$suffix" && "$env_name" == production ]]; then
  echo "--suffix is for dev builds only: production versions come from a tag" >&2
  exit 1
fi
version="$crate_version${suffix:+-$suffix}"
[[ "$version" =~ ^[0-9A-Za-z.-]+$ ]] || { echo "bad version '$version'" >&2; exit 1; }

host="$(rustc -vV | sed -n 's/^host: //p')"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
dir="$out/ldx/$version"
latest="$out/ldx/latest"
rm -rf "$dir" "$latest" "$out/ldx/latest.json"
mkdir -p "$dir" "$latest"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Checks one built binary is for the environment it is being packaged as.
check_binary() {
  local bin="$1" target="$2"
  # A production binary must not mention a dev host at all. (Every binary contains the production URLs: --version
  # compares against them, so for dev the --version check below is what proves the environment.)
  if [[ "$env_name" == production ]]; then
    if grep -q "dev\.xpo" "$bin"; then echo "$target: production binary contains a dev.xpo host" >&2; exit 1; fi
  else
    grep -q "$api" "$bin" || { echo "$target: dev binary lacks $api" >&2; exit 1; }
  fi
  # Where this machine can run it, `--version` must say the same.
  local runnable=""
  [[ "$target" == "$host" ]] && runnable=1
  [[ "$host" == x86_64-unknown-linux-gnu && "$target" == x86_64-unknown-linux-musl ]] && runnable=1
  if [[ -n "$runnable" ]]; then
    local said expected="ldx $crate_version"
    said="$("$bin" --version)"
    [[ "$env_name" == dev ]] && expected="ldx $crate_version (non-production build for $api)"
    [[ "$said" == "$expected" ]] || { echo "$target: --version printed '$said', expected '$expected'" >&2; exit 1; }
    echo "  $target: $said"
    ran_version_check=1
  fi
}

# Authenticode signing of ldx.exe is pluggable: LDX_SIGN_COMMAND is run with the exe's path as its last argument,
# before the archive and its checksum are made. Unset, Windows binaries ship unsigned. jsign (https://ebourg.github.io/jsign/)
# covers both options; the secrets come from the CI environment, never from this repo.
#
#   1. Azure Artifact Signing (first choice; needs the identity validation to pass), with an Entra access token:
#      LDX_SIGN_COMMAND="jsign --storetype TRUSTEDSIGNING --keystore weu.codesigning.azure.net \
#        --storepass $AZURE_ACCESS_TOKEN --alias <account>/<certificate-profile> \
#        --tsaurl http://timestamp.acs.microsoft.com --tsmode RFC3161"
#   2. SSL.com eSigner (fallback, an OV certificate in SSL.com's cloud HSM):
#      LDX_SIGN_COMMAND="jsign --storetype ESIGNER --storepass $ESIGNER_USER|$ESIGNER_PASSWORD \
#        --keypass $ESIGNER_TOTP_SECRET --alias <credential-id> --tsaurl http://ts.ssl.com --tsmode RFC3161"
sign_windows() {
  local exe="$1"
  if [[ -z "${LDX_SIGN_COMMAND:-}" ]]; then
    echo "  ldx-dist: LDX_SIGN_COMMAND not set; Windows binaries are unsigned"
    return
  fi
  echo "  signing $(basename "$exe")"
  # shellcheck disable=SC2086 # the command is a command line by design
  $LDX_SIGN_COMMAND "$exe" || { echo "ldx-dist: LDX_SIGN_COMMAND failed for $exe" >&2; exit 1; }
}

files_json="" ran_version_check=""
# Copies an archive to its two places and adds it to the list, once for each architecture it runs on.
lay_out() {
  local archive="$1" name="$2" target="$3" os="$4" sha size arch   # the version is the folder, never the file name
  shift 4
  cp "$archive" "$dir/$name"
  cp "$archive" "$latest/$name"
  sha="$(sha256sum "$dir/$name" | cut -d' ' -f1)"
  size="$(wc -c < "$dir/$name" | tr -d ' ')"
  for arch in "$@"; do
    files_json+="${files_json:+,}
    {\"os\": \"$os\", \"arch\": \"$arch\", \"target\": \"$target\", \"url\": \"$cdn/ldx/$version/$name\", \"latestUrl\": \"$cdn/ldx/latest/$name\", \"sha256\": \"$sha\", \"size\": $size}"
  done
}

for target in $targets; do
  echo "building ldx $version ($env_name) for $target"
  case "$target" in
    *-linux-musl) builder=(cargo zigbuild) ;;
    *) builder=(cargo build) ;;
  esac
  "${builder[@]}" --release --locked -p ludix-cli --bin ldx --target "$target"

  exe=ldx
  [[ "$target" == *windows* ]] && exe=ldx.exe
  bin="$target_dir/$target/release/$exe"
  check_binary "$bin" "$target"

  stage="$work/$target"
  mkdir -p "$stage"
  cp "$bin" "$stage/$exe"
  cp LICENSE-MIT LICENSE-APACHE "$stage/"
  if [[ "$target" == *windows* ]]; then
    sign_windows "$stage/$exe"
  fi
  if [[ "$target" == *windows* ]]; then
    ext=zip
    (cd "$stage" && zip -q -X "$work/archive.$ext" "$exe" LICENSE-MIT LICENSE-APACHE)
  else
    ext=tar.gz
    chmod 755 "$stage/$exe"
    chmod 644 "$stage/LICENSE-MIT" "$stage/LICENSE-APACHE"
    tar -C "$stage" --owner=0 --group=0 -czf "$work/archive.$ext" "$exe" LICENSE-MIT LICENSE-APACHE
  fi
  case "$target" in
    *windows*) os=windows ;; *linux*) os=linux ;; *) os=unknown ;;
  esac
  lay_out "$work/archive.$ext" "ldx-$target.$ext" "$target" "$os" "${target%%-*}"
  rm "$work/archive.$ext"
done

if [[ -n "$mac" ]]; then
  echo "adding ldx $version ($env_name) for Mac"
  mkdir "$work/mac"
  [[ "$(tar -tzf "$mac" | LC_ALL=C sort | xargs)" == "LICENSE-APACHE LICENSE-MIT ldx" ]] || { echo "$mac doesn't hold ldx and its licenses" >&2; exit 1; }
  tar -xzf "$mac" -C "$work/mac"
  # A program for both kinds of Mac starts with these four bytes.
  [[ "$(head -c 4 "$work/mac/ldx" | od -An -tx1 | tr -d ' \n')" == cafebabe ]] || { echo "$mac: not a program for both kinds of Mac" >&2; exit 1; }
  check_binary "$work/mac/ldx" universal-apple-darwin
  lay_out "$mac" ldx-universal-apple-darwin.tar.gz universal-apple-darwin macos aarch64 x86_64
elif [[ -n "$without_mac" ]]; then
  echo "without Mac, as asked: ldx $version is for Windows and Linux only"
fi

shopt -s nullglob
(cd "$dir" && sha256sum -- *.zip *.tar.gz > SHA256SUMS)
shopt -u nullglob
cp "$dir/SHA256SUMS" "$latest/SHA256SUMS"   # same names, same files
[[ -n "$ran_version_check" ]] || echo "warning: no target could run here, so --version was not checked" >&2

cat > "$out/ldx/latest.json" <<EOF
{
  "version": "$version",
  "environment": "$env_name",
  "publishedAt": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "sha256sums": "$cdn/ldx/$version/SHA256SUMS",
  "files": [$files_json
  ]
}
EOF

echo "ldx $version ($env_name) laid out under $out/ldx:"
(cd "$out" && find ldx -type f | sort)
