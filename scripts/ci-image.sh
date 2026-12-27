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
# A container that is never started keeps the image for the run's later jobs: when the disk is low, the runner's cleanup
# (the ludix repo's ops/ci-runner/compose.yaml) removes older images that no container uses, also between two jobs of a
# run. It knows these containers by the label, and removes them after 12 hours.
hold() { docker create --pull never --label ludix.ci-hold "$IMAGE" true > /dev/null; }
if [ -n "$FRESH" ]; then
  echo "ci-image: building $IMAGE from scratch ($sum)"
  docker build -q --no-cache --pull --label "ludix.ci-image.dockerfile=$sum" -t "$IMAGE" "$DIR"
  hold
  exit 0
fi
have=$(docker image inspect -f '{{ index .Config.Labels "ludix.ci-image.dockerfile" }}' "$IMAGE" 2>/dev/null || true)
if [ "$have" = "$sum" ] && hold; then   # not held: just removed, so build it
  echo "ci-image: $IMAGE is up to date ($sum)"
  exit 0
fi
if [ -n "$have" ] && [ "$have" != "$sum" ]; then
  echo "::error::ci-image: $IMAGE was built from another $DIR/Dockerfile ($have, now $sum); give it a new tag in ci.yml (the ci-image job and rust's container.image)" >&2
  exit 1
fi
echo "ci-image: building $IMAGE ($sum)"
docker build -q --label "ludix.ci-image.dockerfile=$sum" -t "$IMAGE" "$DIR"
hold
