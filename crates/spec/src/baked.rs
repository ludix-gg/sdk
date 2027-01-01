//! The baked build config (`launcher.config.json`, compiled in with `include_str!`) and what of it
//! page script may see. Pure: no Tauri APIs.
//!
//! The file is the build's resolved `config.json` (see `spec/config.schema.json`): `template`,
//! `values` and `system`, plus a top-level `launchOptions` array the build script resolves from
//! the customer's values, and a `gameLaunchOptions` map (game id → launch options) for templates
//! with per-game options. See [`BakedConfig::launch_options_for`].

use crate::args;
use crate::settings::{self, Target};
use ludix_core::system::Family;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use url::Url;

/// Most launch options a customer may define (template.schema.json).
pub const MAX_LAUNCH_OPTIONS: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BakedConfig {
    #[serde(default)]
    pub template: Option<TemplateRef>,
    pub system: System,
    #[serde(default = "empty_object")]
    pub values: serde_json::Value,
    /// Launch options of the first game (single-game templates).
    #[serde(default)]
    pub launch_options: Vec<LaunchOption>,
    /// Game id → launch options (per-game templates). Not together with a non-empty `launchOptions`.
    #[serde(default)]
    pub game_launch_options: BTreeMap<String, Vec<LaunchOption>>,
    /// The native start-up splash (Windows), written by the template's build script. Absent: none.
    #[serde(default)]
    pub splash: Option<SplashSettings>,
    /// The games added while the launcher runs ([`BakedConfig::with_card`]), by id. Never in the file.
    #[serde(skip)]
    pub cards: BTreeMap<String, crate::card::CardGame>,
}

/// How the native splash looks (`splash` in the baked config). The picture itself is not here: `ldx launcher build`
/// writes it to `src-tauri/splash.png` from `image`, and the launcher embeds that file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplashSettings {
    /// The splash picture, relative to the template folder (png, jpeg or webp). Absent: no splash.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub style: SplashStyle,
    /// `#rrggbb` behind the picture (`window` style only).
    #[serde(default)]
    pub background: Option<String>,
    /// The shortest time the splash shows, counted from the launcher's start, in ms.
    #[serde(default)]
    pub min_ms: u64,
    /// Corner radius of the `window` style, in logical pixels: 8 matches a rounded (undecorated, shadowed) launcher
    /// window, as Windows 11 rounds it; 0: square. Not applied on Windows 10, which rounds neither.
    #[serde(default)]
    pub radius: u32,
}

/// `floating`: only the picture, see-through where it is. `window`: a window the size of the launcher, filled with
/// `background`, the picture centred.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplashStyle {
    #[default]
    Window,
    Floating,
}

impl SplashSettings {
    /// `background` as RGB, when it is a valid `#rrggbb`.
    pub fn background_rgb(&self) -> Option<[u8; 3]> {
        let h = self.background.as_deref()?.strip_prefix('#')?;
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some([byte(0)?, byte(2)?, byte(4)?])
    }
}

fn empty_object() -> serde_json::Value {
    serde_json::Value::Object(Default::default())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateRef {
    pub id: String,
    pub version: String,
}

/// The "Powered by Ludix" link when the baked config has no `system.site`.
pub const DEFAULT_SITE: &str = "https://ludix.gg";

/// System fields the console fills in; never shown to page script as a whole.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct System {
    pub cdn: Url,
    /// The Ludix marketing site the page's "Powered by Ludix" links to; [`DEFAULT_SITE`] when absent. Baked per
    /// environment (a staging build links to the staging site).
    #[serde(default)]
    pub site: Option<Url>,
    /// The Ludix API base the launcher's `/play/v1` calls go to (invites, private channels). Baked per environment;
    /// absent in launchers built before private channels. https, unless the host is loopback ([`api_url_issue`]).
    #[serde(default)]
    pub api: Option<Url>,
    pub games: Vec<SystemGame>,
    pub launcher: SystemLauncher,
    /// Minisign public key of the launcher's self-updates.
    #[serde(default)]
    pub updater_pubkey: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemGame {
    pub id: String,
    pub project: String,
    pub public_key: String,
    pub channel: String,
    /// Game executable, relative to the install dir.
    pub exe: String,
    /// Default install dir (relative to the launcher exe folder, absolute, or `{appData}`/`{localData}`).
    pub install_dir: String,
    /// Fixed argv elements, before the launch-option args; may hold `{setting}` placeholders.
    #[serde(default)]
    pub args: Vec<String>,
    /// Key under `HKCU\Software` that the game's registry settings targets write to.
    #[serde(default)]
    pub registry_key: Option<String>,
    /// Channel values the game's fixed args can use as `{channel.<key>}`. The value of each comes from the
    /// server per channel; `default` is used when the channel has none (or an invalid one, or none is known yet).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_vars: Vec<LaunchVar>,
    /// What differs per system (`windows`, `macos`, `linux`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub systems: BTreeMap<Family, SystemStart>,
    /// Left out, the best build for this computer is installed. `"windows"`, the only other choice, installs the
    /// Windows build on every system, as in the Ludix plugin's config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
}

/// Start settings of a game on one system. What is left out comes from [`SystemGame`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SystemStart {
    /// On a Mac this may be an `.app`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_dir: Option<String>,
}

/// A channel value a game's fixed args can use: `{channel.<key>}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchVar {
    pub key: String,
    /// At most 200 characters, no control characters; `""` drops an arg that is just the placeholder.
    pub default: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemLauncher {
    pub project: String,
    pub channel: String,
}

/// One customer-defined launch option (`#/$defs/launchOption` in template.schema.json).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum LaunchOption {
    Checkbox {
        id: String,
        label: String,
        args_on: Vec<String>,
        /// Args when not ticked.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args_off: Vec<String>,
        default: bool,
        /// The setting's value when ticked / not ticked (both or neither; default `1`/`0`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_on: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_off: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
    },
    Select {
        id: String,
        label: String,
        choices: Vec<SelectChoice>,
        default: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
    },
    Text {
        id: String,
        label: String,
        /// Exactly one element contains `{value}` (once); the player's value replaces it.
        arg_template: Vec<String>,
        /// Full match: compiled as `^(?:<pattern>)$`.
        pattern: String,
        /// In characters (Unicode scalar values).
        max_length: usize,
        default: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
    },
}

impl LaunchOption {
    pub fn id(&self) -> &str {
        match self {
            LaunchOption::Checkbox { id, .. }
            | LaunchOption::Select { id, .. }
            | LaunchOption::Text { id, .. } => id,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            LaunchOption::Checkbox { label, .. }
            | LaunchOption::Select { label, .. }
            | LaunchOption::Text { label, .. } => label,
        }
    }

    /// Where the core also writes this option's value before launch.
    pub fn target(&self) -> Option<&Target> {
        match self {
            LaunchOption::Checkbox { target, .. }
            | LaunchOption::Select { target, .. }
            | LaunchOption::Text { target, .. } => target.as_ref(),
        }
    }

    fn target_mut(&mut self) -> &mut Option<Target> {
        match self {
            LaunchOption::Checkbox { target, .. }
            | LaunchOption::Select { target, .. }
            | LaunchOption::Text { target, .. } => target,
        }
    }

    /// This option as page script sees it: without its target.
    pub fn without_target(&self) -> LaunchOption {
        let mut o = self.clone();
        *o.target_mut() = None;
        o
    }

    /// Whether any choice adds arguments of its own.
    fn has_args(&self) -> bool {
        match self {
            LaunchOption::Checkbox {
                args_on, args_off, ..
            } => !(args_on.is_empty() && args_off.is_empty()),
            LaunchOption::Select { choices, .. } => choices.iter().any(|c| !c.args.is_empty()),
            LaunchOption::Text { arg_template, .. } => !arg_template.is_empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectChoice {
    pub id: String,
    pub label: String,
    pub args: Vec<String>,
    /// The setting's value for this choice (default: the id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// What `config()` returns to page script: branding values, launch-option definitions, game ids
/// and the launcher version. Never the project public keys or the updater key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicConfig {
    pub template: Option<TemplateRef>,
    pub values: serde_json::Value,
    pub launch_options: Vec<LaunchOption>,
    /// Game id → launch options, only for games that have per-game options.
    pub game_launch_options: BTreeMap<String, Vec<LaunchOption>>,
    pub games: Vec<PublicGame>,
    pub launcher_version: String,
    /// The baked CDN URL without a trailing slash (the page checks news images against it).
    pub cdn: String,
    /// The Ludix site "Powered by Ludix" links to, without a trailing slash ([`DEFAULT_SITE`] when not baked).
    pub site: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicGame {
    pub id: String,
    /// Only invited players see it (a game added from a card); left out for a built-in game.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// The page of blocks as seen with this game chosen, when its card has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<serde_json::Value>,
}

/// `url` without its query, fragment or trailing slash.
fn bare(url: &Url) -> String {
    let mut u = url.clone();
    u.set_query(None);
    u.set_fragment(None);
    u.as_str().trim_end_matches('/').to_string()
}

/// The baked config is unusable; the launcher refuses to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecError(pub String);

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid launcher.config.json: {}", self.0)
    }
}

impl std::error::Error for SpecError {}

/// One problem in a baked config, for build-time checks (`ludix-config-check`). `path` is a JSON
/// pointer into `launcher.config.json` (empty for the whole file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecIssue {
    pub path: String,
    pub message: String,
}

impl fmt::Display for SpecIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "/"
        } else {
            &self.path
        };
        write!(f, "{path}: {}", self.message)
    }
}

/// Why `url` can't be the API base device credentials are sent to, or `None` when it can: https with a host and no
/// user info, or http only on a loopback host (`localhost`, `127.0.0.1`, `[::1]`, for local development).
pub fn api_url_issue(url: &Url) -> Option<&'static str> {
    use url::Host;
    if url.cannot_be_a_base() || url.host_str().is_none_or(str::is_empty) {
        return Some("must be an https URL with a host");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Some("must not hold a user name or password");
    }
    let loopback = match url.host() {
        Some(Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
        Some(Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
        None => false,
    };
    match url.scheme() {
        "https" => None,
        "http" if loopback => None,
        _ => Some("must be https (http only on localhost)"),
    }
}

/// Template value key of the server-status endpoint (`server_status`), by convention like `links`.
pub const STATUS_URL_KEY: &str = "statusUrl";

/// Template value key of the `perGame` option (game id → that game's values); the template schema allows no other.
const GAMES_KEY: &str = "games";

/// The [`STATUS_URL_KEY`] of a set of values (the launcher's or one game's), if one is set.
fn status_url_in(values: &serde_json::Value) -> Option<Url> {
    match values.get(STATUS_URL_KEY) {
        Some(serde_json::Value::String(s)) if !s.is_empty() => crate::web::web_url(s).ok(),
        _ => None,
    }
}

/// Why the [`STATUS_URL_KEY`] of a set of values is refused; `None` when it is fine, empty or absent.
fn status_url_issue(values: &serde_json::Value) -> Option<String> {
    match values.get(STATUS_URL_KEY) {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) if s.is_empty() => None,
        Some(serde_json::Value::String(s)) => crate::web::web_url(s).err(),
        Some(_) => Some("statusUrl is not a string".into()),
    }
}

impl BakedConfig {
    /// Parse and validate the baked config. Every launch option is checked as `play` will use
    /// it (patterns compile, defaults resolve), so a bad config fails at startup, not on Play.
    pub fn parse(text: &str) -> Result<BakedConfig, SpecError> {
        Self::check(text).map_err(|issues| SpecError(issues[0].message.clone()))
    }

    /// [`parse`](Self::parse), returning every problem found (never an empty list) with where it is.
    /// What the build runs on the generated config, so a launcher the core would refuse never ships.
    pub fn check(text: &str) -> Result<BakedConfig, Vec<SpecIssue>> {
        let baked: BakedConfig = serde_json::from_str(text).map_err(|e| {
            vec![SpecIssue {
                path: String::new(),
                message: e.to_string(),
            }]
        })?;
        let issues = baked.issues();
        if issues.is_empty() {
            Ok(baked)
        } else {
            Err(issues)
        }
    }

    pub(crate) fn issues(&self) -> Vec<SpecIssue> {
        let mut out = Vec::new();
        let mut err = |path: String, message: String| out.push(SpecIssue { path, message });
        if self.system.games.is_empty() {
            err("/system/games".into(), "system.games is empty".into());
        }
        let mut ids = BTreeSet::new();
        for (i, g) in self.system.games.iter().enumerate() {
            if !ids.insert(g.id.as_str()) {
                err(
                    format!("/system/games/{i}/id"),
                    format!("duplicate game id {:?}", g.id),
                );
            }
        }
        if !self.values.is_object() {
            err("/values".into(), "values is not an object".into());
        }
        if let Some(m) = status_url_issue(&self.values) {
            err(format!("/values/{STATUS_URL_KEY}"), m);
        }
        if let Some(games) = self.values.get(GAMES_KEY).and_then(|g| g.as_object()) {
            for (id, game) in games {
                if let Some(m) = status_url_issue(game) {
                    let id = pointer_escape(id);
                    err(format!("/values/{GAMES_KEY}/{id}/{STATUS_URL_KEY}"), m);
                }
            }
        }
        let cdn = &self.system.cdn;
        if !matches!(cdn.scheme(), "http" | "https")
            || cdn.host_str().is_none_or(str::is_empty)
            || cdn.cannot_be_a_base()
        {
            err(
                "/system/cdn".into(),
                format!("system.cdn {cdn} must be an http(s) URL with a host"),
            );
        }
        if let Some(site) = &self.system.site {
            if !matches!(site.scheme(), "http" | "https")
                || site.host_str().is_none_or(str::is_empty)
                || site.cannot_be_a_base()
            {
                err(
                    "/system/site".into(),
                    format!("system.site {site} must be an http(s) URL with a host"),
                );
            }
        }
        if let Some(api) = &self.system.api {
            if let Some(m) = api_url_issue(api) {
                err("/system/api".into(), format!("system.api {api} {m}"));
            }
        }
        let project = &self.system.launcher.project;
        if !plain_segment(project) {
            err(
                "/system/launcher/project".into(),
                format!("system.launcher.project {project:?} must match ^[A-Za-z0-9_-]+$"),
            );
        }
        // A game's project and channel name its content files on the CDN (news, welcome, notes).
        for (i, g) in self.system.games.iter().enumerate() {
            if !plain_segment(&g.project) {
                err(
                    format!("/system/games/{i}/project"),
                    format!("project {:?} must match ^[A-Za-z0-9_-]+$", g.project),
                );
            }
            if !plain_segment(&g.channel) {
                err(
                    format!("/system/games/{i}/channel"),
                    format!("channel {:?} must match ^[A-Za-z0-9_-]+$", g.channel),
                );
            }
        }
        check_options(&mut err, "/launchOptions", &self.launch_options);
        if !self.launch_options.is_empty() && !self.game_launch_options.is_empty() {
            err(
                "/gameLaunchOptions".into(),
                "launchOptions and gameLaunchOptions cannot both be set".into(),
            );
        }
        for (id, opts) in &self.game_launch_options {
            let path = format!("/gameLaunchOptions/{}", pointer_escape(id));
            if !self.system.games.iter().any(|g| &g.id == id) {
                err(
                    path.clone(),
                    format!("{id:?} is not a game of system.games"),
                );
            }
            check_options(&mut err, &path, opts);
        }
        // Fixed args, registry keys and the settings rules that need the game.
        for (i, g) in self.system.games.iter().enumerate() {
            let opts_path = if self.game_launch_options.contains_key(&g.id) {
                format!("/gameLaunchOptions/{}", pointer_escape(&g.id))
            } else {
                "/launchOptions".to_string()
            };
            let (on_game, on_opts) = settings::game_issues(g, self.launch_options_for(&g.id));
            for (p, m) in on_game {
                err(format!("/system/games/{i}{p}"), m);
            }
            for (p, m) in on_opts {
                err(format!("{opts_path}{p}"), m);
            }
        }
        out
    }

    /// The config for a computer of `family`: each game with its `systems` settings applied, and without what can't
    /// work there. Outside Windows that is registry targets, and on a Mac files inside an `.app` (writing one breaks
    /// its signature). An option left with nothing to do is removed, so players don't see it.
    pub fn on(mut self, family: Option<Family>) -> BakedConfig {
        for (i, g) in self.system.games.iter_mut().enumerate() {
            let mut systems = std::mem::take(&mut g.systems);
            if let Some(own) = family.and_then(|f| systems.remove(&f)) {
                g.exe = own.exe.unwrap_or(std::mem::take(&mut g.exe));
                g.args = own.args.unwrap_or(std::mem::take(&mut g.args));
                g.install_dir = own
                    .install_dir
                    .unwrap_or(std::mem::take(&mut g.install_dir));
            }
            if family == Some(Family::Windows) {
                continue;
            }
            let opts = match self.game_launch_options.get_mut(&g.id) {
                Some(opts) => opts,
                None if i == 0 => &mut self.launch_options,
                None => continue,
            };
            let used = settings::used_settings(&g.args);
            opts.retain_mut(|o| {
                let target = o.target_mut();
                *target = target.take().filter(|t| match t.file() {
                    None => false,
                    Some(f) => family != Some(Family::Mac) || !in_app(f),
                });
                target.is_some() || o.has_args() || used.iter().any(|id| id == o.id())
            });
        }
        self
    }

    /// The launch options of a game: its `gameLaunchOptions` entry, else `launchOptions` for the
    /// first game, else none.
    pub fn launch_options_for(&self, game_id: &str) -> &[LaunchOption] {
        if let Some(opts) = self.game_launch_options.get(game_id) {
            return opts;
        }
        if self.system.games.first().is_some_and(|g| g.id == game_id) {
            return &self.launch_options;
        }
        &[]
    }

    /// The server-status endpoint (`values.statusUrl`), if one is set. Checked by [`parse`](Self::parse).
    pub fn status_url(&self) -> Option<Url> {
        status_url_in(&self.values)
    }

    /// A game's own server-status endpoint (`values.games[<id>].statusUrl`, a template with per-game options).
    /// `None` when that game has none, even if the launcher has one, and for an unknown game id.
    pub fn game_status_url(&self, game_id: &str) -> Option<Url> {
        self.system.games.iter().find(|g| g.id == game_id)?;
        status_url_in(self.values.get(GAMES_KEY)?.get(game_id)?)
    }

    /// `{cdn}/p/{launcher.project}/{file}`, keeping any path prefix of the CDN (query and fragment
    /// dropped); built like `tauri_plugin_ludix::launcher::endpoint`. The project is checked by
    /// [`parse`](Self::parse), and `file` is a plain file name.
    pub fn content_url(&self, file: &str) -> Url {
        self.cdn_url(&["p", self.system.launcher.project.as_str(), file])
    }

    /// `{cdn}/p/{game.project}/{file}`: a game's own content file (news, welcome). `None` for an
    /// unknown game id.
    pub fn game_content_url(&self, game_id: &str, file: &str) -> Option<Url> {
        let g = self.system.games.iter().find(|g| g.id == game_id)?;
        Some(self.cdn_url(&["p", g.project.as_str(), file]))
    }

    /// `{cdn}/p/{game.project}/notes/{game.channel}.json`: the release notes of a game's channel.
    /// `None` for an unknown game id.
    pub fn notes_url(&self, game_id: &str) -> Option<Url> {
        let g = self.system.games.iter().find(|g| g.id == game_id)?;
        let file = format!("{}.json", g.channel);
        Some(self.cdn_url(&["p", g.project.as_str(), "notes", file.as_str()]))
    }

    /// The baked CDN (query and fragment dropped) with `segments` appended (each percent-encoded).
    fn cdn_url(&self, segments: &[&str]) -> Url {
        let mut url = self.system.cdn.clone();
        url.set_query(None);
        url.set_fragment(None);
        url.path_segments_mut()
            .expect("the baked cdn is an http(s) URL, so it can be a base")
            .pop_if_empty()
            .extend(segments);
        url
    }

    /// `(project, channel)` of a game, `None` for an unknown id.
    pub fn game_channel(&self, game_id: &str) -> Option<(&str, &str)> {
        let g = self.system.games.iter().find(|g| g.id == game_id)?;
        Some((g.project.as_str(), g.channel.as_str()))
    }

    /// Id of the first game (the default of `play` and the notes commands).
    pub fn first_game_id(&self) -> &str {
        &self.system.games[0].id
    }

    pub fn game_ids(&self) -> Vec<&str> {
        self.system.games.iter().map(|g| g.id.as_str()).collect()
    }

    pub fn public_config(&self, launcher_version: &str) -> PublicConfig {
        PublicConfig {
            template: self.template.clone(),
            values: self.values.clone(),
            launch_options: public_options(&self.launch_options),
            game_launch_options: self
                .game_launch_options
                .iter()
                .map(|(id, opts)| (id.clone(), public_options(opts)))
                .collect(),
            games: self
                .system
                .games
                .iter()
                .map(|g| {
                    let card = self.cards.get(&g.id);
                    PublicGame {
                        id: g.id.clone(),
                        private: card.is_some(),
                        page: card.and_then(|c| c.page.clone()),
                    }
                })
                .collect(),
            launcher_version: launcher_version.to_string(),
            cdn: bare(&self.system.cdn),
            site: self
                .system
                .site
                .as_ref()
                .map_or_else(|| DEFAULT_SITE.to_string(), bare),
        }
    }
}

/// Whether the file at `path` is inside a Mac app.
fn in_app(path: &str) -> bool {
    path.to_lowercase()
        .rsplit('/')
        .skip(1)
        .any(|d| d.ends_with(".app"))
}

/// Launch options without their targets (page script can't see or choose them).
fn public_options(opts: &[LaunchOption]) -> Vec<LaunchOption> {
    opts.iter().map(LaunchOption::without_target).collect()
}

/// A plain path segment: `^[A-Za-z0-9_-]+$`.
fn plain_segment(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `s` as one JSON-pointer token.
fn pointer_escape(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

/// Count, unique ids and definitions of one launch-option list at `path`.
fn check_options(err: &mut impl FnMut(String, String), path: &str, opts: &[LaunchOption]) {
    if opts.len() > MAX_LAUNCH_OPTIONS {
        err(
            path.to_string(),
            format!(
                "{} launch options (at most {MAX_LAUNCH_OPTIONS})",
                opts.len()
            ),
        );
    }
    let mut ids = BTreeSet::new();
    for (i, opt) in opts.iter().enumerate() {
        if !ids.insert(opt.id()) {
            err(
                format!("{path}/{i}/id"),
                format!("duplicate launch option id {:?}", opt.id()),
            );
        }
        if let Err(e) = args::check_definition(opt) {
            err(
                format!("{path}/{i}"),
                format!("launch option {:?}: {e}", opt.id()),
            );
        }
        for (p, m) in settings::option_issues(opt) {
            err(format!("{path}/{i}{p}"), m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config(cdn: &str, project: &str) -> String {
        json!({
            "system": {
                "cdn": cdn,
                "games": [{
                    "id": "main", "project": "prj_main", "publicKey": "k",
                    "channel": "live", "exe": "g.exe", "installDir": "game"
                }],
                "launcher": { "project": project, "channel": "live" }
            }
        })
        .to_string()
    }

    /// A game with its own settings on Mac and Linux, and one option per kind of target.
    fn several_systems() -> serde_json::Value {
        let check = |id: &str, args: &[&str], target: serde_json::Value| json!({"id": id, "label": id, "kind": "checkbox", "argsOn": args, "default": false, "target": target});
        let ini =
            |file: &str, key: &str| json!({"kind": "ini", "file": file, "section": "", "key": key});
        let mut v: serde_json::Value =
            serde_json::from_str(&config("https://cdn.x", "prj_l")).unwrap();
        let game = &mut v["system"]["games"][0];
        game["registryKey"] = json!("Studio\\Game");
        game["args"] = json!(["-lang={lang}"]);
        game["systems"] = json!({
            "macos": { "exe": "Game.app" },
            "linux": { "exe": "game.x86_64", "args": ["-vulkan"], "installDir": "{localData}/game" }
        });
        v["launchOptions"] = json!([
            check("reg", &[], json!({"kind": "registry", "name": "Reg"})),
            check("both", &["-b"], json!({"kind": "registry", "name": "Both"})),
            check("lang", &[], json!({"kind": "registry", "name": "Lang"})),
            check("file", &[], ini("game.ini", "A")),
            check("app", &[], ini("Game.app/Contents/game.ini", "A")),
        ]);
        v
    }

    #[test]
    fn a_system_gets_its_own_settings_and_only_options_that_work_there() {
        let baked = BakedConfig::parse(&several_systems().to_string()).unwrap();
        let on = |family| {
            let b = baked.clone().on(Some(family));
            let g = &b.system.games[0];
            let ids: Vec<_> = b
                .launch_options
                .iter()
                .map(|o| format!("{}{}", o.id(), if o.target().is_some() { "+" } else { "" }))
                .collect();
            let start = [&g.exe, &g.args.join(" "), &g.install_dir].map(String::clone);
            (start, ids.join(" "))
        };
        let is = |exe: &str, args: &str, dir: &str, ids: &str| {
            ([exe, args, dir].map(String::from), ids.to_string())
        };
        assert_eq!(
            on(Family::Windows),
            is(
                "g.exe",
                "-lang={lang}",
                "game",
                "reg+ both+ lang+ file+ app+"
            )
        );
        assert_eq!(
            on(Family::Mac),
            is("Game.app", "-lang={lang}", "game", "both lang file+")
        );
        assert_eq!(
            on(Family::Linux),
            is(
                "game.x86_64",
                "-vulkan",
                "{localData}/game",
                "both file+ app+"
            )
        );
    }

    #[test]
    fn a_games_own_options_do_not_fall_back_when_none_is_left() {
        let mut v = several_systems();
        let reg = v["launchOptions"][0].clone();
        v["launchOptions"] = json!([]);
        v["system"]["games"][0]["args"] = json!([]);
        v["gameLaunchOptions"] = json!({ "main": [reg] });
        let b = BakedConfig::parse(&v.to_string()).unwrap();
        assert!(b
            .on(Some(Family::Linux))
            .launch_options_for("main")
            .is_empty());
    }

    #[test]
    fn a_game_can_only_ask_for_the_windows_build() {
        let with = |system: serde_json::Value| {
            let mut v: serde_json::Value =
                serde_json::from_str(&config("https://cdn.x", "prj_l")).unwrap();
            v["system"]["games"][0]["system"] = system;
            BakedConfig::check(&v.to_string())
        };
        let baked = with(json!("windows")).unwrap();
        assert_eq!(baked.system.games[0].system.as_deref(), Some("windows"));
        for other in ["linux", "macos", ""] {
            let issues = with(json!(other)).unwrap_err();
            assert_eq!(issues[0].path, "/system/games/0/system", "{other:?}");
        }
        let without = BakedConfig::check(&config("https://cdn.x", "prj_l")).unwrap();
        let game = serde_json::to_value(&without.system.games[0]).unwrap();
        assert_eq!(game.get("system"), None);
    }

    #[test]
    fn a_systems_args_are_checked_like_the_games() {
        let mut v = several_systems();
        v["system"]["games"][0]["systems"]["linux"]["args"] = json!(["ok", "{nope}"]);
        let issues = BakedConfig::check(&v.to_string()).unwrap_err();
        assert_eq!(issues[0].path, "/system/games/0/systems/linux/args/1");
        v["system"]["games"][0]["systems"] = json!({ "mac": {} });
        assert!(BakedConfig::parse(&v.to_string()).is_err());
    }

    #[test]
    fn splash_is_optional_and_parses() {
        let b = BakedConfig::parse(&config("https://cdn.x", "prj_l")).unwrap();
        assert_eq!(b.splash, None);
        let mut v: serde_json::Value =
            serde_json::from_str(&config("https://cdn.x", "prj_l")).unwrap();
        v["splash"] = json!({"image": "src/generated/assets/splashImage.png", "style": "floating",
            "background": "#11131C", "minMs": 2000});
        let s = BakedConfig::parse(&v.to_string()).unwrap().splash.unwrap();
        assert_eq!(
            s.image.as_deref(),
            Some("src/generated/assets/splashImage.png")
        );
        assert_eq!(s.style, SplashStyle::Floating);
        assert_eq!(s.min_ms, 2000);
        assert_eq!(s.background_rgb(), Some([0x11, 0x13, 0x1c]));
        v["splash"] = json!({});
        let s = BakedConfig::parse(&v.to_string()).unwrap().splash.unwrap();
        assert_eq!(
            (s.image.clone(), s.style, s.min_ms, s.background_rgb()),
            (None, SplashStyle::Window, 0, None)
        );
        for bad in ["11131c", "#11131", "#11131g", "#11131cc"] {
            let s = SplashSettings {
                image: None,
                style: SplashStyle::Window,
                background: Some(bad.into()),
                min_ms: 0,
                radius: 0,
            };
            assert_eq!(s.background_rgb(), None, "{bad}");
        }
    }

    #[test]
    fn system_site_is_optional() {
        let b = BakedConfig::parse(&config("https://cdn.x", "prj_l")).unwrap();
        assert_eq!(b.system.site, None);
        let mut v: serde_json::Value =
            serde_json::from_str(&config("https://cdn.x", "prj_l")).unwrap();
        v["system"]["site"] = json!("https://ludix.dev.example");
        let b = BakedConfig::parse(&v.to_string()).unwrap();
        assert_eq!(
            b.system.site.unwrap().as_str(),
            "https://ludix.dev.example/"
        );
    }

    fn two_games(extra: serde_json::Value) -> serde_json::Value {
        let mut v = json!({
            "system": {
                "cdn": "https://cdn.ludix.gg",
                "games": [
                    { "id": "aurora", "project": "prj_a", "publicKey": "k", "channel": "live", "exe": "a.exe", "installDir": "a" },
                    { "id": "vega", "project": "prj_v", "publicKey": "k", "channel": "beta", "exe": "v.exe", "installDir": "v" }
                ],
                "launcher": { "project": "prj_a", "channel": "live" }
            }
        });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    fn checkbox(id: &str) -> serde_json::Value {
        json!({ "id": id, "label": "L", "kind": "checkbox", "argsOn": ["-x"], "default": false })
    }

    #[test]
    fn launch_options_per_game() {
        let b = BakedConfig::parse(
            &two_games(json!({ "gameLaunchOptions": { "vega": [checkbox("windowed")] } }))
                .to_string(),
        )
        .unwrap();
        assert!(b.launch_options_for("aurora").is_empty());
        assert_eq!(b.launch_options_for("vega")[0].id(), "windowed");
        assert!(b.launch_options_for("nope").is_empty());
        let v = serde_json::to_value(b.public_config("1")).unwrap();
        assert_eq!(v["gameLaunchOptions"]["vega"][0]["id"], "windowed");
        assert_eq!(v["launchOptions"], json!([]));

        // Single-game shape: the first game, unchanged.
        let b =
            BakedConfig::parse(&two_games(json!({ "launchOptions": [checkbox("w")] })).to_string())
                .unwrap();
        assert_eq!(b.launch_options_for("aurora")[0].id(), "w");
        assert!(b.launch_options_for("vega").is_empty());
    }

    #[test]
    fn status_url_top_level_and_per_game() {
        let b = BakedConfig::parse(
            &two_games(json!({ "values": {
                "statusUrl": "https://status.example.com/all",
                "games": { "vega": { "statusUrl": "https://status.example.com/vega" }, "aurora": { "statusUrl": "" } }
            } }))
            .to_string(),
        )
        .unwrap();
        let game = |id: &str| b.game_status_url(id).map(|u| u.to_string());
        assert_eq!(
            b.status_url().unwrap().as_str(),
            "https://status.example.com/all"
        );
        assert_eq!(game("vega").unwrap(), "https://status.example.com/vega");
        // Never another address: not the launcher's for a game without its own, nor for an unknown game.
        assert_eq!(game("aurora"), None);
        assert_eq!(game("nope"), None);

        // Only the games have one (Realms), or nobody has.
        let b = BakedConfig::parse(
            &two_games(json!({ "values": { "games": {
                "vega": { "statusUrl": "https://status.example.com/vega" }, "aurora": { "statusUrl": null }
            } } }))
            .to_string(),
        )
        .unwrap();
        assert_eq!(b.status_url(), None);
        assert_eq!(b.game_status_url("aurora"), None);
        assert!(b.game_status_url("vega").is_some());
        let b = BakedConfig::parse(&two_games(json!({ "values": {} })).to_string()).unwrap();
        assert_eq!(b.status_url(), None);
        assert_eq!(b.game_status_url("vega"), None);
    }

    #[test]
    fn a_games_status_url_is_checked_like_the_top_level_one() {
        for bad in [
            json!("file:///C:/x"),
            json!("javascript:1"),
            json!("status.example.com"),
            json!(7),
        ] {
            let paths = |values: serde_json::Value| {
                BakedConfig::check(&two_games(json!({ "values": values })).to_string())
                    .unwrap_err()
                    .into_iter()
                    .map(|i| i.path)
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                paths(json!({ "statusUrl": bad.clone() })),
                ["/values/statusUrl"],
                "{bad}"
            );
            assert_eq!(
                paths(json!({ "games": { "aurora": {}, "vega": { "statusUrl": bad.clone() } } })),
                ["/values/games/vega/statusUrl"],
                "{bad}"
            );
        }
    }

    #[test]
    fn game_launch_options_are_checked() {
        let issues = |extra: serde_json::Value| {
            BakedConfig::check(&two_games(extra).to_string())
                .unwrap_err()
                .into_iter()
                .map(|i| i.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            issues(json!({ "gameLaunchOptions": { "ghost": [checkbox("a")] } })),
            ["/gameLaunchOptions/ghost"]
        );
        assert_eq!(
            issues(json!({ "gameLaunchOptions": { "vega": [checkbox("a"), checkbox("a")] } })),
            ["/gameLaunchOptions/vega/1/id"]
        );
        let eleven: Vec<_> = (0..11).map(|i| checkbox(&format!("o{i}"))).collect();
        assert_eq!(
            issues(json!({ "gameLaunchOptions": { "vega": eleven } })),
            ["/gameLaunchOptions/vega"]
        );
        assert_eq!(
            issues(
                json!({ "launchOptions": [checkbox("a")], "gameLaunchOptions": { "vega": [checkbox("b")] } })
            ),
            ["/gameLaunchOptions"]
        );
    }

    #[test]
    fn game_args_and_targets_are_checked_per_game() {
        let mut cfg = two_games(json!({ "gameLaunchOptions": {
            "aurora": [checkbox("a")],
            "vega": [{ "id": "r", "label": "R", "kind": "checkbox", "argsOn": [], "default": false,
                       "target": { "kind": "registry", "name": "R" } }]
        }}));
        cfg["system"]["games"][0]["args"] = json!(["connect", "{a}", "{r}"]);
        cfg["system"]["games"][1]["registryKey"] = json!(r"Microsoft\X");
        let issues: Vec<_> = BakedConfig::check(&cfg.to_string())
            .unwrap_err()
            .into_iter()
            .map(|i| (i.path, i.message))
            .collect();
        assert_eq!(
            issues,
            [
                (
                    "/system/games/0/args/2".to_string(),
                    "unknown setting \"r\"".to_string()
                ),
                (
                    "/system/games/1/registryKey".to_string(),
                    "\"Microsoft\" is reserved for Windows or Ludix".to_string()
                ),
            ]
        );
        cfg["system"]["games"][1]["registryKey"] = json!(r"Studio\Vega");
        cfg["system"]["games"][0]["args"] = json!(["connect", "{a}"]);
        // (The plugin side, fixed args allowing extra args, is `ludix-launcher`'s `PluginConfig` test.)
        assert!(BakedConfig::check(&cfg.to_string()).is_ok());
    }

    #[test]
    fn channel_values_are_checked_per_game() {
        let mut cfg = two_games(json!({}));
        cfg["system"]["games"][0]["args"] = json!(["--server={channel.server}", "{channel.realm}"]);
        cfg["system"]["games"][0]["launchVars"] = json!([
            { "key": "server", "default": "live.example.com" },
            { "key": "server", "default": "" }
        ]);
        let issues: Vec<_> = BakedConfig::check(&cfg.to_string())
            .unwrap_err()
            .into_iter()
            .map(|i| (i.path, i.message))
            .collect();
        assert_eq!(
            issues,
            [
                (
                    "/system/games/0/args/1".to_string(),
                    "unknown channel value \"realm\"".to_string()
                ),
                (
                    "/system/games/0/launchVars/1/key".to_string(),
                    "duplicate key".to_string()
                ),
            ]
        );
        cfg["system"]["games"][0]["launchVars"][1]["key"] = json!("realm");
        let baked = BakedConfig::check(&cfg.to_string()).unwrap();
        assert_eq!(baked.system.games[0].launch_vars[1].key, "realm");
        // A game without launchVars reads as none.
        assert!(baked.system.games[1].launch_vars.is_empty());
    }

    #[test]
    fn public_config_has_no_targets() {
        let target = json!({ "kind": "json", "file": "s.json", "pointer": "/a" });
        let cfg = two_games(json!({ "launchOptions": [
            { "id": "a", "label": "A", "kind": "checkbox", "argsOn": [], "default": false, "target": target }
        ]}));
        let baked = BakedConfig::check(&cfg.to_string()).unwrap();
        assert!(baked.launch_options[0].target().is_some());
        let public = serde_json::to_value(baked.public_config("1.0.0")).unwrap();
        assert_eq!(public["launchOptions"][0].get("target"), None);
        assert!(!public.to_string().contains("s.json"));
    }

    #[test]
    fn game_projects_and_channels_are_plain_segments() {
        let mut v = two_games(json!({}));
        v["system"]["games"][1]["project"] = json!("../x");
        v["system"]["games"][0]["channel"] = json!("a/b");
        let paths: Vec<_> = BakedConfig::check(&v.to_string())
            .unwrap_err()
            .into_iter()
            .map(|i| i.path)
            .collect();
        assert_eq!(
            paths,
            ["/system/games/0/channel", "/system/games/1/project"]
        );
    }

    #[test]
    fn game_content_url_uses_the_game_project() {
        let b = BakedConfig::parse(&two_games(json!({})).to_string()).unwrap();
        assert_eq!(
            b.game_content_url("vega", "news.json").unwrap().as_str(),
            "https://cdn.ludix.gg/p/prj_v/news.json"
        );
        assert_eq!(
            b.content_url("news.json").as_str(),
            "https://cdn.ludix.gg/p/prj_a/news.json"
        );
        assert!(b.game_content_url("nope", "news.json").is_none());
    }

    #[test]
    fn content_url_keeps_prefix() {
        for cdn in [
            "http://localhost:9000/public",
            "http://localhost:9000/public/",
        ] {
            let b = BakedConfig::parse(&config(cdn, "prj_l")).unwrap();
            assert_eq!(
                b.content_url("news.json").as_str(),
                "http://localhost:9000/public/p/prj_l/news.json"
            );
        }
        let b = BakedConfig::parse(&config("https://cdn.ludix.gg", "prj_l")).unwrap();
        assert_eq!(
            b.content_url("welcome.json").as_str(),
            "https://cdn.ludix.gg/p/prj_l/welcome.json"
        );
    }

    #[test]
    fn notes_url_uses_the_game_project_and_channel() {
        let b = BakedConfig::parse(&config("http://localhost:9000/public/?x=1", "prj_l")).unwrap();
        let (project, channel) = b.game_channel(b.first_game_id()).unwrap();
        assert_eq!(
            b.notes_url(b.first_game_id()).unwrap().as_str(),
            format!("http://localhost:9000/public/p/{project}/notes/{channel}.json")
        );
        assert!(b.notes_url("nope").is_none());
        assert!(b.game_channel("nope").is_none());
    }

    #[test]
    fn rejects_bad_cdn_and_accepts_good_ones() {
        for bad in [
            "mailto:x@y.z",
            "data:,x",
            "https://",
            "file:///c:/x",
            "ftp://h/x",
        ] {
            let r = BakedConfig::parse(&config(bad, "prj_l"));
            assert!(r.is_err(), "{bad}");
        }
        for good in ["https://cdn.ludix.gg", "http://localhost:9000/public"] {
            assert!(BakedConfig::parse(&config(good, "prj_l")).is_ok(), "{good}");
        }
    }

    #[test]
    fn public_cdn_drops_query_and_fragment() {
        let b = BakedConfig::parse(&config("https://cdn.ludix.gg/pub/?x=1#f", "prj_l")).unwrap();
        assert_eq!(b.public_config("1").cdn, "https://cdn.ludix.gg/pub");
        assert_eq!(
            b.content_url("news.json").as_str(),
            "https://cdn.ludix.gg/pub/p/prj_l/news.json"
        );
    }

    #[test]
    fn rejects_bad_launcher_project() {
        for bad in ["", "a/b", "a b", "../x", "p?x=1", "pr\u{e9}"] {
            let e = BakedConfig::parse(&config("https://cdn.ludix.gg", bad)).unwrap_err();
            assert!(e.to_string().contains("launcher.project"), "{bad:?}: {e}");
        }
        assert!(BakedConfig::parse(&config("https://cdn.ludix.gg", "prj_A-1")).is_ok());
    }

    #[test]
    fn public_config_site_defaults_to_ludix() {
        let b = BakedConfig::parse(&config("https://cdn.ludix.gg", "prj_l")).unwrap();
        assert_eq!(b.public_config("1").site, "https://ludix.gg");
        let v = serde_json::to_value(b.public_config("1")).unwrap();
        assert_eq!(v["site"], "https://ludix.gg");
    }

    fn config_with_site(site: &str) -> String {
        let mut v: serde_json::Value =
            serde_json::from_str(&config("https://cdn.ludix.gg", "prj_l")).unwrap();
        v["system"]["site"] = json!(site);
        v.to_string()
    }

    #[test]
    fn public_config_has_the_baked_site() {
        let b = BakedConfig::parse(&config_with_site("https://staging.ludix.gg/?x=1#f")).unwrap();
        assert_eq!(b.public_config("1").site, "https://staging.ludix.gg");
        let b = BakedConfig::parse(&config_with_site("http://localhost:4321/")).unwrap();
        assert_eq!(b.public_config("1").site, "http://localhost:4321");
    }

    #[test]
    fn rejects_a_site_that_is_not_http() {
        for bad in ["javascript:alert(1)", "file:///c:/x", "mailto:a@b.c"] {
            let e = BakedConfig::parse(&config_with_site(bad)).unwrap_err();
            assert!(e.to_string().contains("system.site"), "{bad:?}: {e}");
        }
    }

    fn config_with_api(api: &str) -> String {
        let mut v: serde_json::Value =
            serde_json::from_str(&config("https://cdn.ludix.gg", "prj_l")).unwrap();
        v["system"]["api"] = json!(api);
        v.to_string()
    }

    #[test]
    fn baked_api_must_be_https_outside_loopback() {
        // Optional: configs from before private channels have none.
        let b = BakedConfig::parse(&config("https://cdn.ludix.gg", "prj_l")).unwrap();
        assert_eq!(b.system.api, None);
        for good in [
            "https://api.ludix.gg",
            "https://api.ludix.gg/base/",
            "http://localhost:8000",
            "http://127.0.0.1:8000/",
            "http://[::1]:8000",
            "https://localhost",
        ] {
            let b = BakedConfig::parse(&config_with_api(good))
                .unwrap_or_else(|e| panic!("{good}: {e}"));
            assert!(b.system.api.is_some(), "{good}");
        }
        for bad in [
            "http://api.ludix.gg",
            "http://192.168.1.5:8000",
            "http://localhost.evil.com",
            "http://127.0.0.2",
            "ftp://api.ludix.gg",
            "file:///c:/x",
            "javascript:alert(1)",
            "https://user:pw@api.ludix.gg",
        ] {
            let e = BakedConfig::parse(&config_with_api(bad)).unwrap_err();
            assert!(e.to_string().contains("system.api"), "{bad:?}: {e}");
        }
        let issues = BakedConfig::check(&config_with_api("http://api.ludix.gg")).unwrap_err();
        assert_eq!(issues[0].path, "/system/api");
        // The same rule, for the launcher's /play client.
        assert!(api_url_issue(&Url::parse("https://api.ludix.gg").unwrap()).is_none());
        assert!(api_url_issue(&Url::parse("http://api.ludix.gg").unwrap()).is_some());
    }

    #[test]
    fn public_config_has_cdn() {
        let b = BakedConfig::parse(&config("http://localhost:9000/public/", "prj_l")).unwrap();
        let p = b.public_config("1.0.0");
        assert_eq!(p.cdn, "http://localhost:9000/public");
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["cdn"], "http://localhost:9000/public");
        let b = BakedConfig::parse(&config("https://cdn.ludix.gg", "prj_l")).unwrap();
        assert_eq!(b.public_config("1").cdn, "https://cdn.ludix.gg");
    }
}
