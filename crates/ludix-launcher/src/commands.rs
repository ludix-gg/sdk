//! IPC commands of the `ludix-launcher` plugin. Errors use the Ludix plugin's `{kind, message}`.

use crate::args::{build_args, check_choices};
use crate::prefs::{self, Prefs};
use crate::spec::PublicConfig;
use crate::Core;
use std::path::Path;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_ludix::error::{Error, ErrorKind};
use tauri_plugin_ludix::events::LaunchedDto;
use tauri_plugin_ludix::game::GameState;
use tauri_plugin_ludix::registry::GameInfo;
use tauri_plugin_ludix::LudixExt;
use tauri_plugin_opener::OpenerExt as _;

fn io_err(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::Io, e.to_string())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(io_err)?
}

#[tauri::command]
pub(crate) fn config<R: Runtime>(app: AppHandle<R>, core: State<'_, Core>) -> PublicConfig {
    core.baked
        .public_config(&app.package_info().version.to_string())
}

/// Saved preferences, with `autostart` read back from the system when possible.
#[tauri::command]
pub(crate) fn prefs<R: Runtime>(app: AppHandle<R>, core: State<'_, Core>) -> Prefs {
    let mut p = core.prefs().clone();
    if let Ok(on) = app.autolaunch().is_enabled() {
        p.autostart = on;
    }
    p
}

/// Validate and save the player's preferences; returns what was saved. `installDirs` is ignored
/// (use `set_install_dir`). `gameChoices` must name games of this launcher, and each game's
/// choices existing options of that game that pass their rules. An old-shape `choices` map is
/// taken as the first game's.
#[tauri::command]
pub(crate) async fn set_prefs<R: Runtime>(
    app: AppHandle<R>,
    mut prefs: Prefs,
) -> Result<Prefs, Error> {
    blocking(move || {
        let core = app.state::<Core>();
        prefs.migrate(core.baked.first_game_id());
        for (game, choices) in &prefs.game_choices {
            if !core.baked.game_ids().contains(&game.as_str()) {
                return Err(Error::invalid(format!("unknown game {game:?}")));
            }
            check_choices(core.baked.launch_options_for(game), choices)
                .map_err(|e| Error::invalid(format!("game {game:?}: {e}")))?;
        }
        if !prefs::valid_language(&prefs.language) {
            return Err(Error::invalid(format!(
                "invalid language {:?}",
                prefs.language
            )));
        }
        let mut saved = core.prefs();
        let autolaunch = app.autolaunch();
        if autolaunch.is_enabled().ok() != Some(prefs.autostart) {
            if prefs.autostart {
                autolaunch.enable()
            } else {
                autolaunch.disable()
            }
            .map_err(io_err)?;
        }
        let next = Prefs {
            install_dirs: saved.install_dirs.clone(),
            ..prefs
        };
        prefs::save(&core.prefs_path, &next)?;
        *saved = next.clone();
        Ok(next)
    })
    .await
}

/// Launch a game (default: the first). Its argv is built here, from that game's baked launch
/// options and its saved choices, re-validated now; page script passes nothing else. Closes the
/// main window afterwards if `closeOnPlay` is set.
#[tauri::command]
pub(crate) async fn play<R: Runtime>(
    app: AppHandle<R>,
    game_id: Option<String>,
) -> Result<LaunchedDto, Error> {
    let launched_app = app.clone();
    let close = blocking(move || {
        let app = launched_app;
        let core = app.state::<Core>();
        let id = game_id.unwrap_or_else(|| core.baked.first_game_id().to_string());
        let game = core.baked.system.games.iter().find(|g| g.id == id);
        let (args, writes, close) = {
            let p = core.prefs();
            let none = Default::default();
            let choices = p.game_choices.get(&id).unwrap_or(&none);
            let opts = core.baked.launch_options_for(&id);
            let fixed = game.map(|g| g.args.as_slice()).unwrap_or_default();
            // Fixed args with their placeholders filled, then each option's own args.
            let mut args = crate::settings::fill_args(fixed, opts, choices)
                .map_err(|e| Error::invalid(e.to_string()))?;
            args.extend(build_args(opts, choices).map_err(|e| Error::invalid(e.to_string()))?);
            let mut writes = Vec::new();
            for o in opts {
                if let Some(t) = o.target() {
                    let value = crate::settings::setting_value(o, choices.get(o.id()))
                        .map_err(|e| Error::invalid(e.to_string()))?;
                    writes.push(crate::targets::Write {
                        label: o.label().to_string(),
                        target: t.clone(),
                        value,
                    });
                }
            }
            (args, writes, p.close_on_play)
        };
        // Settings targets, just before launch, only while the game is idle (otherwise `launch`
        // refuses and says why, and nothing is written).
        if !writes.is_empty() && app.ludix().status(&id)? == GameState::Idle {
            let info = app
                .ludix()
                .games()
                .into_iter()
                .find(|g| g.id == id)
                .ok_or_else(|| Error::not_configured(&id))?;
            let key = game.and_then(|g| g.registry_key.as_deref());
            crate::targets::write_targets(Path::new(&info.install_dir), key, &writes).map_err(
                |(label, e)| {
                    let kind = match e {
                        crate::targets::WriteError::Invalid(_) => ErrorKind::Invalid,
                        crate::targets::WriteError::Io(_) => ErrorKind::Io,
                    };
                    Error::new(kind, format!("setting {label:?}: {e}"))
                },
            )?;
        }
        let launched = app.ludix().launch(&id, args)?;
        Ok((launched, close))
    })
    .await?;
    let (launched, close) = close;
    if close {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.close();
        }
    }
    Ok(launched)
}

/// Re-point a game at a folder the player chose and remember it across starts.
#[tauri::command]
pub(crate) async fn set_install_dir<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    path: String,
) -> Result<GameInfo, Error> {
    blocking(move || {
        let core = app.state::<Core>();
        let mut saved = core.prefs();
        let info = app.ludix().set_install_dir(&game_id, &path)?;
        // The game now uses the folder; record it even if saving fails (then only this run
        // remembers it, and the error says so).
        saved.install_dirs.insert(game_id, path);
        prefs::save(&core.prefs_path, &saved)?;
        Ok(info)
    })
    .await
}

/// Open an `http`/`https` URL in the system browser (the template's links). Any other scheme is
/// refused (`Invalid`). The page gets no `opener:*` permission; this is its only way to open URLs.
#[tauri::command]
pub(crate) fn open_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), Error> {
    let url = crate::web::web_url(&url).map_err(Error::invalid)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(io_err)
}

/// The server's status, fetched by the core from the baked `values.statusUrl` (the page cannot
/// pass a URL): `{online, players?}`. `NotConfigured` without a status URL, `Network` when the
/// endpoint cannot be read (5 s timeout, 64 KB cap), `Invalid` for a body of another shape.
#[tauri::command]
pub(crate) async fn server_status(
    core: State<'_, Core>,
) -> Result<crate::status::ServerStatus, Error> {
    let url = core.baked.status_url().ok_or_else(|| {
        Error::new(
            ErrorKind::NotConfigured,
            "this launcher has no server status URL",
        )
    })?;
    crate::status::fetch(&url).await.map_err(|e| match e {
        crate::status::FetchError::Network(m) => Error::new(ErrorKind::Network, m),
        crate::status::FetchError::Invalid(m) => Error::invalid(m),
    })
}

/// Map a failed fetch of a published file: not published yet is `NotConfigured`.
fn content_error(what: &str, e: crate::fetch::FetchError) -> Error {
    match e {
        crate::fetch::FetchError::NotFound => Error::new(
            ErrorKind::NotConfigured,
            format!("this launcher has no {what} published"),
        ),
        crate::fetch::FetchError::Network(m) => Error::new(ErrorKind::Network, m),
    }
}

/// Where a content file is: the game's project with `game_id`, else the launcher's project.
/// An unknown game id is `NotConfigured`.
fn content_file_url(core: &Core, game_id: Option<&str>, file: &str) -> Result<url::Url, Error> {
    match game_id {
        None => Ok(core.baked.content_url(file)),
        Some(id) => core
            .baked
            .game_content_url(id, file)
            .ok_or_else(|| Error::not_configured(id)),
    }
}

/// The news, fetched by the core from `{cdn}/p/{project}/news.json` (the page cannot pass a URL),
/// where `project` is the launcher's, or with `gameId` that game's: `{updatedAt, posts}`, links
/// and images vetted. `NotConfigured` when no news is published (404) or the game is unknown,
/// `Network` when unreachable (5 s timeout, 64 KB cap), `Invalid` for a body of another shape or
/// version.
#[tauri::command]
pub(crate) async fn news(
    core: State<'_, Core>,
    game_id: Option<String>,
) -> Result<crate::content::News, Error> {
    let url = content_file_url(&core, game_id.as_deref(), "news.json")?;
    let body = crate::fetch::get_capped(&url, crate::content::NEWS_MAX_BYTES, "news")
        .await
        .map_err(|e| content_error("news", e))?;
    crate::content::parse_news(&body, &core.baked.system.cdn).map_err(Error::invalid)
}

/// The welcome message (Markdown), fetched from `{cdn}/p/{project}/welcome.json`, the launcher's
/// or with `gameId` that game's: `{updatedAt, markdown}`. Errors as for [`news`] (128 KB cap).
#[tauri::command]
pub(crate) async fn welcome(
    core: State<'_, Core>,
    game_id: Option<String>,
) -> Result<crate::content::Welcome, Error> {
    let url = content_file_url(&core, game_id.as_deref(), "welcome.json")?;
    let body = crate::fetch::get_capped(&url, crate::content::WELCOME_MAX_BYTES, "welcome")
        .await
        .map_err(|e| content_error("welcome message", e))?;
    crate::content::parse_welcome(&body).map_err(Error::invalid)
}

/// The game a notes command is for: `game_id`, or the first game. Unknown ids are `NotConfigured`.
fn notes_game(core: &Core, game_id: Option<String>) -> Result<(String, String), Error> {
    let id = game_id.unwrap_or_else(|| core.baked.first_game_id().to_string());
    let (project, channel) = core
        .baked
        .game_channel(&id)
        .ok_or_else(|| Error::not_configured(&id))?;
    Ok((id.clone(), crate::notes::seen_key(project, channel)))
}

async fn fetch_notes(core: &Core, game_id: &str) -> Result<crate::notes::ReleaseNotes, Error> {
    let url = core
        .baked
        .notes_url(game_id)
        .ok_or_else(|| Error::not_configured(game_id))?;
    let body = crate::fetch::get_capped(&url, crate::notes::NOTES_MAX_BYTES, "release notes")
        .await
        .map_err(|e| content_error("release notes", e))?;
    crate::notes::parse_notes(&body).map_err(Error::invalid)
}

/// The release notes of a game's channel (default: the first game), fetched by the core from
/// `{cdn}/p/{project}/notes/{channel}.json`: `{updatedAt, channel, releases}`, newest first.
/// `NotConfigured` when none are published, `Network` when unreachable (5 s, 2 MB cap), `Invalid`
/// for a body of another shape or version.
#[tauri::command]
pub(crate) async fn release_notes(
    core: State<'_, Core>,
    game_id: Option<String>,
) -> Result<crate::notes::ReleaseNotes, Error> {
    let (id, _) = notes_game(&core, game_id)?;
    fetch_notes(&core, &id).await
}

/// The installed release's notes when the player has not been shown them yet, else `null`. With
/// no seen record (a fresh install) the installed release is recorded silently. Nothing is
/// recorded when the installed release has no notes, so notes added later still show. Fetch errors
/// as for [`release_notes`], except that no published file is `null`.
#[tauri::command]
pub(crate) async fn unseen_release_notes<R: Runtime>(
    app: AppHandle<R>,
    game_id: Option<String>,
) -> Result<Option<crate::notes::ReleaseNote>, Error> {
    use crate::notes::{decide, Decision};
    let core = app.state::<Core>();
    let (id, key) = notes_game(&core, game_id)?;
    let installed = app.ludix().installed_release(&id)?;
    let seen = {
        let _g = core.seen_lock();
        crate::notes::load_seen(&core.seen_path()).remove(&key)
    };
    match decide(seen.as_deref(), installed.as_deref()) {
        Decision::Nothing => Ok(None),
        Decision::Record(rid) => {
            let _g = core.seen_lock();
            crate::notes::save_seen(&core.seen_path(), &key, &rid)?;
            Ok(None)
        }
        Decision::Fetch(rid) => match fetch_notes(&core, &id).await {
            Ok(notes) => Ok(crate::notes::unseen(notes, &rid)),
            Err(e) if e.kind == ErrorKind::NotConfigured => Ok(None),
            Err(e) => Err(e),
        },
    }
}

/// Remember that the player was shown `release_id`'s notes on the game's channel.
#[tauri::command]
pub(crate) fn mark_release_notes_seen(
    core: State<'_, Core>,
    game_id: Option<String>,
    release_id: String,
) -> Result<(), Error> {
    if !crate::notes::valid_release_id(&release_id) {
        return Err(Error::invalid(format!("invalid release id {release_id:?}")));
    }
    let (_, key) = notes_game(&core, game_id)?;
    let _g = core.seen_lock();
    crate::notes::save_seen(&core.seen_path(), &key, &release_id)?;
    Ok(())
}
