//! Tauri v2 plugin for Ludix launchers.
//!
//! Games are declared in `plugins.ludix` (tauri.conf.json) or registered by host Rust code with
//! [`Ludix::register`]; page script can only act on games that already exist, and can register new
//! ones only if the app grants `ludix:allow-register`.
//!
//! `ludix:default` grants every command except `launch` and `register`. An app whose page
//! starts games itself grants `ludix:allow-launch` explicitly; hosts that build argv natively
//! (`ludix-launcher`) call [`Ludix::launch`] from Rust and leave it out.
//!
//! Every IPC command has a Rust twin on [`Ludix`] (`app.ludix().update(..)`), so host code and
//! tests drive the same logic. JSON shapes of results and events are documented in [`events`];
//! per-game state and conflict rules in [`game`].
//!
//! Launcher self-update (`launcher_check`, `launcher_install`) needs a `launcher` section in
//! `plugins.ludix`, and the app must register the updater itself with its minisign public key:
//! `.plugin(tauri_plugin_updater::Builder::new().build())` plus
//! `"plugins": { "updater": { "pubkey": "<contents of the .pub file>" } }` (the endpoint comes from
//! this plugin). JSON shapes: see [`launcher`]. [`Ludix::launcher_download`] is the Rust-only
//! download-and-verify step for e2e tests.

/// Single place listing the commands wired to the IPC handler. Keep in sync with COMMANDS in
/// build.rs (which generates the permissions); later tasks append their handlers here.
macro_rules! handler {
    () => {
        tauri::generate_handler![
            commands::games,
            commands::register,
            commands::status,
            commands::check,
            commands::update,
            commands::verify,
            commands::repair,
            commands::cancel,
            commands::launch,
            commands::launcher_check,
            commands::launcher_install
        ]
    };
}

mod commands;
pub mod config;
pub mod error;
pub mod events;
pub mod game;
mod launch;
pub mod launcher;
pub mod registry;

/// The core crate, re-exported so hosts can name [`ludix_core::fetch::Fetcher`] without
/// depending on a matching version themselves.
pub use ludix_core;

use config::{BaseDirs, Config, GameConfig, LauncherConfig};
use error::Error;
use events::{
    CheckResultDto, GameExitedEvent, GameStateEvent, LaunchedDto, SyncEventDto, SyncOutcomeDto,
    Throttle, VerifyResultDto, GAME_EXITED_EVENT, GAME_STATE_EVENT,
};
use game::{GameState, Notice, Op, Ops};
use ludix_core::cancel::CancelToken;
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::sign::PublicKey;
use ludix_core::sync::{Remote, SyncOptions};
use registry::{GameInfo, Registry};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock, RwLock};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use url::Url;

/// Supplies the fetcher for an operation, given the configured CDN and the game's project id.
/// Production uses one shared [`HttpFetcher`] on `cdn`; tests inject a `DirFetcher`.
pub type FetcherFactory = Arc<dyn Fn(&Url, &str) -> Arc<dyn Fetcher> + Send + Sync>;

fn http_fetcher_factory() -> FetcherFactory {
    let shared: OnceLock<Arc<dyn Fetcher>> = OnceLock::new();
    Arc::new(move |cdn: &Url, _project: &str| {
        shared
            .get_or_init(|| Arc::new(HttpFetcher::new(cdn.clone())))
            .clone()
    })
}

/// Plugin state, available through [`LudixExt::ludix`].
pub struct Ludix<R: Runtime> {
    app: AppHandle<R>,
    cdn: Url,
    launcher: Option<LauncherConfig>,
    registry: RwLock<Registry>,
    ops: Arc<Ops>,
    fetcher: FetcherFactory,
    /// Held while a launcher install/download runs (see `launcher.rs`).
    launcher_busy: std::sync::atomic::AtomicBool,
}

/// Everything an operation needs about a game, copied out of the registry so no lock is held
/// across awaits.
struct Target {
    project: String,
    public_key: PublicKey,
    install_dir: PathBuf,
    channel: String,
}

/// Holds a game's op slot; dropping it (on success, error, cancel or panic) ends the op, which
/// returns the game to `Idle` (or `Running`). The state change event is sent by the forwarder
/// started in `setup`.
struct OpGuard {
    ops: Arc<Ops>,
    id: String,
}

impl Drop for OpGuard {
    fn drop(&mut self) {
        self.ops.end(&self.id);
    }
}

/// Emits every recorded notice as `ludix://game-state` or `ludix://game-exited`, one at a time
/// and in the order `Ops` recorded them (under its lock), so a game's events never arrive out of
/// order (an exit always precedes the state change it causes). Runs on
/// its own thread, outside the `Ops` lock, so listeners may call back into the plugin. The
/// thread blocks on the channel for the life of the process (the app handle it holds keeps
/// the sender alive), which is one idle thread per plugin instance.
fn forward_notices<R: Runtime>(app: AppHandle<R>, rx: Receiver<Notice>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("ludix-game-state".into())
        .spawn(move || {
            for n in rx {
                // A panicking listener must not end the forwarder: later events would be lost.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match n {
                    Notice::State { game_id, state } => {
                        let _ = app.emit(GAME_STATE_EVENT, GameStateEvent { game_id, state });
                    }
                    Notice::Exited { game_id, code } => {
                        let _ = app.emit(GAME_EXITED_EVENT, GameExitedEvent { game_id, code });
                    }
                }));
            }
        })?;
    Ok(())
}

impl<R: Runtime> Ludix<R> {
    /// Add a game at runtime (host code, or JS when `ludix:allow-register` is granted).
    /// Fails with `Invalid` on a duplicate id, bad key, or a launch path escaping the install dir.
    pub fn register(&self, game: GameConfig) -> Result<(), Error> {
        self.registry
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .register(game)
    }

    /// Re-point game `id` at a new install folder (resolved by the registration rules, launch
    /// exe and cwd included) and return its updated info. Rust-only: no IPC command.
    ///
    /// Refused with `GameRunning` while the game runs and `Busy` while it has an operation in
    /// flight; `NotConfigured` for an unknown id, `Invalid` if the folder fails resolution (the
    /// old entry is kept). Atomic against operations starting concurrently: the registry write
    /// lock is held across check and swap, and `begin`/`launch` re-check their target after
    /// admission. Files in the old folder are not moved.
    pub fn set_install_dir(&self, id: &str, install_dir: &str) -> Result<GameInfo, Error> {
        let mut reg = self.registry.write().unwrap_or_else(|e| e.into_inner());
        reg.get(id)?;
        self.ops.ensure_idle(id)?;
        reg.replace_install_dir(id, install_dir)
    }

    /// An op or launch was admitted against a copy of the game's install dir taken earlier;
    /// fail if `set_install_dir` changed it since. Called after admission, so either this sees
    /// the new dir or `set_install_dir` sees the admitted op.
    fn confirm_dir(&self, id: &str, dir: &std::path::Path) -> Result<(), Error> {
        if self.read_registry().get(id)?.install_dir != dir {
            return Err(Error::new(
                error::ErrorKind::Busy,
                format!("game {id:?} install folder changed; retry"),
            ));
        }
        Ok(())
    }

    pub fn games(&self) -> Vec<GameInfo> {
        self.read_registry().infos()
    }

    pub fn app(&self) -> &AppHandle<R> {
        &self.app
    }

    pub fn cdn(&self) -> &Url {
        &self.cdn
    }

    pub fn launcher_config(&self) -> Option<&LauncherConfig> {
        self.launcher.as_ref()
    }

    pub(crate) fn read_registry(&self) -> std::sync::RwLockReadGuard<'_, Registry> {
        self.registry.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Id of the release installed in a game's folder (from its local state), `None` before the
    /// first install. Rust-only (the release notes "seen" state of `ludix-launcher` uses it).
    pub fn installed_release(&self, id: &str) -> Result<Option<String>, Error> {
        let dir = self.read_registry().get(id)?.install_dir.clone();
        Ok(ludix_core::state::LocalState::load(&dir)?.release_id)
    }

    /// Current state of a game.
    pub fn status(&self, id: &str) -> Result<GameState, Error> {
        self.read_registry().get(id)?;
        Ok(self.ops.state(id))
    }

    /// Ask the game's current operation to stop; it then fails with `Cancelled`.
    /// A no-op when no operation is in flight; it never stops a running game process.
    pub fn cancel(&self, id: &str) -> Result<(), Error> {
        self.read_registry().get(id)?;
        self.ops.cancel(id);
        Ok(())
    }

    /// What `update` would do, without downloading or writing anything. State: `Checking`
    /// (allowed while the game runs; the state then stays `Running`).
    pub async fn check(&self, id: &str) -> Result<CheckResultDto, Error> {
        let t = self.target(id)?;
        let (_guard, opts, remote) = self.begin(id, &t, Op::Check)?;
        Ok(ludix_core::sync::check(&remote, &t.install_dir, &opts)
            .await?
            .into())
    }

    /// Sync the game to its channel's release. State: `Updating`. Refused with `GameRunning` while
    /// the game (or one sharing its install folder) runs.
    pub async fn update(
        &self,
        id: &str,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        self.sync(id, false, on_event).await
    }

    /// `update` that hashes every file instead of trusting size + mtime. State: `Updating`.
    pub async fn repair(
        &self,
        id: &str,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        self.sync(id, true, on_event).await
    }

    /// Hash every file against the release and report problems; changes no game files.
    /// State: `Updating` (it holds the install lock, so it excludes updates like one). Allowed
    /// while the game runs; the state then stays `Running`.
    pub async fn verify(&self, id: &str) -> Result<VerifyResultDto, Error> {
        let t = self.target(id)?;
        let (_guard, opts, remote) = self.begin(id, &t, Op::Verify)?;
        Ok(
            ludix_core::sync::verify_install(&remote, &t.install_dir, &opts)
                .await?
                .into(),
        )
    }

    /// Start the game's configured executable, with `extra_args` appended to the configured
    /// args (only if `launch.allowExtraArgs`). Returns once the process has spawned; state
    /// `Running` until it exits, then `ludix://game-exited` and back to `Idle` (exit `code` is
    /// null for a Unix signal, and may be a negative NTSTATUS on Windows). On Windows the exe
    /// must be a `.exe` file.
    ///
    /// Refused with `Busy` while the game has an operation in flight or already runs, and with
    /// `Invalid` if the launch config does not hold against the filesystem as it is now (exe an
    /// existing file and cwd an existing folder, both inside the install dir). A spawn failure
    /// is an error and the state stays `Idle`. Blocking (filesystem checks and process
    /// creation): call it off the async runtime.
    pub fn launch(&self, id: &str, extra_args: Vec<String>) -> Result<LaunchedDto, Error> {
        self.launch_with(id, extra_args, |_| Ok(()))
    }

    /// [`launch`](Self::launch), running `before_spawn` with the confirmed install dir once the
    /// launch is admitted (the game's slot is reserved, no operation on its install dir is in
    /// flight, the exe and cwd hold) and just before the process spawns. An error from it is
    /// returned as is, the slot is released and nothing starts. Rust only.
    pub fn launch_with(
        &self,
        id: &str,
        extra_args: Vec<String>,
        before_spawn: impl FnOnce(&std::path::Path) -> Result<(), Error>,
    ) -> Result<LaunchedDto, Error> {
        let game = self.read_registry().get(id)?.clone();
        let reservation = launch::Reservation::new(self.ops.clone(), id, game.install_dir.clone())?;
        self.confirm_dir(id, &game.install_dir)?;
        let plan = launch::plan(&game, extra_args)?;
        before_spawn(&game.install_dir)?;
        let to_watcher = launch::watcher(self.ops.clone(), id.to_string())?;
        let child = launch::spawn(&plan)?;
        let pid = child.id();
        // Running is recorded before the watcher can record the exit.
        reservation.started(pid);
        // The watcher thread is blocked in `recv`, so this cannot fail.
        let _ = to_watcher.send(child);
        Ok(LaunchedDto { pid })
    }

    async fn sync(
        &self,
        id: &str,
        full_repair: bool,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        let t = self.target(id)?;
        let (_guard, mut opts, remote) = self.begin(id, &t, Op::Update)?;
        opts.full_repair = full_repair;
        let throttle = Throttle::new(on_event);
        let outcome: SyncOutcomeDto =
            ludix_core::sync::sync(&remote, &t.install_dir, &opts, |e| throttle.core(e))
                .await?
                .into();
        throttle.send(SyncEventDto::Done {
            outcome: outcome.clone(),
        });
        Ok(outcome)
    }

    fn target(&self, id: &str) -> Result<Target, Error> {
        let reg = self.read_registry();
        let g = reg.get(id)?;
        Ok(Target {
            project: g.config.project.clone(),
            public_key: g.public_key.clone(),
            install_dir: g.install_dir.clone(),
            channel: g.config.channel.clone(),
        })
    }

    /// Start `op` (or fail with `Busy`/`GameRunning`), then build cancellable options and
    /// the remote. The fetcher is only created once the operation is admitted.
    fn begin(&self, id: &str, t: &Target, op: Op) -> Result<(OpGuard, SyncOptions, Remote), Error> {
        let cancel = CancelToken::new();
        self.ops
            .begin(id, t.install_dir.clone(), op, Some(cancel.clone()))?;
        let guard = OpGuard {
            ops: self.ops.clone(),
            id: id.to_string(),
        };
        self.confirm_dir(id, &t.install_dir)?;
        let mut opts = SyncOptions::new(t.channel.clone());
        opts.cancel = Some(cancel);
        let fetcher = (self.fetcher)(&self.cdn, &t.project);
        let remote = Remote::new(fetcher, t.project.clone(), t.public_key.clone());
        Ok((guard, opts, remote))
    }
}

pub trait LudixExt<R: Runtime> {
    fn ludix(&self) -> &Ludix<R>;
}

impl<R: Runtime, T: Manager<R>> LudixExt<R> for T {
    fn ludix(&self) -> &Ludix<R> {
        self.state::<Ludix<R>>().inner()
    }
}

fn base_dirs<R: Runtime>(app: &AppHandle<R>) -> Result<BaseDirs, Error> {
    let exe = std::env::current_exe()?;
    let exe_dir = exe
        .parent()
        .ok_or_else(|| Error::invalid("cannot determine the launcher executable folder"))?
        .to_path_buf();
    let path_err = |e: tauri::Error| Error::new(error::ErrorKind::Io, e.to_string());
    Ok(BaseDirs {
        exe_dir,
        app_data: app.path().app_data_dir().map_err(path_err)?,
        local_data: app.path().app_local_data_dir().map_err(path_err)?,
    })
}

fn setup<R: Runtime>(
    app: &AppHandle<R>,
    config: Config,
    fetcher: FetcherFactory,
) -> Result<(), Error> {
    let mut registry = Registry::new(base_dirs(app)?);
    for g in config.games {
        registry.register(g)?;
    }
    let (ops, notices) = Ops::new();
    forward_notices(app.clone(), notices)?;
    app.manage(Ludix {
        app: app.clone(),
        cdn: config.cdn,
        launcher: config.launcher,
        registry: RwLock::new(registry),
        ops: Arc::new(ops),
        fetcher,
        launcher_busy: Default::default(),
    });
    Ok(())
}

/// Plugin configured from `plugins.ludix` in tauri.conf.json. Setup fails (the app does not start)
/// if the config is missing or any configured game is invalid.
pub fn init<R: Runtime>() -> TauriPlugin<R, Config> {
    Builder::<R, Config>::new("ludix")
        .invoke_handler(handler!())
        .setup(|app, api| Ok(setup(app, api.config().clone(), http_fetcher_factory())?))
        .build()
}

/// Same plugin, configured from code instead of tauri.conf.json (templates that read their own
/// branding file, tests).
pub fn init_with_config<R: Runtime>(config: Config) -> TauriPlugin<R> {
    plugin_with(config, http_fetcher_factory())
}

/// [`init_with_config`] with a custom fetcher source, called once per operation with the
/// configured `cdn` and the game's project id. Rust-only: for tests (a `DirFetcher` over
/// locally published releases) or offline mirrors.
pub fn init_with_config_and_fetcher<R: Runtime>(
    config: Config,
    fetcher: impl Fn(&Url, &str) -> Arc<dyn Fetcher> + Send + Sync + 'static,
) -> TauriPlugin<R> {
    plugin_with(config, Arc::new(fetcher))
}

fn plugin_with<R: Runtime>(config: Config, fetcher: FetcherFactory) -> TauriPlugin<R> {
    Builder::<R>::new("ludix")
        .invoke_handler(handler!())
        .setup(move |app, _| Ok(setup(app, config, fetcher)?))
        .build()
}
