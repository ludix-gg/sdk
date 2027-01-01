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
//! | `config`          | [`spec::PublicConfig`] | values, launch-option definitions (first game and per game), game ids, version; no keys |
//! | `prefs`           | [`prefs::Prefs`] | saved player preferences                           |
//! | `set_prefs`       | [`prefs::Prefs`] | validate, apply autostart, save                    |
//! | `play`            | `LaunchedDto`  | launch a game with argv built here from its options and saved choices |
//! | `set_install_dir` | `GameInfo`     | re-point a game, remembered across starts            |
//! | `open_url`        | `()`           | open an http(s) URL in the system browser            |
//! | `server_status`   | [`status::ServerStatus`] | GET the baked `values.statusUrl` (with `gameId`, that game's own `values.games[<id>].statusUrl`) (5 s, 64 KB): `{online, players?}` |
//! | `discord_widget` | [`discord::DiscordWidget`] | GET Discord's public `widget.json` of a server id (5 s, 256 KB): `{name, presenceCount, instantInvite?}` |
//! | `news`            | [`content::News`] | GET `news.json` of the launcher (or, with `gameId`, of that game) from the baked CDN (5 s, 64 KB): `{updatedAt, posts}` with vetted links and images |
//! | `welcome`         | [`content::Welcome`] | GET `welcome.json`, launcher or per game (5 s, 128 KB): `{updatedAt, markdown}` |
//! | `game_status`   | [`game_status::GameStatus`] | GET `status.json`, launcher or per game (5 s, 16 KB): `{updatedAt, status, message?, players?}` |
//! | `release_notes`   | [`notes::ReleaseNotes`] | GET a game's `notes/{channel}.json` (5 s, 2 MB): `{updatedAt, channel, releases}`, newest first |
//! | `unseen_release_notes` | [`notes::ReleaseNote`] or `null` | the installed release's notes if the player has not seen them (a fresh install records silently) |
//! | `mark_release_notes_seen` | `()` | remember the release whose notes were shown (`release-notes-seen.json`) |
//! | `access_status` | [`channels::GameAccess`]`[]` | private channels per game after a fresh `/access` call (`[]` without `system.api`) |
//! | `set_channel` | `()` | select a game's channel (default or unlocked), saved as `selectedChannels` |
//! | `forget_access` | `()` | leave every invite that opens a channel ("Leave Beta"); files stay |
//! | `channel_install_info` | [`channels::InstallInfo`] | a channel's folder, installed size, download size and free space |
//! | `set_channel_dir` | [`channels::ChannelDir`] | the player's folder for a channel, saved in `channelDirs` |
//! | `remove_channel` | `{leftFiles}` | delete a channel's managed files (never the default channel's) |
//! | `create_channel_shortcut` | path | `<Game> (<Label>).lnk` on the desktop with `--channel` (Windows) |
//! | `take_channel_notices` | [`channels::Notice`]`[]` | channel events sent before the page first asked |
//!
//! `play` also takes an optional `channel`. Private channels, the unlock link, `--channel`/`--game`
//! and their events are described in [`channels`].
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

pub mod access;
pub mod autostart;
pub mod channels;
mod commands;
pub mod content;
pub mod discord;
pub mod fetch;
pub mod game_status;
pub mod launch_values;
pub mod notes;
pub mod prefs;
pub mod private_games;
pub mod splash;
pub mod status;
pub mod targets;
pub mod uri;

// The baked config, launch-option and settings-target rules and URL checks live in the Tauri-free `ludix-spec`
// crate (shared with `ldx`); re-exported at their old paths.
pub use ludix_spec::baked as spec;
pub use ludix_spec::{args, settings, web};

use spec::BakedConfig;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use tauri::plugin::{Builder as PluginBuilder, TauriPlugin};
use tauri::{Manager, Runtime};
use tauri_plugin_ludix::ludix_core::system::Family;
use tauri_plugin_ludix::LudixExt;

/// The core's managed state.
pub(crate) struct Core {
    /// The launcher's own games and settings, as built.
    pub built_in: BakedConfig,
    /// [`Core::baked`].
    baked: RwLock<Arc<BakedConfig>>,
    /// The games added from cards.
    pub private: private_games::PrivateGames,
    pub prefs_path: PathBuf,
    /// Held across save, so concurrent writers never lose an update.
    pub prefs: Mutex<prefs::Prefs>,
    /// Held across reads and writes of the release notes seen store.
    pub seen: Mutex<()>,
    /// Private channels: stored access, remotes, notices.
    pub channels: channels::Channels,
}

impl Core {
    /// The launcher's config with every game it has right now: the built-in ones, then the private ones this computer
    /// has access to. Everything that looks a game up reads it here.
    pub fn baked(&self) -> Arc<BakedConfig> {
        self.baked.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn set_baked(&self, baked: BakedConfig) {
        *self.baked.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(baked);
    }

    pub fn prefs(&self) -> std::sync::MutexGuard<'_, prefs::Prefs> {
        self.prefs.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn seen_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `release-notes-seen.json`, next to `prefs.json`.
    pub fn seen_path(&self) -> PathBuf {
        self.prefs_path.with_file_name(notes::SEEN_FILE)
    }

    /// The public channel values cache, next to `prefs.json`.
    pub fn launch_values_path(&self) -> PathBuf {
        self.prefs_path.with_file_name(launch_values::FILE)
    }
}

/// Parse `baked` and run the launcher. If the baked config is invalid (bad JSON, a launch-option
/// pattern that does not compile, ...) or the launcher cannot start (no app-data folder, ...), it
/// exits with code 1 after showing the error: on stderr and, on Windows, in a message box (a
/// release launcher has no console).
pub fn run(context: tauri::Context<tauri::Wry>, baked: &'static str) {
    run_with_splash(context, baked, &[]);
}

/// [`run`] with the native start-up splash (Windows, see [`splash`]): `splash_png` is the template's
/// `src-tauri/splash.png` (`include_bytes!`; written by `ldx launcher build`, empty for none), drawn as the baked
/// `splash` settings say. The template starts its main window hidden (`"visible": false`): the core shows it at
/// once when there is no splash, else when the page calls `app_ready` (the kit's `<Splash>` does), or after 15 s.
pub fn run_with_splash(
    context: tauri::Context<tauri::Wry>,
    baked: &'static str,
    splash_png: &'static [u8],
) {
    // The log first, so a bad baked config is written too (release builds only).
    tauri_plugin_ludix::diag::init_early(
        &context.config().identifier,
        &context.package_info().version.to_string(),
    );
    let baked = match BakedConfig::parse(baked) {
        Ok(b) => b,
        Err(e) => fail_to_start(&e.to_string(), show_error_box),
    };
    splash::start(
        splash_png,
        baked.splash.as_ref(),
        main_window_size(context.config()),
        window_state_file(&context.config().identifier),
    );
    // For the log's start line (the plugin writes it and knows only the CDN).
    if let Some(api) = &baked.system.api {
        tauri_plugin_ludix::diag::set_api_host(api.as_str());
    }
    // The unlock link scheme, at each start (spec §8.4); only with `system.api`, never fatal.
    channels::register_scheme_at_start(&baked, &context.package_info().name);
    if let Err(e) = with_plugins(tauri::Builder::default(), baked).run(context) {
        fail_to_start(
            &format!("the launcher could not start: {e}"),
            show_error_box,
        );
    }
}

/// Title of the start-up error box.
pub const STARTUP_ERROR_TITLE: &str = "The launcher cannot start";

/// Report a start-up failure (see [`report_startup_failure`]), then exit with code 1.
fn fail_to_start(message: &str, show: impl FnOnce(&str, &str)) -> ! {
    splash::close();
    report_startup_failure(message, show);
    std::process::exit(1)
}

/// The main window's logical size from the Tauri config (the `main` window, else the first), for the `window` splash.
fn main_window_size(config: &tauri::Config) -> (u32, u32) {
    let windows = &config.app.windows;
    windows
        .iter()
        .find(|w| w.label == "main")
        .or(windows.first())
        .map_or((1100, 688), |w| {
            (w.width.round() as u32, w.height.round() as u32)
        })
}

/// Where tauri-plugin-window-state keeps the main window's position (Tauri's app config folder; Windows only).
fn window_state_file(identifier: &str) -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(
        std::path::PathBuf::from(appdata)
            .join(identifier)
            .join(tauri_plugin_window_state::DEFAULT_FILENAME),
    )
}

/// Print a start-up failure on stderr and pass it to `show(title, text)`.
fn report_startup_failure(message: &str, show: impl FnOnce(&str, &str)) {
    // diag::log prints it in a debug build; a release build has stderr only outside Windows
    if !cfg!(debug_assertions) {
        eprintln!("ludix-launcher: {message}");
    }
    tauri_plugin_ludix::diag::log("start", &format!("cannot start: {message}"));
    show(
        STARTUP_ERROR_TITLE,
        &format!("{message}\n\nPlease report this to the server's team."),
    );
}

/// A native error box on Windows; elsewhere stderr is all there is.
fn show_error_box(title: &str, message: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (title, message) = (wide(title), wide(message));
        // SAFETY: both are NUL-terminated UTF-16 buffers that outlive the call; no owner window.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = (title, message);
}

/// The Ludix plugin's config from a baked config (`baked.plugin_config()`): the one part of the baked config
/// that needs Tauri's types, so it lives here rather than in `ludix-spec`.
pub trait PluginConfig {
    /// Every game at its system default install dir (saved player dirs are applied after startup). Only games
    /// with launch options accept extra args, and only the core passes them: the app must not grant page
    /// script `ludix:allow-launch`.
    fn plugin_config(&self) -> tauri_plugin_ludix::config::Config;
}

impl PluginConfig for BakedConfig {
    fn plugin_config(&self) -> tauri_plugin_ludix::config::Config {
        use tauri_plugin_ludix::config::{Config, LauncherConfig};
        let baked = self.clone().on(Family::current());
        Config {
            cdn: baked.system.cdn.clone(),
            launcher: Some(LauncherConfig {
                project: baked.system.launcher.project.clone(),
                channel: baked.system.launcher.channel.clone(),
            }),
            games: baked
                .system
                .games
                .iter()
                .map(|g| game_config(&baked, g))
                .collect(),
        }
    }
}

/// Game `g` of `baked` (its settings for this system already applied) as the Ludix plugin takes it.
pub(crate) fn game_config(
    baked: &BakedConfig,
    g: &spec::SystemGame,
) -> tauri_plugin_ludix::config::GameConfig {
    tauri_plugin_ludix::config::GameConfig {
        id: g.id.clone(),
        project: g.project.clone(),
        public_key: g.public_key.clone(),
        channel: g.channel.clone(),
        install_dir: g.install_dir.clone(),
        launch: Some(tauri_plugin_ludix::config::LaunchSpec {
            exe: g.exe.clone(),
            // The core builds the whole argv (fixed args, then option args) in `play`.
            args: Vec::new(),
            allow_extra_args: !g.args.is_empty() || !baked.launch_options_for(&g.id).is_empty(),
            cwd: None,
            // Applied by the caller.
            systems: Default::default(),
        }),
        system: g.system.clone(),
    }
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
    with_plugins_and_ludix_in(builder, baked, ludix, None)
}

/// [`with_plugins_and_ludix`] keeping the app-data files in `data_dir` (`CoreOptions::data_dir`)
/// instead of the app's folders, for tests. With `Some`, `tauri-plugin-window-state` is not
/// registered: it can only write to the app's config folder.
pub fn with_plugins_and_ludix_in<R: Runtime>(
    builder: tauri::Builder<R>,
    baked: BakedConfig,
    ludix: TauriPlugin<R>,
    data_dir: Option<PathBuf>,
) -> tauri::Builder<R> {
    let mut updater = tauri_plugin_updater::Builder::new();
    if let Some(key) = &baked.system.updater_pubkey {
        updater = updater.pubkey(key);
    }
    // Private channels: a second start (an unlock link, a channel shortcut) hands its arguments to
    // the running launcher, which comes to the front. Registered first, as the plugin requires, and
    // only with `system.api`: a launcher without private channels starts as it always did.
    let builder = if baked.system.api.is_some() {
        builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            channels::bring_to_front(app);
            channels::handle_args(app, argv);
        }))
    } else {
        builder
    };
    // Only a launcher with private channels reads its arguments; never panics on non-UTF-8 ones.
    let args = if baked.system.api.is_some() {
        std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    } else {
        Vec::new()
    };
    let builder = builder
        .plugin(ludix)
        .plugin(updater.build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));
    let builder = if data_dir.is_none() {
        // Not VISIBLE: restoring it would show a main window that starts hidden (native splash) before the page is
        // ready.
        builder.plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
    } else {
        builder
    };
    builder
        // Only the core opens URLs (`open_url`, http/https only): no JS link interception, and
        // the page gets no `opener:*` permission.
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        // The install folder picker (`open({directory: true})` from the page: `dialog:allow-open`).
        .plugin(tauri_plugin_dialog::init())
        .plugin(init_with_options(
            baked,
            CoreOptions {
                args,
                data_dir,
                ..CoreOptions::default()
            },
        ))
}

/// The core plugin alone (`ludix-launcher`). Needs the ludix plugin registered before it.
pub fn init<R: Runtime>(baked: BakedConfig) -> TauriPlugin<R> {
    init_with_args(baked, Vec::new())
}

/// [`init`] with the launcher's start-up arguments (without the program): with `system.api`,
/// `--channel <name>`/`--game <id>` select a channel and an unlock URI is redeemed (see
/// [`channels`]). [`with_plugins`] passes the process's own.
pub fn init_with_args<R: Runtime>(baked: BakedConfig, args: Vec<String>) -> TauriPlugin<R> {
    init_with_options(
        baked,
        CoreOptions {
            args,
            ..CoreOptions::default()
        },
    )
}

/// How [`init_with_options`] sets up the core.
#[derive(Debug, Clone, Default)]
pub struct CoreOptions {
    /// The start-up arguments, without the program (see [`init_with_args`]).
    pub args: Vec<String>,
    /// Where `prefs.json`, `access.bin` and the other app-data files go instead of the app's
    /// app-data folder. For tests (keeps their files in a temporary folder).
    pub data_dir: Option<PathBuf>,
    /// Asks the player before an invite link is redeemed. `None` (the default): a native dialog (the dialog plugin
    /// must be registered, as [`with_plugins`] does; without it invite links are refused). For tests.
    pub confirm_invite: Option<channels::InviteConfirm>,
}

/// [`init`] with [`CoreOptions`].
pub fn init_with_options<R: Runtime>(baked: BakedConfig, options: CoreOptions) -> TauriPlugin<R> {
    let CoreOptions {
        args,
        data_dir,
        confirm_invite,
    } = options;
    let baked = baked.on(Family::current());
    PluginBuilder::<R>::new("ludix-launcher")
        .invoke_handler(tauri::generate_handler![
            commands::config,
            commands::prefs,
            commands::set_prefs,
            commands::play,
            commands::set_install_dir,
            commands::open_url,
            commands::server_status,
            commands::discord_widget,
            commands::news,
            commands::welcome,
            commands::game_status,
            commands::release_notes,
            commands::unseen_release_notes,
            commands::mark_release_notes_seen,
            commands::access_status,
            commands::forget_access,
            commands::set_channel,
            commands::channel_install_info,
            commands::set_channel_dir,
            commands::remove_channel,
            commands::create_channel_shortcut,
            commands::take_channel_notices,
            commands::splash_state,
            commands::app_ready,
            commands::set_ui_language,
            commands::leave_game,
            commands::kept_files,
            commands::remove_kept_files
        ])
        // Pictures of private games, from the core's own folder.
        .register_asynchronous_uri_scheme_protocol(
            private_games::PICTURE_SCHEME,
            |ctx, request, responder| {
                let app = ctx.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    responder.respond(private_games::respond(app, request).await);
                });
            },
        )
        // Templates with a native splash start their main window hidden: without a splash showing, show it as soon as
        // it exists (plugin setup runs before the config's windows are made). A no-op for a window already visible.
        .on_webview_ready(|webview| {
            if webview.label() == "main" && !splash::active() {
                let _ = webview.window().show();
            }
        })
        .setup(move |app, _| {
            let data_dir = match data_dir {
                Some(d) => d,
                None => app.path().app_data_dir()?,
            };
            let prefs_path = data_dir.join(prefs::FILE_NAME);
            let games: Vec<prefs::GameOptions<'_>> = baked
                .game_ids()
                .into_iter()
                .map(|id| (id, baked.launch_options_for(id)))
                .collect();
            let mut saved = prefs::load(&prefs_path, &games);
            // Re-point games the player moved. A folder that no longer resolves is forgotten and
            // the game keeps its system default.
            let ludix = app.ludix();
            // Fail closed (R15): a channel other than the default one is only ever fetched through
            // the remote `channels` gives it (the API, with its credential), never from the CDN.
            ludix.set_channels_need_remote(true);
            saved
                .install_dirs
                .retain(|id, dir| match ludix.set_install_dir(id, dir) {
                    Ok(_) => true,
                    // A private game: its folder is used once its card is added.
                    Err(e) if e.kind == tauri_plugin_ludix::error::ErrorKind::NotConfigured => true,
                    Err(e) => {
                        tauri_plugin_ludix::diag::log(
                            "settings",
                            &format!("ignoring the saved install folder of {id:?}: {e}"),
                        );
                        false
                    }
                });
            app.manage(Core {
                private: private_games::PrivateGames::load(&baked, &data_dir),
                channels: channels::Channels::new(&baked, data_dir, confirm_invite),
                baked: RwLock::new(Arc::new(baked.clone())),
                built_in: baked,
                prefs_path,
                prefs: Mutex::new(saved),
                seen: Mutex::new(()),
            });
            // Private channels (only with `system.api`): folders and remotes from the last known
            // access, `--channel`/`--game`, then the access check and any unlock URI in the background.
            channels::start(app, args);
            // A start-with-Windows entry an earlier version wrote unquoted (or for every user) is rewritten.
            autostart::fix(app);
            // A native splash: the main window (hidden) shows when the page is ready (`app_ready`) or, failing that,
            // after the safety timeout. Without one it shows as soon as it exists (`on_webview_ready` above).
            if splash::active() {
                let handle = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(splash::SAFETY_TIMEOUT);
                    commands::reveal(&handle, "the page did not report ready");
                });
            }
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_config_lets_only_games_with_launch_options_take_extra_args() {
        let b = BakedConfig::parse(
            &serde_json::json!({
                "system": {
                    "cdn": "https://cdn.ludix.gg",
                    "games": [
                        { "id": "aurora", "project": "prj_a", "publicKey": "k", "channel": "live", "exe": "a.exe", "installDir": "a" },
                        { "id": "vega", "project": "prj_v", "publicKey": "k", "channel": "beta", "exe": "v.exe", "installDir": "v" }
                    ],
                    "launcher": { "project": "prj_a", "channel": "live" }
                },
                "gameLaunchOptions": { "vega": [
                    { "id": "windowed", "label": "L", "kind": "checkbox", "argsOn": ["-x"], "default": false }
                ] }
            })
            .to_string(),
        )
        .unwrap();
        let extra: Vec<bool> = b
            .plugin_config()
            .games
            .iter()
            .map(|g| g.launch.as_ref().unwrap().allow_extra_args)
            .collect();
        assert_eq!(extra, [false, true]);
    }

    #[test]
    fn plugin_config_lets_a_game_with_fixed_args_take_extra_args() {
        let b = BakedConfig::check(
            &serde_json::json!({
                "system": {
                    "cdn": "https://cdn.ludix.gg",
                    "games": [
                        { "id": "aurora", "project": "prj_a", "publicKey": "k", "channel": "live", "exe": "a.exe",
                          "installDir": "a", "args": ["connect", "eu.example.com"] }
                    ],
                    "launcher": { "project": "prj_a", "channel": "live" }
                }
            })
            .to_string(),
        )
        .unwrap();
        let plugin = b.plugin_config();
        let launch = plugin.games[0].launch.as_ref().unwrap();
        assert!(launch.args.is_empty() && launch.allow_extra_args);
    }

    #[test]
    fn plugin_config_has_this_systems_start_settings() {
        let system = Family::current().unwrap().id();
        let b = BakedConfig::parse(
            &serde_json::json!({
                "system": {
                    "cdn": "https://cdn.ludix.gg",
                    "games": [
                        { "id": "a", "project": "prj_a", "publicKey": "k", "channel": "live", "exe": "a.exe",
                          "installDir": "a", "systems": { system: { "exe": "own.exe", "installDir": "b" } } }
                    ],
                    "launcher": { "project": "prj_a", "channel": "live" }
                }
            })
            .to_string(),
        )
        .unwrap();
        let game = b.plugin_config().games.remove(0);
        assert_eq!(
            (game.launch.unwrap().exe, game.install_dir),
            ("own.exe".into(), "b".into())
        );
    }

    #[test]
    fn startup_failure_is_shown_with_the_error() {
        let err = BakedConfig::parse("{}").unwrap_err().to_string();
        let mut shown = None;
        report_startup_failure(&err, |title, text| {
            shown = Some((title.to_string(), text.to_string()))
        });
        let (title, text) = shown.expect("the error is shown");
        assert_eq!(title, STARTUP_ERROR_TITLE);
        assert!(text.starts_with("invalid launcher.config.json"), "{text}");
    }
}
