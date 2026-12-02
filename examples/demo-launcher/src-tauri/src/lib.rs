//! Demo launcher: two games and launcher self-update on the Ludix launcher core
//! (`ludix-launcher`), with a React page built on `@ludix/launcher-kit`.
//!
//! Everything native comes from the core: it registers both games with `tauri-plugin-ludix`,
//! plus the updater, process, autostart, window-state, opener and dialog plugins, and exposes
//! `config`, `prefs`, `set_prefs`, `play`, `set_install_dir` and `open_url` to the page. The
//! page never calls the plugin's `launch`: `play` builds the argv natively (and the demo has no
//! launch options, so games start with none).
//!
//! `launcher.config.json` is the baked config (`spec/config.schema.json`, without `template`:
//! the demo is not a template). It holds placeholders (project ids, public keys); the updater's
//! minisign key is `plugins.updater.pubkey` in tauri.conf.json. `tests/config.rs` checks that
//! neither file allows insecure updater transport.

/// The baked launcher config, compiled in.
pub const CONFIG: &str = include_str!("../launcher.config.json");

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    ludix_launcher::run(tauri::generate_context!(), CONFIG);
}
