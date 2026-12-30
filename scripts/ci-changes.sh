#!/usr/bin/env bash
# Which CI jobs (.gitea/workflows/ci.yml) a change needs: prints `<job>=true|false` for every job, and appends the
# same lines to $GITHUB_OUTPUT when it is set (the `changes` job's outputs).
#
#   bash scripts/ci-changes.sh <base> <head>   the files changed on <head> since it left <base> (git diff base...head)
#   bash scripts/ci-changes.sh -               the changed files on stdin, one per line
#   bash scripts/ci-changes.sh --all           every job (tags, workflow_dispatch)
#
# A file no job reads (Markdown outside packages/ and docs/sdk/, the rest of docs/, licences) needs nothing: a
# pull request of only such files runs no job but ci.yml's `ci-ok` gate, which then passes. A file the rules below don't
# place runs every job, so a new folder is tested until someone maps it.
set -euo pipefail

JOBS=(rust js)
declare -A need=()

all() { for j in "${JOBS[@]}"; do need[$j]=1; done; }
add() { for j in "$@"; do need[$j]=1; done; }

# Read by no job. Markdown that tests read stays in: docs/sdk/ (the generated API reference, docs:check) and
# packages/ (the kit's fonts/LICENSES.md).
ignored() {
  case "$1" in
    packages/*|docs/sdk/*|.github/workflows/sdk-npm.yml) return 1 ;;
    *.md|docs/*|.claude/*|LICENSE*|*/LICENSE*|.github/*) return 0 ;;
  esac
  return 1
}

place() {
  case "$1" in
    .gitea/workflows/ci.yml|scripts/ci-changes.sh|.gitattributes) all ;;
    .gitea/ci-image/*) add rust ;;   # the image rust runs in
    # The kit reads crates/ and spec/ (schemas, fonts, texts), the version check reads every Cargo.toml, and the demo
    # launcher is both a crate and a pnpm package.
    Cargo.toml|Cargo.lock|crates/*|spec/*|examples/*|.cargo/*|rust-toolchain*|rustfmt.toml|clippy.toml) add rust js ;;
    tools/old-core/*) add rust ;;
    packages/*|tools/*|docs/sdk/*|package.json|pnpm-lock.yaml|pnpm-workspace.yaml|.npmrc) add js ;;
    scripts/ldx-*|.gitea/workflows/ldx-*.yml) add rust ;;   # ldx-linux builds ldx as the ldx workflows do
    scripts/sdk-publish.sh|.gitea/workflows/sdk-release.yml|.github/workflows/sdk-npm.yml) add rust js ;;   # the SDK release and its dry runs
    *) all ;;
  esac
}

files() {
  case "${1:-}" in
    -) cat ;;
    *)
      local base="${1:?usage: bash scripts/ci-changes.sh <base> <head> | - | --all}" head="${2:-HEAD}"
      if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
        echo "ci-changes: base $base is not in this clone; running every job" >&2
        echo .gitea/workflows/ci.yml
        return
      fi
      # --no-renames: a moved file counts where it was too (a move out of spec/ still needs the tests that read it)
      git diff --name-only --no-renames "$base...$head"
      ;;
  esac
}

if [ "${1:-}" = "--all" ]; then
  all
elif ! list=$(files "$@"); then
  # Never skip a job because the list failed (no merge base, a missing argument): run them all.
  echo "ci-changes: could not list the changed files; running every job" >&2
  all
else
  n=0
  while IFS= read -r f; do
    f="${f%$'\r'}"
    [ -n "$f" ] || continue
    if ignored "$f"; then
      echo "ci-changes: $f (no job reads it)" >&2
      continue
    fi
    n=$((n + 1))
    place "$f"
  done <<< "$list"
  echo "ci-changes: $n file(s) that a job reads" >&2
fi

for j in "${JOBS[@]}"; do
  line="$j=$([ -n "${need[$j]:-}" ] && echo true || echo false)"
  echo "$line"
  [ -z "${GITHUB_OUTPUT:-}" ] || echo "$line" >> "$GITHUB_OUTPUT"
done
