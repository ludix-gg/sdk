# The CI image for jobs that build the Tauri crates (ci.yml: rust): the runner's own job image plus the Tauri system
# packages, so no job unpacks them again (that apt step took 15-28 minutes on the busy runner). The `ci-image` job
# builds it on the runner's Docker when it is missing, as ludix-build-ci:sdk-<n> (its own name: the launcher-saas
# repo has its own Dockerfile). Changing this file means a new tag in ci.yml (the ci-image job and rust's
# container.image): the job refuses an existing image built from another version of this file.
FROM docker.gitea.com/runner-images:ubuntu-latest
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev libxdo-dev \
      libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev \
      libjavascriptcoregtk-4.1-dev \
    && rm -rf /var/lib/apt/lists/*
