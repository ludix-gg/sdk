# Ludix SDK

Client side of [Ludix](https://ludix.gg), the hosted update service for game launchers: everything a launcher needs to
check, download, verify, repair and launch games, and to update itself.

| Part | Path | What it is |
| --- | --- | --- |
| `ludix-core` | `crates/core` | Rust library: update plan, download, signature and hash checks, atomic install, install lock |
| `ldx` | `crates/cli` | Command line tool: push releases, manage channels, sync and verify installs; check, build and sign launcher installers (`ldx launcher build`) |
| `ludix-spec` | `crates/spec` | Tauri-free rules shared by `ldx` and the launcher: the baked config, template and build-config checks, launch-option patterns |
| `tauri-plugin-ludix` | `crates/tauri-plugin-ludix` | Tauri v2 plugin over `ludix-core`; owns all file and process access |
| `@ludix/sdk` | `packages/sdk` | Typed JavaScript API for launcher UIs |
| Demo launcher | `examples/demo-launcher` | Two games plus launcher self-update, on the launcher core and kit, with mocked news |
| Test vectors | `spec/vectors` | Path rules and signed releases every client and server implementation must agree on |

Guide and API reference: [docs/sdk.md](docs/sdk.md) (generated API pages in [docs/sdk/api](docs/sdk/api/README.md)).

## Versions and tags

`ldx` and the SDK are released separately. `ldx` has its own version in `crates/cli/Cargo.toml` and is tagged
`ldx-v<version>`; that tag builds and publishes it to `https://cdn.ludix.gg/ldx/<version>/`
(`.gitea/workflows/ldx-release.yml`). Every other crate and package shares the workspace version and is tagged
`sdk-v<version>`; that tag, on a main commit, publishes `ludix-core`, `ludix-spec`, `tauri-plugin-ludix` and
`ludix-launcher` to crates.io from Gitea (`.gitea/workflows/sdk-release.yml`, with the repository secret
`CARGO_REGISTRY_TOKEN`), then `@ludix/sdk` to npm from the GitHub mirror (`.github/workflows/sdk-npm.yml`, npm trusted
publishing: no token). The npm job waits up to 150 minutes for all four crates to appear on crates.io and publishes
nothing if they don't; once they are there, rerun it. Both run `scripts/sdk-publish.sh`, and a rerun skips what is
already published. `@ludix/launcher-kit` is not published. The tags `v0.2.0` and `v0.2.1` are SDK releases from before the
split, when `ldx` shipped with the SDK. The two sides stay compatible through the update format (`schema` in pointers and manifests) and the
install's `.ludix/state.json` (`schema` too): a client refuses an update in a newer format before touching the
install, and ignores a state file a newer client wrote. See [CHANGELOG.md](CHANGELOG.md).

## Develop

Rust (Linux needs the Tauri system packages, e.g. `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`):

```
cargo fmt --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
```

JavaScript (pnpm):

```
pnpm install
pnpm --filter @ludix/sdk build
pnpm -r typecheck && pnpm -r test
pnpm --filter @ludix/sdk docs:check   # generated API docs are up to date
```

The end-to-end tests (`crates/cli/tests/e2e.rs`, `examples/demo-launcher/src-tauri/tests/e2e.rs`) are ignored by
default: they need a running Ludix server stack and are run from the server's own CI.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you, as
defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
