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
