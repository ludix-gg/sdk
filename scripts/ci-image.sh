#!/usr/bin/env bash
# Makes sure the CI image (.gitea/ci-image/Dockerfile) exists on the runner's Docker under <image>, building it when
# it is missing. An image of that name built from another version of the Dockerfile is refused: change the tag in
# ci.yml (the ci-image job and rust's container.image) along with the Dockerfile, so a run never uses the wrong packages.
#
#   bash scripts/ci-image.sh <image> [<dockerfile dir>]     (default dir: .gitea/ci-image)
set -euo pipefail
IMAGE="${1:?usage: bash scripts/ci-image.sh <image> [<dockerfile dir>]}"
DIR="${2:-.gitea/ci-image}"
sum=$(sha256sum "$DIR/Dockerfile" | cut -c1-16)
have=$(docker image inspect -f '{{ index .Config.Labels "ludix.ci-image.dockerfile" }}' "$IMAGE" 2>/dev/null || true)
if [ "$have" = "$sum" ]; then
  echo "ci-image: $IMAGE is up to date ($sum)"
  exit 0
fi
if [ -n "$have" ]; then
  echo "::error::ci-image: $IMAGE was built from another $DIR/Dockerfile ($have, now $sum); give it a new tag in ci.yml (the ci-image job and rust's container.image)" >&2
  exit 1
fi
echo "ci-image: building $IMAGE ($sum)"
docker build -q --label "ludix.ci-image.dockerfile=$sum" -t "$IMAGE" "$DIR"
