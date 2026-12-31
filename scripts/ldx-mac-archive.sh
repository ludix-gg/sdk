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
#   3. commit ldx-mac.txt alone, and tag that commit
#
# The registry is only a place to keep it: whatever is there, the release takes a file with this hash or none.
#
#   scripts/ldx-mac-archive.sh record <archive>   writes ldx-mac.txt for HEAD; commit it alone, then tag that commit
#   scripts/ldx-mac-archive.sh fetch <file>       downloads the archive of this commit's release and checks it
#                                                 (GITEA_TOKEN: may read the packages of ludix-gg)
set -euo pipefail

package="https://git.server.xpo/api/packages/ludix-gg/generic/ldx-mac"
name="ldx-universal-apple-darwin.tar.gz"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
stop() { echo "ldx-mac-archive: $*" >&2; exit 1; }
version="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' crates/cli/Cargo.toml | head -1)"
[[ -n "$version" ]] || stop "can't read the version from crates/cli/Cargo.toml"

case "${1:-}" in
  record)
    [[ $# -eq 2 && -f "$2" ]] || { echo "usage: $0 record <archive>" >&2; exit 2; }
    [[ "$(basename "$2")" == "$name" ]] || stop "the archive must be called $name"
    [[ -z "$(git status --porcelain --untracked-files=no)" ]] || stop "the checkout has uncommitted changes"
    sha="$(sha256sum "$2" | cut -d' ' -f1)"
    echo "$version $(git rev-parse HEAD) $sha" > ldx-mac.txt
    echo "wrote ldx-mac.txt: $(cat ldx-mac.txt)"
    echo "upload the archive: gt package upload ldx-mac $version-${sha:0:12} $2 --owner ludix-gg"
    ;;
  fetch)
    [[ $# -eq 2 ]] || { echo "usage: $0 fetch <file>" >&2; exit 2; }
    how="Build it with scripts/ldx-dist-mac.sh, or run the workflow by hand on the tag with \"without Mac\""
    [[ -f ldx-mac.txt ]] || stop "ldx $version has no Mac archive (no ldx-mac.txt). $how"
    read -r for_version commit sha < ldx-mac.txt
    [[ "$commit" =~ ^[0-9a-f]{40}$ && "$sha" =~ ^[0-9a-f]{64}$ ]] || stop "ldx-mac.txt can't be read"
    [[ "$for_version" == "$version" ]] || stop "ldx-mac.txt is for ldx $for_version, not $version. $how"
    git cat-file -e "$commit^{commit}" 2>/dev/null || stop "commit $commit of ldx-mac.txt isn't in this checkout"
    changed="$(git diff --name-only "$commit" HEAD | grep -vx "ldx-mac.txt" || true)"
    [[ -z "$changed" ]] || stop "the Mac archive was built from other source; changed since then:"$'\n'"$changed"$'\n'"$how"
    curl -fsSL --retry 3 ${GITEA_TOKEN:+-H "Authorization: token $GITEA_TOKEN"} \
      -o "$2" "$package/$version-${sha:0:12}/$name" || stop "the Mac archive isn't in the package registry"
    [[ "$(sha256sum "$2" | cut -d' ' -f1)" == "$sha" ]] || { rm -f "$2"; stop "the Mac archive isn't the one in ldx-mac.txt"; }
    echo "Mac archive of ldx $version, built from $commit: $sha"
    ;;
  *) echo "usage: $0 record <archive> | $0 fetch <file>" >&2; exit 2 ;;
esac
