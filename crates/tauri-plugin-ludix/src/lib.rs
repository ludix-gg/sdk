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
pub mod context_menu;
pub mod diag;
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
    CheckResultDto, ClearedChannelDto, GameExitedEvent, GameStateEvent, LaunchedDto, NoBuildDto,
    SyncEventDto, SyncOutcomeDto, Throttle, VerifyResultDto, GAME_EXITED_EVENT, GAME_STATE_EVENT,
};
use game::{GameState, Notice, Op, Ops, Slot};
use ludix_core::cancel::CancelToken;
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::sign::PublicKey;
use ludix_core::sync::{Remote, SyncOptions};
use ludix_core::system::NoBuild;
use ludix_core::CoreError;
use registry::{GameInfo, Registry};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    /// Remotes set with [`Ludix::set_remote`], used instead of `fetcher` for their slot.
    remotes: RwLock<HashMap<Slot, Arc<Remote>>>,
    /// Held while a launcher install/download runs (see `launcher.rs`).
    launcher_busy: std::sync::atomic::AtomicBool,
    /// See [`Ludix::set_channels_need_remote`].
    channels_need_remote: std::sync::atomic::AtomicBool,
}

/// Everything an operation needs about a game channel, copied out of the registry so no lock is
/// held across awaits.
struct Target {
    slot: Slot,
    project: String,
    public_key: PublicKey,
    /// The channel's folder: the game's install dir for the default channel.
    install_dir: PathBuf,
    /// The channel name sent to the remote (the baked one for the default channel).
    channel: String,
    /// Installs to copy unchanged files from (see `SyncOptions::seed_from`).
    seed_from: Vec<PathBuf>,
    /// The build to install, whatever the computer (see `GameConfig::system`).
    system: Option<String>,
    /// See `registry::Game::private`.
    private: bool,
}

impl Target {
    async fn no_build(&self, why: NoBuild) -> Result<NoBuildDto, Error> {
        let dir = self.install_dir.clone();
        tauri::async_runtime::spawn_blocking(move || NoBuildDto::new(why, &dir))
            .await
            .map_err(|e| Error::new(error::ErrorKind::Io, e.to_string()))
    }

    /// A core error of an operation on this target, as the page sees it (see [`Error::in_channel`]).
    fn error(&self, e: CoreError) -> Error {
        if self.private && self.slot.channel.is_none() && matches!(e, CoreError::AccessDenied(_)) {
            return Error::new(
                error::ErrorKind::AccessEnded,
                "Your access to this game has ended.",
            );
        }
        Error::in_channel(e, self.slot.channel.as_deref())
    }
}

/// Holds a game channel's op slot; dropping it (on success, error, cancel or panic) ends the
/// op, which returns the slot to `Idle` (or `Running`). The state change event is sent by the
/// forwarder started in `setup`.
struct OpGuard {
    ops: Arc<Ops>,
    slot: Slot,
}

impl Drop for OpGuard {
    fn drop(&mut self) {
        self.ops.end(&self.slot);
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
                    Notice::State {
                        game_id,
                        channel,
                        state,
                    } => {
                        let e = GameStateEvent {
                            game_id,
                            channel,
                            state,
                        };
                        let _ = app.emit(GAME_STATE_EVENT, e);
                    }
                    Notice::Exited {
                        game_id,
                        channel,
                        code,
                    } => {
                        let e = GameExitedEvent {
                            game_id,
                            channel,
                            code,
                        };
                        let _ = app.emit(GAME_EXITED_EVENT, e);
                    }
                }));
            }
        })?;
    Ok(())
}

/// Channels: every game operation below takes `channel: Option<&str>`. `None`, or the game's
/// baked channel by name, is the default channel: its folder is the game's install dir and
/// everything works as it did before channels existed (events carry no `channel`). Any other
/// channel is installed in its own folder ([`Ludix::channel_install_dir`]), has its own op and
/// run slots, so it can update and run alongside the default one, and its events name it.
/// Folders of different slots (games or channels) that nest conflict as described in [`game`].
impl<R: Runtime> Ludix<R> {
    /// Add a game at runtime (host code, or JS when `ludix:allow-register` is granted).
    /// Fails with `Invalid` on a duplicate id, bad key, or a launch path escaping the install dir.
    pub fn register(&self, game: GameConfig) -> Result<(), Error> {
        self.registry
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .register(game)
    }

    /// Add a private game (only invited players have it), or replace it with a newer description: see
    /// [`Registry::add_private`]. No channel of it, the default one included, is read from the public CDN: without a
    /// remote ([`Ludix::set_remote`]) an operation fails with `AccessEnded` before any request. Replacing one is
    /// refused with `Busy`/`GameRunning` while any of its channels is in use. Rust-only.
    pub fn add_private_game(
        &self,
        game: GameConfig,
        saved_dir: Option<&str>,
    ) -> Result<bool, Error> {
        let mut reg = self.registry.write().unwrap_or_else(|e| e.into_inner());
        if reg.get(&game.id).is_ok() {
            self.ops.ensure_idle(game.id.as_str())?;
            for ch in self.ops.channels_of(&game.id) {
                self.ops.ensure_idle(Slot::new(&game.id, Some(&ch)))?;
            }
        }
        reg.add_private(game, saved_dir)
    }

    /// Forget a private game and its remotes. Its downloads are told to stop; a running game goes on, and its files
    /// stay ([`Ludix::remove_folder`]). Rust-only.
    pub fn remove_private_game(&self, id: &str) {
        let mut reg = self.registry.write().unwrap_or_else(|e| e.into_inner());
        if !reg.remove_private(id) {
            return;
        }
        self.ops.cancel(id);
        for ch in self.ops.channels_of(id) {
            self.ops.cancel(Slot::new(id, Some(&ch)));
        }
        self.remotes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|s, _| s.game != id);
    }

    /// Remove an install a private game left at `dir` when it was forgotten: what [`Ludix::clear_channel`] removes,
    /// for a game that is no longer registered. `GameRunning`/`Busy` while a game still uses the folder. Rust-only;
    /// blocking.
    pub fn remove_folder(&self, id: &str, dir: &Path) -> Result<ClearedChannelDto, Error> {
        let dir = config::canonical_lenient(dir)?;
        let slot = Slot::new(id, None);
        self.ops.begin(&slot, dir.clone(), Op::Update, None)?;
        let _guard = OpGuard {
            ops: self.ops.clone(),
            slot,
        };
        let removed = ludix_core::uninstall::remove_install(&dir)?;
        Ok(ClearedChannelDto {
            left_files: removed.left_files,
        })
    }

    /// Re-point game `id` at a new install folder (resolved by the registration rules, launch
    /// exe and cwd included) and return its updated info. This is the default channel's folder;
    /// other channels' folders are set with [`Ludix::set_channel_dir`]. Rust-only: no IPC command.
    ///
    /// Refused with `GameRunning` while the game runs and `Busy` while it has an operation in
    /// flight (default channel); `NotConfigured` for an unknown id, `Invalid` if the folder fails
    /// resolution or overlaps a folder set with `set_channel_dir` (the old entry is kept). Atomic
    /// against operations starting concurrently: the registry write lock is held across check and
    /// swap, and `begin`/`launch` re-check their target after admission. Files in the old folder
    /// are not moved.
    pub fn set_install_dir(&self, id: &str, install_dir: &str) -> Result<GameInfo, Error> {
        let mut reg = self.registry.write().unwrap_or_else(|e| e.into_inner());
        reg.get(id)?;
        self.ops.ensure_idle(id)?;
        reg.replace_install_dir(id, install_dir)
    }

    /// Use `dir` (an absolute path, or relative / `{appData}` / `{localData}` like `installDir`)
    /// as the folder of `channel` of game `id`, instead of the sibling folder
    /// `<install dir> (<channel>)`. Returns the canonical folder. Rust-only (`ludix-launcher`
    /// calls it with the player's choice, or with [`config::channel_dir`] of the install dir and
    /// the channel's display label).
    ///
    /// `Invalid` for the default channel (use [`Ludix::set_install_dir`]) or a folder that
    /// equals, contains or is inside the install dir, another channel's chosen folder, or the
    /// sibling folder of a channel that has an operation, a running game or a remote;
    /// `GameRunning`/`Busy` while that channel runs or has an operation in flight;
    /// `NotConfigured` for an unknown id. Files in the old folder are not moved.
    pub fn set_channel_dir(&self, id: &str, channel: &str, dir: &str) -> Result<PathBuf, Error> {
        let mut reg = self.registry.write().unwrap_or_else(|e| e.into_inner());
        if let Some(ch) = reg.channel_key(id, Some(channel))? {
            self.ops.ensure_idle(Slot::new(id, Some(&ch)))?;
        }
        let mut in_use = self.ops.channels_of(id);
        in_use.extend(
            self.remotes
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .keys()
                .filter(|s| s.game == id)
                .filter_map(|s| s.channel.clone()),
        );
        reg.set_channel_dir(id, channel, dir, &in_use)
    }

    /// Make `channel` (not the default one) of game `id` wait for the player's folder: until
    /// [`Ludix::set_channel_dir`] (or [`Ludix::clear_channel`]) it has no folder
    /// (`channel_install_dir` is `None`), so nothing is installed or started anywhere else. For a
    /// saved folder that is refused at start. `Busy`/`GameRunning` while the channel is in use.
    /// Rust-only.
    pub fn require_channel_dir_choice(&self, id: &str, channel: &str) -> Result<(), Error> {
        let mut reg = self.registry.write().unwrap_or_else(|e| e.into_inner());
        if let Some(ch) = reg.channel_key(id, Some(channel))? {
            self.ops.ensure_idle(Slot::new(id, Some(&ch)))?;
        }
        reg.require_channel_dir_choice(id, channel)
    }

    /// Remove `channel` (not the default one) of game `id` from this computer: the files its
    /// `.ludix/state.json` lists, `.ludix/`, and the folder if it ends up empty (see
    /// [`ludix_core::uninstall::remove_install`]); then forget its chosen folder and its remote.
    /// Files the channel doesn't manage (the player's own) are kept and counted in `leftFiles`.
    /// Never touches the default channel's folder. Rust-only; blocking (call it off the async
    /// runtime).
    ///
    /// Runs as an operation on that channel (state `updating` while it runs), so it fails with
    /// `Busy`/`GameRunning` like `update` while the channel has an operation in flight or runs.
    /// `Invalid` for the default channel or a channel whose folder overlaps another one's;
    /// `NotConfigured` for an unknown id. A channel that was never installed clears to
    /// `leftFiles: 0`.
    pub fn clear_channel(&self, id: &str, channel: &str) -> Result<ClearedChannelDto, Error> {
        let slot = self.slot(id, Some(channel))?;
        let Some(ch) = slot.channel.clone() else {
            return Err(Error::invalid(format!(
                "game {id:?}: the default channel can't be removed"
            )));
        };
        let dir = self.channel_install_dir(id, Some(&ch))?;
        let (_guard, left_files) = match dir {
            Some(dir) => {
                self.ops.begin(&slot, dir.clone(), Op::Update, None)?;
                let guard = OpGuard {
                    ops: self.ops.clone(),
                    slot: slot.clone(),
                };
                self.confirm_dir(&slot, &dir)?;
                let removed = ludix_core::uninstall::remove_install(&dir)?;
                (Some(guard), removed.left_files)
            }
            None => {
                self.ops.ensure_idle(&slot)?;
                (None, 0)
            }
        };
        self.registry
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear_channel_dir(id, &ch)?;
        self.remotes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&slot);
        Ok(ClearedChannelDto { left_files })
    }

    /// Folder of `channel` of game `id` (`None` = the default channel, its install dir).
    /// `Ok(None)` when the channel has no folder set and the sibling folder cannot be derived
    /// (the install dir is a drive root): the player has to choose one ([`Ludix::set_channel_dir`]);
    /// an operation on that channel fails with `Invalid` until then.
    pub fn channel_install_dir(
        &self,
        id: &str,
        channel: Option<&str>,
    ) -> Result<Option<PathBuf>, Error> {
        self.read_registry().channel_install_dir(id, channel)
    }

    /// Fetch `channel` of game `id` through `remote` from now on (operations already running
    /// keep theirs), e.g. a `PlayFetcher`-backed remote for a private channel. Replaces an
    /// earlier remote of that channel. Channels without one use the plugin's fetcher on the
    /// configured CDN. Naming the default channel sets the default channel's remote.
    /// `NotConfigured` for an unknown id. Rust-only.
    pub fn set_remote(&self, id: &str, channel: &str, remote: Remote) -> Result<(), Error> {
        let slot = self.slot(id, Some(channel))?;
        self.remotes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(slot, Arc::new(remote));
        Ok(())
    }

    /// Take back [`Ludix::set_remote`]: the channel uses the plugin's fetcher again. Rust-only.
    pub fn remove_remote(&self, id: &str, channel: &str) -> Result<(), Error> {
        let slot = self.slot(id, Some(channel))?;
        self.remotes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&slot);
        Ok(())
    }

    /// Fail closed for private channels: when on, an operation on a channel other than the default
    /// one that has no remote set with [`Ludix::set_remote`] fails with `AccessEnded` before any
    /// request, instead of using the plugin's fetcher on the public CDN. Also, when on, an
    /// `Invalid`, `Io` or `NotConfigured` failure of `check`, `update`, `repair`, `verify` or
    /// `launch` on such a channel is logged and shown as the our-fault text
    /// ([`error::OUR_FAULT`]): players of a private channel never see technical detail. Other
    /// kinds (`Busy`, `GameRunning`, `AccessEnded`, ...) are unchanged. `ludix-launcher` turns it
    /// on; it is off by default, so other hosts and configs keep today's behaviour. Rust-only.
    pub fn set_channels_need_remote(&self, on: bool) {
        self.channels_need_remote
            .store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// `r` as the player of `channel` sees it: see [`Ludix::set_channels_need_remote`].
    fn shown<T>(&self, id: &str, channel: Option<&str>, r: Result<T, Error>) -> Result<T, Error> {
        r.map_err(|e| {
            use error::ErrorKind::{Invalid, Io, NotConfigured};
            let policy = self
                .channels_need_remote
                .load(std::sync::atomic::Ordering::SeqCst);
            // Not the default channel (an unknown game or a bad name counts as private), or a private game.
            let reg = self.read_registry();
            let private = reg.get(id).is_ok_and(|g| g.private)
                || (channel.is_some() && !matches!(reg.channel_key(id, channel), Ok(None)));
            if policy && private && matches!(e.kind, Invalid | Io | NotConfigured) {
                diag::log("channels", &format!("game {id:?} channel {channel:?}: {e}"));
                Error::new(e.kind, error::OUR_FAULT)
            } else {
                e
            }
        })
    }

    /// The op/run slot of `channel` of game `id`, with the default channel normalised to `None`.
    fn slot(&self, id: &str, channel: Option<&str>) -> Result<Slot, Error> {
        let ch = self.read_registry().channel_key(id, channel)?;
        Ok(Slot::new(id, ch.as_deref()))
    }

    /// The folder of `slot`, or `Invalid` when the player has to choose one.
    fn slot_dir(reg: &Registry, slot: &Slot) -> Result<PathBuf, Error> {
        reg.channel_install_dir(&slot.game, slot.channel.as_deref())?
            .ok_or_else(|| Error::invalid(format!("game {slot}: choose a folder for this channel")))
    }

    /// An op or launch was admitted against a copy of the slot's folder taken earlier; fail if
    /// `set_install_dir`/`set_channel_dir` changed it since. Called after admission, so either
    /// this sees the new dir or the setter sees the admitted op.
    fn confirm_dir(&self, slot: &Slot, dir: &Path) -> Result<(), Error> {
        if Self::slot_dir(&self.read_registry(), slot)? != dir {
            return Err(Error::new(
                error::ErrorKind::Busy,
                format!("game {slot} install folder changed; retry"),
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

    /// The fetcher an operation of the default channel of a game of `project` uses: the plugin's
    /// shared fetcher on the configured CDN (or the one a test injected). For a host that sets a
    /// channel's remote to the public CDN with [`Ludix::set_remote`], e.g. a channel made public
    /// again. Sends no credentials. Rust-only.
    pub fn cdn_fetcher(&self, project: &str) -> Arc<dyn Fetcher> {
        (self.fetcher)(&self.cdn, project)
    }

    pub fn launcher_config(&self) -> Option<&LauncherConfig> {
        self.launcher.as_ref()
    }

    pub(crate) fn read_registry(&self) -> std::sync::RwLockReadGuard<'_, Registry> {
        self.registry.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Id of the release installed in a channel's folder (from its local state), `None` before
    /// the first install. Rust-only (the release notes "seen" state of `ludix-launcher` uses it).
    pub fn installed_release(
        &self,
        id: &str,
        channel: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let slot = self.slot(id, channel)?;
        let dir = Self::slot_dir(&self.read_registry(), &slot)?;
        Ok(ludix_core::state::LocalState::load(&dir)?.release_id)
    }

    /// Current state of a game channel.
    pub fn status(&self, id: &str, channel: Option<&str>) -> Result<GameState, Error> {
        Ok(self.ops.state(self.slot(id, channel)?))
    }

    /// Ask the channel's current operation to stop; it then fails with `Cancelled`.
    /// A no-op when no operation is in flight; it never stops a running game process.
    pub fn cancel(&self, id: &str, channel: Option<&str>) -> Result<(), Error> {
        self.ops.cancel(self.slot(id, channel)?);
        Ok(())
    }

    /// What `update` would do, without downloading or writing anything. State: `Checking`
    /// (allowed while the game runs; the state then stays `Running`).
    pub async fn check(&self, id: &str, channel: Option<&str>) -> Result<CheckResultDto, Error> {
        let r = self.check_inner(id, channel).await;
        self.shown(id, channel, r)
    }

    /// `check` that gives up after `limit`: the in-flight check is dropped (its op slot is freed
    /// at once, so a `launch` or `update` right after is admitted, and the state returns to what it
    /// was) and the call fails with `Network` ("check timed out"). Private channels go through the
    /// same remote as `check`.
    pub async fn check_within(
        &self,
        id: &str,
        channel: Option<&str>,
        limit: std::time::Duration,
    ) -> Result<CheckResultDto, Error> {
        let r = match tokio::time::timeout(limit, self.check_inner(id, channel)).await {
            Ok(r) => r,
            Err(_) => Err(Error::new(error::ErrorKind::Network, "check timed out")),
        };
        self.shown(id, channel, r)
    }

    async fn check_inner(&self, id: &str, channel: Option<&str>) -> Result<CheckResultDto, Error> {
        let t = self.target(id, channel)?;
        let (_guard, opts, remote) = self.begin(&t, Op::Check)?;
        match ludix_core::sync::check(&remote, &t.install_dir, &opts).await {
            Err(CoreError::NoBuild(why)) => Ok(CheckResultDto::NoBuild(t.no_build(why).await?)),
            r => Ok(r.map_err(|e| t.error(e))?.into()),
        }
    }

    /// Sync the channel's folder to the channel's release. State: `Updating`. Refused with
    /// `GameRunning` while the game (or one sharing its install folder) runs. A channel other
    /// than the default one copies unchanged files from the default channel's install instead of
    /// downloading them (`SyncOptions::seed_from`).
    pub async fn update(
        &self,
        id: &str,
        channel: Option<&str>,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        self.sync(id, channel, false, on_event).await
    }

    /// `update` that hashes every file instead of trusting size + mtime. State: `Updating`.
    pub async fn repair(
        &self,
        id: &str,
        channel: Option<&str>,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        self.sync(id, channel, true, on_event).await
    }

    /// Hash every file against the release and report problems; changes no game files.
    /// State: `Updating` (it holds the install lock, so it excludes updates like one). Allowed
    /// while the game runs; the state then stays `Running`.
    pub async fn verify(&self, id: &str, channel: Option<&str>) -> Result<VerifyResultDto, Error> {
        let r = self.verify_inner(id, channel).await;
        self.shown(id, channel, r)
    }

    async fn verify_inner(
        &self,
        id: &str,
        channel: Option<&str>,
    ) -> Result<VerifyResultDto, Error> {
        let t = self.target(id, channel)?;
        let (_guard, opts, remote) = self.begin(&t, Op::Verify)?;
        match ludix_core::sync::verify_install(&remote, &t.install_dir, &opts).await {
            Err(CoreError::NoBuild(why)) => Ok(VerifyResultDto::NoBuild(t.no_build(why).await?)),
            r => Ok(r.map_err(|e| t.error(e))?.into()),
        }
    }

    /// Start the channel's copy of the game's configured executable (the launch spec resolved
    /// inside the channel's folder), with `extra_args` appended to the configured args (only if
    /// `launch.allowExtraArgs`). Returns once the process has spawned; state `Running` until it
    /// exits, then `ludix://game-exited` and back to `Idle` (exit `code` is null for a Unix
    /// signal, and may be a negative NTSTATUS on Windows). On Windows the exe must be a `.exe`
    /// file; on a Mac it may be an `.app`, whose program is started directly.
    ///
    /// Refused with `Busy` while the channel has an `update`, `repair` or `verify` in flight or
    /// already runs (a `check` in flight does not hold it back; the state shows `Running`), and with
    /// `Invalid` if the launch config does not hold against the filesystem as it is now (exe an
    /// existing file and cwd an existing folder, both inside the folder). A spawn failure is an
    /// error and the state stays `Idle`. Blocking (filesystem checks and process creation): call
    /// it off the async runtime.
    pub fn launch(
        &self,
        id: &str,
        channel: Option<&str>,
        extra_args: Vec<String>,
    ) -> Result<LaunchedDto, Error> {
        self.launch_with(id, channel, extra_args, |_| Ok(()))
    }

    /// [`launch`](Self::launch), running `before_spawn` with the confirmed folder once the
    /// launch is admitted (the slot is reserved, no update, repair or verify on its folder is in flight, the exe
    /// and cwd hold) and just before the process spawns. An error from it is returned as is, the
    /// slot is released and nothing starts. Rust only.
    pub fn launch_with(
        &self,
        id: &str,
        channel: Option<&str>,
        extra_args: Vec<String>,
        before_spawn: impl FnOnce(&Path) -> Result<(), Error>,
    ) -> Result<LaunchedDto, Error> {
        let r = self.launch_inner(id, channel, extra_args, before_spawn);
        self.shown(id, channel, r)
    }

    fn launch_inner(
        &self,
        id: &str,
        channel: Option<&str>,
        extra_args: Vec<String>,
        before_spawn: impl FnOnce(&Path) -> Result<(), Error>,
    ) -> Result<LaunchedDto, Error> {
        let slot = self.slot(id, channel)?;
        let game = {
            let reg = self.read_registry();
            let mut game = reg.get(id)?.clone();
            game.install_dir = Self::slot_dir(&reg, &slot)?;
            game
        };
        let reservation =
            launch::Reservation::new(self.ops.clone(), slot.clone(), game.install_dir.clone())?;
        self.confirm_dir(&slot, &game.install_dir)?;
        let plan = launch::plan(&game, extra_args)?;
        before_spawn(&game.install_dir)?;
        let to_watcher = launch::watcher(self.ops.clone(), slot)?;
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
        channel: Option<&str>,
        full_repair: bool,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        let r = self.sync_inner(id, channel, full_repair, on_event).await;
        self.shown(id, channel, r)
    }

    async fn sync_inner(
        &self,
        id: &str,
        channel: Option<&str>,
        full_repair: bool,
        on_event: impl Fn(SyncEventDto) + Send + Sync + 'static,
    ) -> Result<SyncOutcomeDto, Error> {
        let t = self.target(id, channel)?;
        let (_guard, mut opts, remote) = self.begin(&t, Op::Update)?;
        opts.full_repair = full_repair;
        let throttle = Throttle::new(on_event);
        let r = ludix_core::sync::sync(&remote, &t.install_dir, &opts, |e| throttle.core(e)).await;
        let outcome: SyncOutcomeDto = match r {
            Err(CoreError::NoBuild(why)) => SyncOutcomeDto::NoBuild(t.no_build(why).await?),
            r => r.map_err(|e| t.error(e))?.into(),
        };
        throttle.send(SyncEventDto::Done {
            outcome: outcome.clone(),
        });
        Ok(outcome)
    }

    fn target(&self, id: &str, channel: Option<&str>) -> Result<Target, Error> {
        let reg = self.read_registry();
        let g = reg.get(id)?;
        let ch = reg.channel_key(id, channel)?;
        let slot = Slot::new(id, ch.as_deref());
        Ok(Target {
            install_dir: Self::slot_dir(&reg, &slot)?,
            project: g.config.project.clone(),
            public_key: g.public_key.clone(),
            channel: ch.clone().unwrap_or_else(|| g.config.channel.clone()),
            // Another channel seeds from the default channel's install; the default seeds from
            // nothing.
            seed_from: match ch {
                Some(_) => vec![g.install_dir.clone()],
                None => Vec::new(),
            },
            system: g.config.system.clone(),
            private: g.private,
            slot,
        })
    }

    /// Start `op` (or fail with `Busy`/`GameRunning`), then build cancellable options and
    /// the remote. The fetcher is only created once the operation is admitted.
    fn begin(&self, t: &Target, op: Op) -> Result<(OpGuard, SyncOptions, Arc<Remote>), Error> {
        let needs_remote = t.private
            || (t.slot.channel.is_some()
                && self
                    .channels_need_remote
                    .load(std::sync::atomic::Ordering::SeqCst));
        let has_remote = || {
            self.remotes
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&t.slot)
        };
        if needs_remote && !has_remote() {
            return Err(t.error(CoreError::AccessDenied("no_remote".into())));
        }
        let cancel = CancelToken::new();
        self.ops
            .begin(&t.slot, t.install_dir.clone(), op, Some(cancel.clone()))?;
        let guard = OpGuard {
            ops: self.ops.clone(),
            slot: t.slot.clone(),
        };
        self.confirm_dir(&t.slot, &t.install_dir)?;
        let mut opts = SyncOptions::new(t.channel.clone());
        opts.system = t.system.clone();
        opts.cancel = Some(cancel);
        opts.seed_from = t.seed_from.clone();
        let set = self
            .remotes
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&t.slot)
            .cloned();
        let remote = match set {
            Some(r) => r,
            // The remote went away since the check above (`clear_channel`): still never the CDN.
            None if needs_remote => {
                return Err(t.error(CoreError::AccessDenied("no_remote".into())))
            }
            None => {
                let fetcher = (self.fetcher)(&self.cdn, &t.project);
                Arc::new(Remote::new(
                    fetcher,
                    t.project.clone(),
                    t.public_key.clone(),
                ))
            }
        };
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
    let path_err = |e: tauri::Error| Error::new(error::ErrorKind::Io, e.to_string());
    let local_data = app.path().app_local_data_dir().map_err(path_err)?;
    let exe_dir = config::relative_root(
        &exe,
        &local_data,
        launch::appdir().as_deref(),
        config::is_writable,
    )
    .ok_or_else(|| Error::invalid("cannot determine the launcher executable folder"))?;
    Ok(BaseDirs {
        exe_dir,
        app_data: app.path().app_data_dir().map_err(path_err)?,
        local_data,
    })
}

fn setup<R: Runtime>(
    app: &AppHandle<R>,
    config: Config,
    fetcher: FetcherFactory,
) -> Result<(), Error> {
    start_log(app, &config);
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
        remotes: Default::default(),
        launcher_busy: Default::default(),
        channels_need_remote: Default::default(),
    });
    Ok(())
}

/// Open the launcher's log (`diag`) in the app's log folder and write the start line. Never fails the setup.
fn start_log<R: Runtime>(app: &AppHandle<R>, config: &Config) {
    // release builds only, so `tauri dev` and the tests write nothing to the real app-data folder
    if diag::file_enabled() {
        if let Ok(dir) = app.path().app_log_dir() {
            diag::init(&dir, &app.package_info().version.to_string());
        }
    }
    let channel = config
        .launcher
        .as_ref()
        .map_or("none", |l| l.channel.as_str());
    diag::log(
        "start",
        &diag::start_message(&app.config().identifier, channel, config.cdn.as_str()),
    );
}

/// Plugin configured from `plugins.ludix` in tauri.conf.json. Setup fails (the app does not start)
/// if the config is missing or any configured game is invalid.
pub fn init<R: Runtime>() -> TauriPlugin<R, Config> {
    let b = Builder::<R, Config>::new("ludix")
        .invoke_handler(handler!())
        .setup(|app, api| Ok(setup(app, api.config().clone(), http_fetcher_factory())?));
    match context_menu::script() {
        Some(js) => b.js_init_script(js.to_string()),
        None => b,
    }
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
    let b = Builder::<R>::new("ludix")
        .invoke_handler(handler!())
        .setup(move |app, _| Ok(setup(app, config, fetcher)?));
    match context_menu::script() {
        Some(js) => b.js_init_script(js.to_string()),
        None => b,
    }
    .build()
}
