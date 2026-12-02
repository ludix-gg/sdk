# Changelog

All crates and public packages share one version (lockstep), enforced by
`pnpm --filter version-check run check`.

## 0.2.0 (unreleased)

- Lockstep versioning: `ludix-core`, `ludix-cli`, `tauri-plugin-ludix` and `@ludix/sdk` now share the workspace version.
- CI runs the version check in the `js` job.

## 0.1.x

Initial releases (0.1.0): core crate, `ldx` CLI, Tauri plugin and the `@ludix/sdk` JavaScript API.
