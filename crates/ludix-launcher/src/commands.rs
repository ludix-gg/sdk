//! IPC commands of the `ludix-launcher` plugin. Errors use the Ludix plugin's `{kind, message}`.

use crate::args::{build_args, check_choices, Choices};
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
    core.baked()
        .public_config(&app.package_info().version.to_string())
}

/// Saved preferences, with `autostart` read back from the system when possible.
#[tauri::command]
pub(crate) fn prefs<R: Runtime>(app: AppHandle<R>, core: State<'_, Core>) -> Prefs {
    let mut p = core.prefs().clone();
    // Choices kept for a game that isn't in the launcher now are not the page's business.
    let baked = core.baked();
    p.game_choices
        .retain(|id, _| baked.game_ids().contains(&id.as_str()));
    if let Ok(on) = app.autolaunch().is_enabled() {
        p.autostart = on;
    }
    p
}

/// Validate and save the player's preferences; returns what was saved. `installDirs` is ignored
/// (use `set_install_dir`), and so are `selectedChannels` (`set_channel`) and
/// `channelDirs` (`set_channel_dir`). `gameChoices` must name games of this launcher, and each game's
/// choices existing options of that game that pass their rules. An old-shape `choices` map is
/// taken as the first game's.
#[tauri::command]
pub(crate) async fn set_prefs<R: Runtime>(
    app: AppHandle<R>,
    mut prefs: Prefs,
) -> Result<Prefs, Error> {
    blocking(move || {
        let core = app.state::<Core>();
        let baked = core.baked();
        let listed = |id: &str| baked.game_ids().contains(&id);
        prefs.migrate(baked.first_game_id());
        // A private game can leave the launcher while the page still sends its choices: what is saved stays.
        let kept: Vec<(String, Choices)> = core
            .prefs()
            .game_choices
            .iter()
            .filter(|(id, _)| !listed(id))
            .map(|(id, c)| (id.clone(), c.clone()))
            .collect();
        for (game, choices) in kept {
            prefs.game_choices.insert(game, choices);
        }
        for (game, choices) in prefs.game_choices.iter().filter(|(id, _)| listed(id)) {
            check_choices(baked.launch_options_for(game), choices)
                .map_err(|e| Error::invalid(format!("game {game:?}: {e}")))?;
        }
        if let Some(game) = prefs
            .game_choices
            .keys()
            .find(|id| !listed(id) && !core.prefs().game_choices.contains_key(*id))
        {
            return Err(Error::invalid(format!("unknown game {game:?}")));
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
            if prefs.autostart {
                // The plugin's entry is unquoted (and machine-wide when elevated): rewritten quoted, per user.
                crate::autostart::fix(&app);
            }
        }
        // Folders and the selected channel have their own commands.
        let next = Prefs {
            install_dirs: saved.install_dirs.clone(),
            selected_channels: saved.selected_channels.clone(),
            channel_dirs: saved.channel_dirs.clone(),
            ..prefs
        };
        prefs::save(&core.prefs_path, &next)?;
        *saved = next.clone();
        Ok(next)
    })
    .await
}

/// The served values of the channel `play` starts (see `launch_values`), `None` when the game declares no
/// `launchVars`, the channel is not unlocked (`play` refuses it), or none are known.
async fn served_values<R: Runtime>(
    app: &AppHandle<R>,
    game_id: Option<&str>,
    channel: Option<&str>,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    let core = app.state::<Core>();
    let baked = core.baked();
    let id = game_id.unwrap_or_else(|| baked.first_game_id());
    let g = baked.system.games.iter().find(|g| g.id == id)?;
    if g.launch_vars.is_empty() {
        return None;
    }
    let channel = channel.filter(|c| *c != g.channel);
    let source = crate::channels::values_source(app, &g.id, channel.unwrap_or(&g.channel));
    match source {
        Some(crate::channels::ValuesSource::Private(values)) => return Some(values),
        // Not unlocked: only the default channel of a built-in game is simply public.
        None if channel.is_some() || baked.cards.contains_key(&g.id) => return None,
        _ => {}
    }
    let url = baked.game_content_url(&g.id, crate::launch_values::FILE)?;
    crate::launch_values::public_values(
        &url,
        &core.launch_values_path(),
        &g.project,
        channel.unwrap_or(&g.channel),
        |m| tauri_plugin_ludix::diag::log("play", m),
    )
    .await
}

/// Launch a game (default: the first). Its argv is built here, from that game's baked launch
/// options and its saved choices, re-validated now; page script passes nothing else. Closes the
/// main window afterwards if `closeOnPlay` is set. With `channel` (not the default one), that
/// channel's copy is started, only while it is unlocked: `AccessEnded` once its access ended. Launch
/// options are shared by every channel; settings targets are written in the started channel's folder.
#[tauri::command]
pub(crate) async fn play<R: Runtime>(
    app: AppHandle<R>,
    game_id: Option<String>,
    channel: Option<String>,
) -> Result<LaunchedDto, Error> {
    let served = served_values(&app, game_id.as_deref(), channel.as_deref()).await;
    let launched_app = app.clone();
    let close = blocking(move || {
        let app = launched_app;
        let core = app.state::<Core>();
        let baked = core.baked();
        let id = game_id.unwrap_or_else(|| baked.first_game_id().to_string());
        let game = baked.system.games.iter().find(|g| g.id == id);
        let channel = channel.filter(|c| game.is_none_or(|g| g.channel != *c));
        if let (Some(c), Some(_)) = (&channel, game) {
            crate::channels::check_playable(&app, &id, c)?;
        }
        let (args, writes, close) = {
            let p = core.prefs();
            let none = Default::default();
            let choices = p.game_choices.get(&id).unwrap_or(&none);
            let opts = baked.launch_options_for(&id);
            let fixed = game.map(|g| g.args.as_slice()).unwrap_or_default();
            // The channel's values for `{channel.<key>}`: served ones that pass, else the defaults.
            let vars = game.map(|g| g.launch_vars.as_slice()).unwrap_or_default();
            let (channel_values, refused) = crate::settings::channel_values(vars, served.as_ref());
            if !refused.is_empty() {
                tauri_plugin_ludix::diag::log(
                    "play",
                    &format!(
                        "invalid channel values, using the defaults: {}",
                        refused.join(", ")
                    ),
                );
            }
            // Fixed args with their placeholders filled, then each option's own args.
            let mut args = crate::settings::fill_args(fixed, opts, choices, &channel_values)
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
        // Settings targets, once the launch is admitted (slot reserved, no update, verify or other game running on
        // the install dir, exe found) and just before the spawn: a refused launch writes nothing,
        // and a failed write starts nothing.
        let key = game.and_then(|g| g.registry_key.as_deref());
        let launched = app
            .ludix()
            .launch_with(&id, channel.as_deref(), args, |dir| {
                if writes.is_empty() {
                    return Ok(());
                }
                crate::targets::write_targets(dir, key, &writes).map_err(|(label, e)| {
                    let kind = match e {
                        crate::targets::WriteError::Invalid(_) => ErrorKind::Invalid,
                        crate::targets::WriteError::Io(_) => ErrorKind::Io,
                    };
                    Error::new(kind, format!("setting {label:?}: {e}"))
                })
            })?;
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

/// The server's status, fetched by the core from the baked `values.statusUrl`, or with `game_id` from that
/// game's own `values.games[<id>].statusUrl` (the page cannot pass a URL): `{online, players?}`. `NotConfigured`
/// without a status URL (a game never falls back to the launcher's) or for an unknown game, `Network` when the
/// endpoint cannot be read (5 s timeout, 64 KB cap), `Invalid` for a body of another shape.
#[tauri::command]
pub(crate) async fn server_status(
    core: State<'_, Core>,
    game_id: Option<String>,
) -> Result<crate::status::ServerStatus, Error> {
    let (url, whose) = match &game_id {
        None => (core.baked().status_url(), "launcher"),
        Some(id) => (core.baked().game_status_url(id), "game"),
    };
    let url = url.ok_or_else(|| {
        Error::new(
            ErrorKind::NotConfigured,
            format!("this {whose} has no server status URL"),
        )
    })?;
    crate::status::fetch(&url).await.map_err(|e| match e {
        crate::status::FetchError::Network(m) => Error::new(ErrorKind::Network, m),
        crate::status::FetchError::Invalid(m) => Error::invalid(m),
    })
}

/// A Discord server's public widget (`https://discord.com/api/guilds/{guildId}/widget.json`): its name, how many
/// members are online and the widget's invite. The page passes only the server id (17–20 digits), never a URL.
/// `Invalid` for another id or body, `NotConfigured` when the server has no widget turned on (Discord answers 403) or
/// does not exist, `Network` when unreachable (5 s timeout, 256 KB cap).
#[tauri::command]
pub(crate) async fn discord_widget(
    guild_id: String,
) -> Result<crate::discord::DiscordWidget, Error> {
    let url = crate::discord::widget_url(&guild_id)
        .ok_or_else(|| Error::invalid("a Discord server id is 17 to 20 digits"))?;
    let body = crate::fetch::get_capped(&url, crate::discord::MAX_BYTES, "Discord widget")
        .await
        .map_err(|e| content_error("Discord widget", e))?;
    crate::discord::parse(&body).map_err(Error::invalid)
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
        None => Ok(core.baked().content_url(file)),
        Some(id) => core
            .baked()
            .game_content_url(id, file)
            .ok_or_else(|| Error::not_configured(id)),
    }
}

/// A content file's bytes, and the game's project when it is one only invited players have (its pictures are then
/// named, not addressed: [`crate::private_games::local_pictures`]).
async fn content_file(
    core: &Core,
    game_id: Option<&str>,
    file: &str,
    max: usize,
    what: &str,
) -> Result<(Vec<u8>, Option<String>), Error> {
    if let Some(project) = game_id.and_then(|id| crate::private_games::private_project(core, id)) {
        let body = crate::private_games::read_file(core, &project, file, max, what).await?;
        return Ok((body, Some(project)));
    }
    let url = content_file_url(core, game_id, file)?;
    let body = crate::fetch::get_capped(&url, max, what)
        .await
        .map_err(|e| content_error(what, e))?;
    Ok((body, None))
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
    let max = crate::content::NEWS_MAX_BYTES;
    let (body, private) = content_file(&core, game_id.as_deref(), "news.json", max, "news").await?;
    match private {
        None => crate::content::parse_news(&body, &core.built_in.system.cdn),
        Some(project) => crate::content::parse_news_with(&body, |image| {
            ludix_spec::card::is_picture_name(image)
                .then(|| crate::private_games::picture_address(&project, image))
        }),
    }
    .map_err(Error::invalid)
}

/// The welcome message (Markdown), fetched from `{cdn}/p/{project}/welcome.json`, the launcher's
/// or with `gameId` that game's: `{updatedAt, markdown}`. Errors as for [`news`] (128 KB cap).
#[tauri::command]
pub(crate) async fn welcome(
    core: State<'_, Core>,
    game_id: Option<String>,
) -> Result<crate::content::Welcome, Error> {
    let max = crate::content::WELCOME_MAX_BYTES;
    let (body, private) = content_file(
        &core,
        game_id.as_deref(),
        "welcome.json",
        max,
        "welcome message",
    )
    .await?;
    let mut welcome = crate::content::parse_welcome(&body).map_err(Error::invalid)?;
    if let Some(project) = private {
        welcome.markdown = crate::private_games::local_pictures(&welcome.markdown, &project);
    }
    Ok(welcome)
}

/// The server status and player count, fetched from `{cdn}/p/{project}/status.json`, the launcher's or with `gameId`
/// that game's: `{updatedAt, status, message?, players?}`. `NotConfigured` when the owner has set no status (404), the
/// status is one this launcher does not know (a newer server's), or the game is unknown, `Network` when unreachable (5 s timeout, 16 KB cap), `Invalid` for another shape or version.
#[tauri::command]
pub(crate) async fn game_status(
    core: State<'_, Core>,
    game_id: Option<String>,
) -> Result<crate::game_status::GameStatus, Error> {
    let max = crate::game_status::MAX_BYTES;
    let (body, _) = content_file(
        &core,
        game_id.as_deref(),
        "status.json",
        max,
        "server status",
    )
    .await?;
    crate::game_status::parse(&body)
        .map_err(Error::invalid)?
        .ok_or_else(|| {
            Error::new(
                ErrorKind::NotConfigured,
                "the server status is one this launcher does not know",
            )
        })
}

/// The game a notes command is for: `game_id`, or the first game. Unknown ids are `NotConfigured`.
fn notes_game(core: &Core, game_id: Option<String>) -> Result<(String, String), Error> {
    let baked = core.baked();
    let id = game_id.unwrap_or_else(|| baked.first_game_id().to_string());
    let (project, channel) = baked
        .game_channel(&id)
        .ok_or_else(|| Error::not_configured(&id))?;
    Ok((id.clone(), crate::notes::seen_key(project, channel)))
}

async fn fetch_notes(core: &Core, game_id: &str) -> Result<crate::notes::ReleaseNotes, Error> {
    let baked = core.baked();
    let (max, what) = (crate::notes::NOTES_MAX_BYTES, "release notes");
    let Some(project) = crate::private_games::private_project(core, game_id) else {
        let url = baked
            .notes_url(game_id)
            .ok_or_else(|| Error::not_configured(game_id))?;
        let body = crate::fetch::get_capped(&url, max, what)
            .await
            .map_err(|e| content_error(what, e))?;
        return crate::notes::parse_notes(&body).map_err(Error::invalid);
    };
    let (_, channel) = baked
        .game_channel(game_id)
        .ok_or_else(|| Error::not_configured(game_id))?;
    let file = format!("notes/{channel}.json");
    let body = crate::private_games::read_file(core, &project, &file, max, what).await?;
    let mut notes = crate::notes::parse_notes(&body).map_err(Error::invalid)?;
    for r in &mut notes.releases {
        r.markdown = crate::private_games::local_pictures(&r.markdown, &project);
    }
    Ok(notes)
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
    let installed = app.ludix().installed_release(&id, None)?;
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

// ---------------------------------------------------------------------------------------------
// Private channels (see `channels`). Without `system.api` they report nothing unlocked, or
// `NotConfigured`.
// ---------------------------------------------------------------------------------------------

/// Every game's channels after a fresh `/access` call (the last known ones when the server can't
/// be reached): `[{game, selected, offline, channels: [{name, label, default, unlocked, installed}]}]`.
/// `[]` without private channels. Sends `ludix://access-ended` for each channel that lost access.
#[tauri::command]
pub(crate) async fn access_status<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<crate::channels::GameAccess>, Error> {
    Ok(crate::channels::access_status(&app).await)
}

/// "Leave Beta": every stored invite that opens `channel` of the game leaves (`DELETE /device`)
/// and is forgotten; other invites keep their channels; files stay. `Network` (with the player
/// text) when the server can't be reached.
#[tauri::command]
pub(crate) async fn forget_access<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: String,
) -> Result<(), Error> {
    crate::channels::forget_access(&app, &game_id, &channel).await
}

/// Select the game's channel (saved as `selectedChannels`): the default one, or an unlocked one
/// (else `Invalid` with "Beta isn't unlocked on this computer. ...").
#[tauri::command]
pub(crate) async fn set_channel<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: String,
) -> Result<(), Error> {
    blocking(move || crate::channels::set_channel(&app, &game_id, &channel)).await
}

/// A channel's folder, whether it is installed, the download it needs and the free space on its
/// drive: `{dir, needsChoice, installed, installedBytes, neededBytes, freeBytes, drive}`.
#[tauri::command]
pub(crate) async fn channel_install_info<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: String,
) -> Result<crate::channels::InstallInfo, Error> {
    crate::channels::install_info(&app, &game_id, &channel).await
}

/// The player's folder for a channel other than the default one (`{dir}`), remembered in
/// `channelDirs`. Refused (`Invalid`) for a folder that overlaps live or another channel.
#[tauri::command]
pub(crate) async fn set_channel_dir<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: String,
    dir: String,
) -> Result<crate::channels::ChannelDir, Error> {
    blocking(move || crate::channels::set_channel_dir(&app, &game_id, &channel, &dir)).await
}

/// "Remove Beta from this computer": the channel's managed files, `.ludix/` and the folder if it
/// is then empty: `{leftFiles}`. Never the default channel (`Invalid`), never live's files.
#[tauri::command]
pub(crate) async fn remove_channel<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: Option<String>,
) -> Result<tauri_plugin_ludix::events::ClearedChannelDto, Error> {
    let channel = channel.ok_or_else(|| {
        tauri_plugin_ludix::diag::log(
            "channels",
            "remove_channel: which channel to remove is missing",
        );
        Error::invalid(crate::access::OUR_FAULT)
    })?;
    blocking(move || crate::channels::remove_channel(&app, &game_id, &channel)).await
}

/// "<Game> (<Label>).lnk" on the desktop for an unlocked channel, starting the launcher with
/// `--channel <name>` (and `--game <id>` when it has several games). Returns the shortcut's path.
/// `NotConfigured` off Windows.
#[tauri::command]
pub(crate) async fn create_channel_shortcut<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
    channel: String,
) -> Result<String, Error> {
    blocking(move || crate::channels::create_shortcut(&app, &game_id, &channel)).await
}

/// The channel events sent before the page first asked (an unlock link that started the launcher,
/// a locked `--channel`), each `{type, ...payload}`; from this call on they are only emitted.
#[tauri::command]
pub(crate) fn take_channel_notices(core: State<'_, Core>) -> Vec<crate::channels::Notice> {
    core.channels.take_notices()
}

/// `{ native }`: whether the native start-up splash is showing (the page then leaves its own splash out and calls
/// [`app_ready`] when ready).
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct SplashState {
    native: bool,
}

#[tauri::command]
pub(crate) fn splash_state() -> SplashState {
    SplashState {
        native: crate::splash::active(),
    }
}

/// The language the page shows: the core's own questions (an invite link) use it, in English for a customer's own
/// language. The kit's `useLauncherLanguage` sends it on every switch.
#[tauri::command]
pub(crate) fn set_ui_language<R: Runtime>(
    app: AppHandle<R>,
    language: String,
) -> Result<(), Error> {
    if !crate::prefs::valid_language(&language) {
        return Err(Error::new(ErrorKind::Invalid, "not a language tag"));
    }
    *app.state::<Core>()
        .channels
        .ui_language
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = language;
    Ok(())
}

/// The page is ready: show the main window (not before the splash's `minMs` since the start) and fade the native
/// splash out. Harmless without one, and when called again.
#[tauri::command]
pub(crate) fn app_ready<R: Runtime>(app: AppHandle<R>) {
    reveal(&app, "the page is ready");
}

/// Show the main window and close the splash, once (`app_ready` or the safety timeout, whichever comes first).
pub(crate) fn reveal<R: Runtime>(app: &AppHandle<R>, why: &'static str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !crate::splash::active() {
        return;
    }
    let app = app.clone();
    ONCE.call_once(move || {
        let min = app
            .try_state::<Core>()
            .and_then(|c| c.built_in.splash.as_ref().map(|s| s.min_ms))
            .unwrap_or(0);
        std::thread::spawn(move || {
            let left =
                std::time::Duration::from_millis(min).saturating_sub(crate::splash::since_start());
            std::thread::sleep(left);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
            crate::splash::close();
            tauri_plugin_ludix::diag::log(
                "splash",
                &format!(
                    "{why}: window shown {} ms after start",
                    crate::splash::since_start().as_millis()
                ),
            );
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Private games (see `private_games`)
// ---------------------------------------------------------------------------------------------

/// "Leave Vega Rift": this computer gives up its invites to the private game, which leaves the launcher; its files stay
/// ([`kept_files`]). `Network` (with the player text) when the server can't be reached.
#[tauri::command]
pub(crate) async fn leave_game<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
) -> Result<(), Error> {
    crate::channels::leave_game(&app, &game_id).await
}

/// Private games that are no longer in the launcher but still have files on this computer:
/// `[{game, name, installedBytes}]`.
#[tauri::command]
pub(crate) async fn kept_files<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<crate::private_games::KeptFiles>, Error> {
    blocking(move || Ok(app.state::<Core>().private.kept_files())).await
}

/// Remove what [`kept_files`] lists for `gameId`: `{leftFiles}`. The player's own files stay. `GameRunning` while the
/// game still runs.
#[tauri::command]
pub(crate) async fn remove_kept_files<R: Runtime>(
    app: AppHandle<R>,
    game_id: String,
) -> Result<tauri_plugin_ludix::events::ClearedChannelDto, Error> {
    blocking(move || crate::private_games::remove_kept_files(&app, &game_id)).await
}
