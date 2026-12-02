# Changelog

All crates and public packages share one version (lockstep), enforced by
`pnpm --filter version-check run check`.

## 0.2.0 (2026-12-02)

### Breaking

- `ludix:default` no longer includes `allow-launch`. Apps that launch games must grant `ludix:allow-launch` explicitly in their capabilities.

### Added

- Lockstep versioning: `ludix-core`, `ludix-cli`, `tauri-plugin-ludix` and `@ludix/sdk` share the workspace version, enforced by `pnpm --filter version-check run check` (run in the `js` CI job).
- `set_install_dir` in the plugin, to re-point an installed game at a different folder.
- JSON schemas for `template.json` and the build `config.json` (`spec/`), with fixtures.
- `ludix-launcher`: the native launcher core, including `open_url`.
- `@ludix/launcher-kit`: template and config validation (`checkTemplate`, `checkConfig`) and launcher UI helpers.
- The demo launcher is rebuilt on `ludix-launcher` and `@ludix/launcher-kit`.

## 0.1.x

Initial releases (0.1.0): core crate, `ldx` CLI, Tauri plugin and the `@ludix/sdk` JavaScript API.
