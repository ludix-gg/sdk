#!/usr/bin/env bash
# Publishes an SDK release: the four library crates to crates.io, then @ludix/sdk to npm. A tag sdk-v<version> runs
# two workflows, each calling this script step by step:
#   .gitea/workflows/sdk-release.yml (Gitea)   the crates, with the Gitea secret CARGO_REGISTRY_TOKEN
#   .github/workflows/sdk-npm.yml (GitHub mirror) @ludix/sdk, through npm trusted publishing (OIDC, no token), and only
#                                              once every crate is on crates.io at the version
# ci.yml runs the packaging dry runs.
#
#   bash scripts/sdk-publish.sh check <tag>      the tag names the workspace version, the commit is on origin/main,
#                                                version-check passes (needs node; run after `pnpm install`)
#   bash scripts/sdk-publish.sh package-crates   `cargo package` of the four crates together, each one compiled from its
#                                                packaged sources against the others' packaged sources (the dry run)
#   bash scripts/sdk-publish.sh package-npm      builds and tests @ludix/sdk, then `npm pack --dry-run` (the dry run)
#   bash scripts/sdk-publish.sh publish-crates   needs CARGO_REGISTRY_TOKEN
#   bash scripts/sdk-publish.sh verify-crates    waits until every crate is visible at the version (up to 10 min)
#   bash scripts/sdk-publish.sh wait-crates      the same wait, up to 150 min: long enough for the whole Gitea job
#   bash scripts/sdk-publish.sh publish-npm      npm publish with trusted publishing; needs npm >= 11.5.1 and an OIDC
#                                                token (GitHub Actions with id-token: write)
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

# Waits until every crate is on crates.io at the workspace version, polling every 30 s for up to <minutes>.
wait_crates() {
  local minutes="$1" v missing c deadline
  v="$(version)"
  deadline=$(( $(date +%s) + minutes * 60 ))
  while :; do
    missing=()
    for c in "${CRATES[@]}"; do crate_published "$c" "$v" || missing+=("$c"); done
    if (( ${#missing[@]} == 0 )); then
      echo "every crate is on crates.io at $v: ${CRATES[*]}"
      return
    fi
    (( $(date +%s) < deadline )) || die "not on crates.io at $v after $minutes minutes: ${missing[*]}"
    echo "waiting for crates.io: ${missing[*]} not at $v yet"
    sleep 30
  done
}

# npm trusted publishing needs npm 11.5.1 or later.
npm_new_enough() {
  local have
  have="$(npm --version)" || die "npm is not installed"
  node -e '
    const [a, b] = [process.argv[1], "11.5.1"].map((v) => v.split(/[.-]/).slice(0, 3).map(Number));
    for (let i = 0; i < 3; i++) if (a[i] !== b[i]) process.exit(a[i] > b[i] ? 0 : 1);
  ' "$have"
}

publish_npm() {
  local v
  v="$(version)"
  if npm_published "$v"; then
    echo "$NPM_PACKAGE $v is already on npm: skipped"
    return
  fi
  npm_new_enough || die "npm $(npm --version) is too old for trusted publishing (needs 11.5.1 or later)"
  [[ -n "${ACTIONS_ID_TOKEN_REQUEST_URL:-}" ]] || die "no OIDC token available: run from .github/workflows/sdk-npm.yml (id-token: write)"
  # Never publish ahead of the crates: a failed crates release must not leave a newer @ludix/sdk on npm.
  wait_crates 1
  pnpm --filter "$NPM_PACKAGE" build
  echo "publishing $NPM_PACKAGE $v (trusted publishing)"
  # No token anywhere: npm exchanges the workflow's OIDC token for a short-lived publish token, and adds provenance.
  if ! (cd "$NPM_DIR" && npm publish --access public --ignore-scripts); then
    npm_published "$v" && { echo "$NPM_PACKAGE $v is on npm after all"; return; }
    die "npm publish failed"
  fi
}

case "${1:-}" in
  check) check "${2:-}" ;;
  package-crates) package_crates ;;
  package-npm) package_npm ;;
  publish-crates) publish_crates ;;
  verify-crates) wait_crates 10 ;;
  wait-crates) wait_crates 150 ;;
  publish-npm) publish_npm ;;
  *) die "usage: $0 check <tag> | package-crates | package-npm | publish-crates | verify-crates | wait-crates | publish-npm" ;;
esac
