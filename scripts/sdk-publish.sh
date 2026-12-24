#!/usr/bin/env bash
# Publishes an SDK release: the four library crates to crates.io, then @ludix/sdk to npm. Used by
# .gitea/workflows/sdk-release.yml (tag sdk-v<version>) step by step, and by ci.yml for the packaging dry runs.
#
#   bash scripts/sdk-publish.sh check <tag>      the tag names the workspace version, the commit is on origin/main,
#                                                version-check passes (needs node; run after `pnpm install`)
#   bash scripts/sdk-publish.sh package-crates   `cargo package` of the four crates together, each one compiled from its
#                                                packaged sources against the others' packaged sources (the dry run)
#   bash scripts/sdk-publish.sh package-npm      builds and tests @ludix/sdk, then `npm pack --dry-run` (the dry run)
#   bash scripts/sdk-publish.sh publish-crates   needs CARGO_REGISTRY_TOKEN
#   bash scripts/sdk-publish.sh publish-npm      needs NPM_TOKEN
#   bash scripts/sdk-publish.sh verify           waits until every package is visible at the version (up to 10 min)
#
# Safe to rerun after a partial failure: a crate or package already on its registry at this version is skipped; any
# other registry answer or publish error fails the step. ludix-cli (ldx) is not published here (it ships from the CDN,
# tags ldx-v<version>), and neither is @ludix/launcher-kit.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# Dependency order: ludix-spec and tauri-plugin-ludix need ludix-core; ludix-launcher needs both.
CRATES=(ludix-core ludix-spec tauri-plugin-ludix ludix-launcher)
NPM_PACKAGE="@ludix/sdk"
NPM_DIR="packages/sdk"
UA="ludix-sdk-release (https://ludix.gg)"   # crates.io refuses API calls without a User-Agent

die() { echo "sdk-publish: $*" >&2; exit 1; }

# [workspace.package].version in the root Cargo.toml: the version of every published crate and package.
version() {
  local v
  v="$(awk '/^\[workspace\.package\]/ { s = 1; next } /^\[/ { s = 0 } s && /^version *=/ { gsub(/"/, "", $3); print $3; exit }' Cargo.toml)"
  [[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || die "can't read [workspace.package].version from Cargo.toml"
  printf '%s' "$v"
}

# 0 when <url> answers 200, 1 when 404; dies on anything else (a registry error must not read as "not published").
exists() {
  local code
  code="$(curl -sS -o /dev/null -w '%{http_code}' -A "$UA" "$1")" || die "can't reach $1"
  case "$code" in
    200) return 0 ;;
    404) return 1 ;;
    *) die "$1 answered HTTP $code" ;;
  esac
}
crate_published() { exists "https://crates.io/api/v1/crates/$1/$2"; }
npm_published() { exists "https://registry.npmjs.org/${NPM_PACKAGE/\//%2f}/$1"; }

check() {
  local tag="${1:-}" v
  v="$(version)"
  [[ "$tag" == "sdk-v$v" ]] || die "tag '$tag' does not name the workspace version $v (expected sdk-v$v)"
  git fetch -q --no-tags origin main || die "can't fetch origin/main"
  git merge-base --is-ancestor HEAD origin/main || die "$(git rev-parse --short HEAD) is not on main: release tags go on main commits"
  node tools/version-check/check.mjs
  echo "releasing SDK $v from $(git rev-parse --short HEAD)"
}

package_crates() {
  local args=()
  for c in "${CRATES[@]}"; do args+=(-p "$c"); done
  # With several -p, cargo packages them together and resolves each one's siblings to the packaged copies, so this
  # works before any of them is on crates.io at this version.
  cargo package --locked "${args[@]}"
}

package_npm() {
  pnpm --filter "$NPM_PACKAGE" build
  pnpm --filter "$NPM_PACKAGE" test
  local list
  list="$(cd "$NPM_DIR" && npm pack --dry-run --ignore-scripts 2>&1)" || { printf '%s\n' "$list" >&2; die "npm pack failed"; }
  printf '%s\n' "$list"
  for f in dist/index.js dist/index.d.ts README.md LICENSE-MIT LICENSE-APACHE package.json; do
    grep -q " $f\$" <<<"$list" || die "$NPM_PACKAGE's package is missing $f"
  done
}

publish_crates() {
  [[ -n "${CARGO_REGISTRY_TOKEN:-}" ]] || die "CARGO_REGISTRY_TOKEN is not set (Gitea secret CARGO_REGISTRY_TOKEN)"
  local v c
  v="$(version)"
  for c in "${CRATES[@]}"; do
    if crate_published "$c" "$v"; then
      echo "$c $v is already on crates.io: skipped"
      continue
    fi
    echo "publishing $c $v"
    # cargo waits until the new version is in the index, so the next crate can depend on it.
    if ! cargo publish --locked --no-verify -p "$c"; then
      crate_published "$c" "$v" && { echo "$c $v is on crates.io after all"; continue; }
      die "cargo publish $c failed"
    fi
  done
}

publish_npm() {
  [[ -n "${NPM_TOKEN:-}" ]] || die "NPM_TOKEN is not set (Gitea secret NPM_TOKEN)"
  local v
  v="$(version)"
  if npm_published "$v"; then
    echo "$NPM_PACKAGE $v is already on npm: skipped"
    return
  fi
  pnpm --filter "$NPM_PACKAGE" build
  # npm reads the token from this file through ${NPM_TOKEN}: the token itself is never written or printed.
  local rc="$root/.tmp-test/sdk-publish.npmrc"
  mkdir -p "$(dirname "$rc")"
  printf '//registry.npmjs.org/:_authToken=${NPM_TOKEN}\n' >"$rc"
  echo "publishing $NPM_PACKAGE $v"
  if ! (cd "$NPM_DIR" && npm publish --userconfig "$rc" --access public --ignore-scripts); then
    rm -f "$rc"
    npm_published "$v" && { echo "$NPM_PACKAGE $v is on npm after all"; return; }
    die "npm publish failed"
  fi
  rm -f "$rc"
}

verify() {
  local v missing c i
  v="$(version)"
  for i in $(seq 1 40); do
    missing=()
    for c in "${CRATES[@]}"; do crate_published "$c" "$v" || missing+=("$c"); done
    npm_published "$v" || missing+=("$NPM_PACKAGE")
    if (( ${#missing[@]} == 0 )); then
      echo "every package is published at $v: ${CRATES[*]} (crates.io), $NPM_PACKAGE (npm)"
      return
    fi
    (( i == 40 )) || sleep 15
  done
  die "not visible at $v after 10 minutes: ${missing[*]}"
}

case "${1:-}" in
  check) check "${2:-}" ;;
  package-crates) package_crates ;;
  package-npm) package_npm ;;
  publish-crates) publish_crates ;;
  publish-npm) publish_npm ;;
  verify) verify ;;
  *) die "usage: $0 check <tag> | package-crates | package-npm | publish-crates | publish-npm | verify" ;;
esac
