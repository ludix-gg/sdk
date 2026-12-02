//! Native core of a Ludix launcher template. A template's `main.rs` is one line:
//!
//! ```ignore
//! ludix_launcher::run(tauri::generate_context!(), include_str!("../launcher.config.json"));
//! ```
//!
//! `launcher.config.json` is the build's resolved config (see [`spec`]). [`run`] registers every
//! game with `tauri-plugin-ludix`, plus the updater, process, autostart, window-state, opener
//! and dialog plugins and this crate's own plugin (`ludix-launcher`), whose commands the page calls through
//! `@ludix/launcher-kit`:
//!
//! | command           | returns        |                                                      |
//! |-------------------|----------------|------------------------------------------------------|
//! | `config`          | [`spec::PublicConfig`] | values, launch-option definitions, game ids, version; no keys |
//! | `prefs`           | [`prefs::Prefs`] | saved player preferences                           |
//! | `set_prefs`       | [`prefs::Prefs`] | validate, apply autostart, save                    |
//! | `play`            | `LaunchedDto`  | launch with argv built here from the saved choices   |
//! | `set_install_dir` | `GameInfo`     | re-point a game, remembered across starts            |
//! | `open_url`        | `()`           | open an http(s) URL in the system browser            |
//!
//! Errors are the plugin's `{kind, message}`.
//!
//! # Capability
//!
//! What a template's page needs (`src-tauri/capabilities/default.json`), and nothing more:
//!
//! ```json
//! {
//!   "$schema": "../gen/schemas/desktop-schema.json",
//!   "identifier": "default",
//!   "windows": ["main"],
//!   "permissions": [
//!     "core:default",
//!     "core:window:allow-start-dragging",
//!     "core:window:allow-internal-toggle-maximize",
//!     "core:window:allow-minimize",
//!     "core:window:allow-toggle-maximize",
//!     "core:window:allow-close",
//!     "ludix-launcher:default",
//!     "ludix:allow-games",
//!     "ludix:allow-status",
//!     "ludix:allow-check",
//!     "ludix:allow-update",
//!     "ludix:allow-verify",
//!     "ludix:allow-repair",
//!     "ludix:allow-cancel",
//!     "ludix:allow-launcher-check",
//!     "ludix:allow-launcher-install",
//!     "dialog:allow-open",
//!     "process:allow-restart"
//!   ]
//! }
//! ```
//!
//! Never grant `ludix:allow-launch` (the first game accepts extra args, and only the core may
//! pass them), `ludix:allow-register`, or any `opener:*` permission (links go through the core's
//! `open_url`, which accepts only http/https).
//!
//! Window state is remembered with `tauri-plugin-window-state` (size, position, maximised).

pub mod args;
mod commands;
pub mod prefs;
pub mod spec;
pub mod web;

use spec::BakedConfig;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::plugin::{Builder as PluginBuilder, TauriPlugin};
use tauri::{Manager, Runtime};
use tauri_plugin_ludix::LudixExt;

/// The core's managed state.
pub(crate) struct Core {
    pub baked: BakedConfig,
    pub prefs_path: PathBuf,
    /// Held across save, so concurrent writers never lose an update.
    pub prefs: Mutex<prefs::Prefs>,
}

impl Core {
    pub fn prefs(&self) -> std::sync::MutexGuard<'_, prefs::Prefs> {
        self.prefs.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Parse `baked` and run the launcher. Exits with a message on stderr if the baked config is
/// invalid (bad JSON, a launch-option pattern that does not compile, ...).
pub fn run(context: tauri::Context<tauri::Wry>, baked: &'static str) {
    let baked = match BakedConfig::parse(baked) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("ludix-launcher: {e}");
            std::process::exit(1);
        }
    };
    with_plugins(tauri::Builder::default(), baked)
        .run(context)
        .expect("error while running the launcher");
}

/// Register on `builder` everything [`run`] uses: ludix (every baked game), updater (with the
/// baked minisign key, if any), process, autostart, window-state, opener, dialog and the core
/// plugin. Order
/// matters: the core's setup applies saved install dirs through the ludix plugin.
pub fn with_plugins<R: Runtime>(
    builder: tauri::Builder<R>,
    baked: BakedConfig,
) -> tauri::Builder<R> {
    let ludix = tauri_plugin_ludix::init_with_config(baked.plugin_config());
    with_plugins_and_ludix(builder, baked, ludix)
}

/// [`with_plugins`] with `ludix` registered in place of the Ludix plugin it would build. `ludix`
/// must be configured with `baked.plugin_config()` (install dirs may differ). Rust-only, for
/// tests that need the plugin's custom fetcher (`init_with_config_and_fetcher`) while keeping
/// the rest of the launcher's registration.
pub fn with_plugins_and_ludix<R: Runtime>(
    builder: tauri::Builder<R>,
    baked: BakedConfig,
    ludix: TauriPlugin<R>,
) -> tauri::Builder<R> {
    let mut updater = tauri_plugin_updater::Builder::new();
    if let Some(key) = &baked.system.updater_pubkey {
        updater = updater.pubkey(key);
    }
    builder
        .plugin(ludix)
        .plugin(updater.build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        // Only the core opens URLs (`open_url`, http/https only): no JS link interception, and
        // the page gets no `opener:*` permission.
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        // The install folder picker (`open({directory: true})` from the page: `dialog:allow-open`).
        .plugin(tauri_plugin_dialog::init())
        .plugin(init(baked))
}

/// The core plugin alone (`ludix-launcher`). Needs the ludix plugin registered before it.
pub fn init<R: Runtime>(baked: BakedConfig) -> TauriPlugin<R> {
    PluginBuilder::<R>::new("ludix-launcher")
        .invoke_handler(tauri::generate_handler![
            commands::config,
            commands::prefs,
            commands::set_prefs,
            commands::play,
            commands::set_install_dir,
            commands::open_url
        ])
        .setup(move |app, _| {
            let prefs_path = app.path().app_data_dir()?.join(prefs::FILE_NAME);
            let mut saved = prefs::load(&prefs_path, &baked.launch_options, &baked.game_ids());
            // Re-point games the player moved. A folder that no longer resolves is forgotten and
            // the game keeps its system default.
            let ludix = app.ludix();
            saved
                .install_dirs
                .retain(|id, dir| match ludix.set_install_dir(id, dir) {
                    Ok(_) => true,
                    Err(e) => {
                        eprintln!("ludix-launcher: ignoring saved install folder of {id:?}: {e}");
                        false
                    }
                });
            app.manage(Core {
                baked,
                prefs_path,
                prefs: Mutex::new(saved),
            });
            Ok(())
        })
        .build()
}
