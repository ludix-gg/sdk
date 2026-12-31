# Maintainers

## After an SDK release

Add the new version to `tools/old-core` (its `Cargo.toml` and the list in `src/main.rs`) and run
`cargo run --locked -- --check-listed` there. The `old-core` job checks that every released `ludix-core` still accepts
today's updates, and it fails on every pull request until the version crates.io has is listed.

# Pinned CI dependencies

The release workflows (`.gitea/workflows/ldx-release.yml`, `ldx-commit.yml`, `sdk-release.yml`) and `ci.yml` use
every action at a full commit sha, with the tag it was taken from in a comment. Release jobs use no shared cache
(no `rust-cache`, no `cache: pnpm`), and `sdk-release` builds its image with `scripts/ci-image.sh --fresh`.

## Moving an action to a newer version

1. Find the tag's commit on the action's own repository, for example
   `git ls-remote https://github.com/actions/checkout refs/tags/v4.4.0`. For an annotated tag, use the `^{}` line
   (the commit), not the tag object. For `dtolnay/rust-toolchain`, which is used by branch name, use the branch
   head, and keep the `toolchain:` input that names the version.
2. Read what changed between the old and the new commit.
3. Replace the sha everywhere the action is used (`grep -rn "uses: <owner>/<name>@" .gitea .github`) and update the
   tag comment next to each one.
4. Push on a branch: `ci.yml` runs the changed workflows' builds (`ldx-linux` for the ldx scripts and workflows).

The Gitea runner has no node24, so actions that moved to node24 stay at their last node20 release (see the comments).

## The AWS CLI (ldx publish jobs)

`scripts/ldx-awscli.sh` installs one pinned version. It is checked against AWS's PGP signature with the key in
`scripts/keys/aws-cli.asc` (pinned by fingerprint), and against a sha256 recorded when the version was pinned. To
move to a newer version:

1. Set `AWSCLI_VERSION` in the script.
2. Run `bash scripts/ldx-awscli.sh --print-sha`: it checks the signature, then prints the zip's sha256.
3. Put that value in `AWSCLI_SHA256`, run `bash scripts/ldx-awscli.sh --check`, and push. `ci.yml` runs `--check` too.

AWS's key expires on 2027-07-01. When AWS publishes the extended key on the AWS CLI install page, replace
`scripts/keys/aws-cli.asc` and check that the fingerprint is still `FB5D B77F D5C1 18B8 0511 ADA8 A631 0ACC 4672 475C`.
A new fingerprint means a new key: change `AWS_KEY_FINGERPRINT` only after checking it on AWS's page.
