#!/usr/bin/env bash
# The Mac archive of an ldx release. CI has no Mac, so scripts/ldx-dist-mac.sh builds it on one before the release is
# tagged. It waits in Gitea's package registry (generic package ldx-mac of ludix-gg), and ldx-mac.txt in this repo says
# which file belongs to the release, in one line:
#
#   <version> <commit it was built from> <sha256>
#
# Before a release, on the commit with the new version:
#   1. on a Mac: cargo test --workspace --all-features, then scripts/ldx-dist-mac.sh --env production --out <dir>
#   2. scripts/ldx-mac-archive.sh record <dir>/ldx-universal-apple-darwin.tar.gz, and the upload it prints
#   3. merge ldx-mac.txt alone, and tag that commit. Nothing else may reach main from step 1 until the tag
# docs/runbook.md of the ludix repo has the whole release ("ldx downloads").
#
# The registry is only a place to keep it: whatever is there, the release takes a file with this hash or none.
#
#   scripts/ldx-mac-archive.sh record <archive>   writes ldx-mac.txt, for the commit the archive was built from
#                                                 (<archive>.commit, next to it), which must be HEAD
#   scripts/ldx-mac-archive.sh fetch <file>       downloads the archive of this commit's release and checks it
#   scripts/ldx-mac-archive.sh check              only asks whether the registry can be read from here
#
# No token: ludix-gg is a public organization, so anyone who reaches Gitea can read its packages. A file that isn't
# there is a 404; 401 or 403 means that reading is no longer allowed.
set -euo pipefail

package="https://git.server.xpo/api/packages/ludix-gg/generic/ldx-mac"
name="ldx-universal-apple-darwin.tar.gz"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
stop() { echo "ldx-mac-archive: $*" >&2; exit 1; }
version="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' crates/cli/Cargo.toml | head -1)"
[[ -n "$version" ]] || stop "can't read the version from crates/cli/Cargo.toml"

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
# Downloads <url> to <file>; prints the HTTP status, 000 when there was no answer.
get() { curl -sSL --retry 3 --connect-timeout 20 -o "$2" -w '%{http_code}' "$1" || true; }
unreadable() { stop "the package registry can't be read (HTTP $1; 000: no connection or a certificate it doesn't trust)"; }

case "${1:-}" in
  record)
    [[ $# -eq 2 && -f "$2" ]] || { echo "usage: $0 record <archive>" >&2; exit 2; }
    [[ "$(basename "$2")" == "$name" ]] || stop "the archive must be called $name"
    [[ -f "$2.commit" ]] || stop "$2.commit isn't there: only a production build of scripts/ldx-dist-mac.sh has it"
    read -r commit built < "$2.commit" || true   # false without a newline at the end
    [[ "$(git rev-parse HEAD)" == "$commit" ]] || stop "the archive was built from $commit, but this checkout is at $(git rev-parse HEAD)"
    [[ -z "$(git status --porcelain --untracked-files=no -- . ':!ldx-mac.txt')" ]] || stop "the checkout has uncommitted changes"
    sha="$(sha256 "$2")"
    [[ "$built" == "$sha" ]] || stop "$2.commit is for another archive"
    echo "$version $commit $sha" > ldx-mac.txt
    echo "wrote ldx-mac.txt: $(cat ldx-mac.txt)"
    echo "upload the archive: gt package upload ldx-mac $version-${sha:0:12} $2 --owner ludix-gg"
    ;;
  fetch)
    [[ $# -eq 2 ]] || { echo "usage: $0 fetch <file>" >&2; exit 2; }
    how="Build it with scripts/ldx-dist-mac.sh, or run the workflow by hand on the tag with \"without Mac\""
    [[ -f ldx-mac.txt ]] || stop "ldx $version has no Mac archive (no ldx-mac.txt). $how"
    read -r for_version commit sha < ldx-mac.txt || true
    [[ "$(grep -c '' ldx-mac.txt)" == 1 && "$commit" =~ ^[0-9a-f]{40}$ && "$sha" =~ ^[0-9a-f]{64}$ ]] || stop "ldx-mac.txt can't be read"
    [[ "$for_version" == "$version" ]] || stop "ldx-mac.txt is for ldx $for_version, not $version. $how"
    git cat-file -e "$commit^{commit}" 2>/dev/null || stop "commit $commit of ldx-mac.txt isn't in this checkout"
    changed="$(git diff --no-renames --name-only "$commit" HEAD -- . ':!ldx-mac.txt')" || stop "can't compare with commit $commit"
    [[ -z "$changed" ]] || stop "the Mac archive was built from other source; changed since then:"$'\n'"$changed"$'\n'"$how"
    status="$(get "$package/$version-${sha:0:12}/$name" "$2")"
    case "$status" in
      200) ;;
      404) rm -f "$2"; stop "the Mac archive isn't in the package registry (package ldx-mac, version $version-${sha:0:12})" ;;
      *) rm -f "$2"; unreadable "$status" ;;
    esac
    [[ "$(sha256 "$2")" == "$sha" ]] || { rm -f "$2"; stop "the Mac archive isn't the one in ldx-mac.txt"; }
    echo "Mac archive of ldx $version, built from $commit: $sha"
    ;;
  check)
    # A version that never exists: 404 says that the question was allowed.
    status="$(get "$package/0.0.0-none/$name" /dev/null)"
    [[ "$status" == 404 || "$status" == 200 ]] || unreadable "$status"
    echo "the package registry can be read from here (HTTP $status)"
    ;;
  *) echo "usage: $0 record <archive> | $0 fetch <file> | $0 check" >&2; exit 2 ;;
esac
