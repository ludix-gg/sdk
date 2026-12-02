//! Demo launcher: two games and launcher self-update on `tauri-plugin-ludix`.
//!
//! Games, CDN and the launcher channel come from `plugins.ludix` in tauri.conf.json; the
//! updater's minisign public key from `plugins.updater.pubkey`. The page script drives
//! everything through `@ludix/sdk` and restarts with `@tauri-apps/plugin-process`.
//!
//! The shipped config holds placeholders (project ids, public keys, updater pubkey) and an
//! https CDN. To point a dev build at a local Ludix server stack, override
//! `plugins` with `pnpm tauri dev --config <file>`: `ludix.cdn` = `http://localhost:9000/public`,
//! real project ids/keys, and `updater.dangerousInsecureTransportProtocol: true`
//! (release builds of tauri-plugin-updater refuse http endpoints otherwise). Never ship that
//! flag; `tests/config.rs` asserts the shipped config does not set it.

use tauri::plugin::TauriPlugin;
use tauri::{Builder, Runtime};

/// Register the plugins the demo needs on `builder`: the given Ludix plugin, the updater
/// (used by `launcher_check`/`launcher_install`) and process (`relaunch()` after an install).
/// The app passes `tauri_plugin_ludix::init()`; the end-to-end test passes a plugin configured
/// from code against the local stack, so both run the same registration.
pub fn with_plugins<R: Runtime, C: serde::de::DeserializeOwned + 'static>(
    builder: Builder<R>,
    ludix: TauriPlugin<R, C>,
) -> Builder<R> {
    builder
        .plugin(ludix)
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    with_plugins(tauri::Builder::default(), tauri_plugin_ludix::init())
        .run(tauri::generate_context!())
        .expect("error while running the demo launcher");
}
