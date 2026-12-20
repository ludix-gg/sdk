//! IPC command handlers. Each command name must also appear in COMMANDS in build.rs.
//! Thin wrappers over the Rust API on [`crate::Ludix`]; JS arguments are camelCase
//! (`gameId`, `onEvent`). Game commands take an optional `channel` (omitted = the game's default
//! channel, as before). Result and event shapes are documented in [`crate::events`].

use crate::config::GameConfig;
use crate::error::{Error, ErrorKind};
use crate::events::{CheckResultDto, LaunchedDto, SyncEventDto, SyncOutcomeDto, VerifyResultDto};
use crate::game::GameState;
use crate::launcher::{LauncherCheckDto, LauncherInstallDto, LauncherProgressDto};
use crate::registry::GameInfo;
use crate::LudixExt;
use tauri::ipc::Channel;
use tauri::{command, AppHandle, Runtime};

/// Write a failed operation to the launcher's log (`diag`); a cancel the player asked for is not a failure.
fn logged<T>(area: &str, what: &str, r: Result<T, Error>) -> Result<T, Error> {
    if let Err(e) = &r {
        if e.kind != ErrorKind::Cancelled {
            crate::diag::log(area, &format!("{what}: {e}"));
        }
    }
    r
}

/// `game "<id>"` or `game "<id>" channel "<channel>"`, for log lines.
fn which(game_id: &str, channel: Option<&str>) -> String {
    match channel {
        Some(c) => format!("game {game_id:?} channel {c:?}"),
        None => format!("game {game_id:?}"),
    }
}

#[command]
pub(crate) fn games<R: Runtime>(app: AppHandle<R>) -> Vec<GameInfo> {
    app.ludix().games()
}

/// Gated behind `ludix:allow-register`, which is not part of `ludix:default`.
#[command]
pub(crate) fn register<R: Runtime>(app: AppHandle<R>, game: GameConfig) -> Result<(), Error> {
    app.ludix().register(game)
}

#[command]
pub(crate) fn status<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
) -> Result<GameState, Error> {
    app.ludix().status(&game_id, channel.as_deref())
}

#[command]
pub(crate) fn cancel<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
) -> Result<(), Error> {
    app.ludix().cancel(&game_id, channel.as_deref())
}

#[command]
pub(crate) async fn check<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
    timeout_ms: Option<u64>,
) -> Result<CheckResultDto, Error> {
    let ludix = app.ludix();
    let r = match timeout_ms {
        Some(ms) => {
            ludix
                .check_within(
                    &game_id,
                    channel.as_deref(),
                    std::time::Duration::from_millis(ms),
                )
                .await
        }
        None => ludix.check(&game_id, channel.as_deref()).await,
    };
    let what = format!("{} check", which(&game_id, channel.as_deref()));
    logged("update", &what, r)
}

#[command]
pub(crate) async fn verify<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
) -> Result<VerifyResultDto, Error> {
    let r = app.ludix().verify(&game_id, channel.as_deref()).await;
    let what = format!("{} verify", which(&game_id, channel.as_deref()));
    logged("update", &what, r)
}

#[command]
pub(crate) async fn update<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
    on_event: Channel<SyncEventDto>,
) -> Result<SyncOutcomeDto, Error> {
    let r = app
        .ludix()
        .update(&game_id, channel.as_deref(), forward(on_event))
        .await;
    let what = format!("{} update", which(&game_id, channel.as_deref()));
    logged("update", &what, r)
}

#[command]
pub(crate) async fn repair<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
    on_event: Channel<SyncEventDto>,
) -> Result<SyncOutcomeDto, Error> {
    let r = app
        .ludix()
        .repair(&game_id, channel.as_deref(), forward(on_event))
        .await;
    let what = format!("{} repair", which(&game_id, channel.as_deref()));
    logged("update", &what, r)
}

/// A closed webview must not fail the update, so send errors are ignored.
fn forward(ch: Channel<SyncEventDto>) -> impl Fn(SyncEventDto) + Send + Sync + 'static {
    move |e| {
        let _ = ch.send(e);
    }
}

/// `launch({ gameId, channel?, extraArgs? })` → `{ pid }`. Path checks and process creation block, so
/// they run on the blocking pool; the exit is watched by a thread independent of this call.
#[command]
pub(crate) async fn launch<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
    extra_args: Option<Vec<String>>,
) -> Result<LaunchedDto, Error> {
    let what = format!("{} launch", which(&game_id, channel.as_deref()));
    let r = tauri::async_runtime::spawn_blocking(move || {
        app.ludix()
            .launch(&game_id, channel.as_deref(), extra_args.unwrap_or_default())
    })
    .await
    .map_err(|e| Error::new(ErrorKind::Io, format!("launch task failed: {e}")))
    .and_then(|r| r);
    logged("launch", &what, r)
}

#[command]
pub(crate) async fn launcher_check<R: Runtime>(
    app: AppHandle<R>,
) -> Result<LauncherCheckDto, Error> {
    logged("self-update", "check", app.ludix().launcher_check().await)
}

/// Does not relaunch; the caller does (`@tauri-apps/plugin-process`).
#[command]
pub(crate) async fn launcher_install<R: Runtime>(
    app: AppHandle<R>,
    on_event: Channel<LauncherProgressDto>,
) -> Result<LauncherInstallDto, Error> {
    let r = app
        .ludix()
        .launcher_install(move |e| {
            let _ = on_event.send(e);
        })
        .await;
    logged("self-update", "install", r)
}
