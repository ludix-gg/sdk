//! IPC commands of the `ludix-launcher` plugin. Errors use the Ludix plugin's `{kind, message}`.

use crate::args::{build_args, check_choices};
use crate::prefs::{self, Prefs};
use crate::spec::PublicConfig;
use crate::Core;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_ludix::error::{Error, ErrorKind};
use tauri_plugin_ludix::events::LaunchedDto;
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
/// (use `set_install_dir`). Choices must name existing options and pass their rules.
#[tauri::command]
pub(crate) async fn set_prefs<R: Runtime>(app: AppHandle<R>, prefs: Prefs) -> Result<Prefs, Error> {
    blocking(move || {
        let core = app.state::<Core>();
        check_choices(&core.baked.launch_options, &prefs.choices)
            .map_err(|e| Error::invalid(e.to_string()))?;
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

/// Launch a game (default: the first). Its argv is built here, from the baked launch options and
/// the saved choices, re-validated now; page script passes nothing else. Launch options apply
/// to the first game only. Closes the main window afterwards if `closeOnPlay` is set.
#[tauri::command]
pub(crate) async fn play<R: Runtime>(
    app: AppHandle<R>,
    game_id: Option<String>,
) -> Result<LaunchedDto, Error> {
    let launched_app = app.clone();
    let close = blocking(move || {
        let app = launched_app;
        let core = app.state::<Core>();
        let first = core.baked.first_game_id().to_string();
        let id = game_id.unwrap_or_else(|| first.clone());
        let (args, close) = {
            let p = core.prefs();
            let args = if id == first {
                build_args(&core.baked.launch_options, &p.choices)
                    .map_err(|e| Error::invalid(e.to_string()))?
            } else {
                Vec::new()
            };
            (args, p.close_on_play)
        };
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

/// The launcher's news, fetched by the core from `{cdn}/p/{project}/news.json` (the page cannot
/// pass a URL): `{updatedAt, posts}`, links and images vetted. `NotConfigured` when no news is
/// published (404), `Network` when unreachable (5 s timeout, 64 KB cap), `Invalid` for a body of
/// another shape or version.
#[tauri::command]
pub(crate) async fn news(core: State<'_, Core>) -> Result<crate::content::News, Error> {
    let url = core.baked.content_url("news.json");
    let body = crate::fetch::get_capped(&url, crate::content::NEWS_MAX_BYTES, "news")
        .await
        .map_err(|e| content_error("news", e))?;
    crate::content::parse_news(&body, &core.baked.system.cdn).map_err(Error::invalid)
}

/// The launcher's welcome message (Markdown), fetched from `{cdn}/p/{project}/welcome.json`:
/// `{updatedAt, markdown}`. Errors as for [`news`] (128 KB cap).
#[tauri::command]
pub(crate) async fn welcome(core: State<'_, Core>) -> Result<crate::content::Welcome, Error> {
    let url = core.baked.content_url("welcome.json");
    let body = crate::fetch::get_capped(&url, crate::content::WELCOME_MAX_BYTES, "welcome")
        .await
        .map_err(|e| content_error("welcome message", e))?;
    crate::content::parse_welcome(&body).map_err(Error::invalid)
}
