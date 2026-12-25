#!/usr/bin/env bash
# Makes sure the CI image (.gitea/ci-image/Dockerfile) exists on the runner's Docker under <image>, building it when
# it is missing. An image of that name built from another version of the Dockerfile is refused: change the tag in
# ci.yml (the ci-image job and rust's container.image) along with the Dockerfile, so a run never uses the wrong packages.
#
#   bash scripts/ci-image.sh [--fresh] <image> [<dockerfile dir>]     (default dir: .gitea/ci-image)
#
# --fresh (release jobs): always builds, with no layer cache and the base image pulled again, so a release never runs
# in an image that another job built.
set -euo pipefail
FRESH=
if [ "${1:-}" = --fresh ]; then FRESH=1; shift; fi
IMAGE="${1:?usage: bash scripts/ci-image.sh [--fresh] <image> [<dockerfile dir>]}"
DIR="${2:-.gitea/ci-image}"
sum=$(sha256sum "$DIR/Dockerfile" | cut -c1-16)
if [ -n "$FRESH" ]; then
  echo "ci-image: building $IMAGE from scratch ($sum)"
  docker build -q --no-cache --pull --label "ludix.ci-image.dockerfile=$sum" -t "$IMAGE" "$DIR"
  exit 0
fi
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
