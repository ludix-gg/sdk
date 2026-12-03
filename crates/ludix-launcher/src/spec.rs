//! The baked build config (`launcher.config.json`, compiled in with `include_str!`) and what of it
//! page script may see. Pure: no Tauri APIs.
//!
//! The file is the build's resolved `config.json` (see `spec/config.schema.json`): `template`,
//! `values` and `system`, plus a top-level `launchOptions` array the build script resolves from
//! the customer's values. Launch options apply to the first game only.

use crate::args;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use tauri_plugin_ludix::config::{Config, GameConfig, LaunchSpec, LauncherConfig};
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
    #[serde(default)]
    pub launch_options: Vec<LaunchOption>,
}

fn empty_object() -> serde_json::Value {
    serde_json::Value::Object(Default::default())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateRef {
    pub id: String,
    pub version: String,
}

/// System fields the console fills in; never shown to page script as a whole.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct System {
    pub cdn: Url,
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
        default: bool,
    },
    Select {
        id: String,
        label: String,
        choices: Vec<SelectChoice>,
        default: String,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectChoice {
    pub id: String,
    pub label: String,
    pub args: Vec<String>,
}

/// What `config()` returns to page script: branding values, launch-option definitions, game ids
/// and the launcher version. Never the project public keys or the updater key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicConfig {
    pub template: Option<TemplateRef>,
    pub values: serde_json::Value,
    pub launch_options: Vec<LaunchOption>,
    pub games: Vec<PublicGame>,
    pub launcher_version: String,
    /// The baked CDN URL without a trailing slash (the page checks news images against it).
    pub cdn: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicGame {
    pub id: String,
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

/// Template value key of the server-status endpoint (`server_status`), by convention like `links`.
pub const STATUS_URL_KEY: &str = "statusUrl";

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

    fn issues(&self) -> Vec<SpecIssue> {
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
        match self.values.get(STATUS_URL_KEY) {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::String(s)) if s.is_empty() => {}
            Some(serde_json::Value::String(s)) => {
                if let Err(e) = crate::web::web_url(s) {
                    err(format!("/values/{STATUS_URL_KEY}"), e);
                }
            }
            Some(_) => err(
                format!("/values/{STATUS_URL_KEY}"),
                "statusUrl is not a string".into(),
            ),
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
        let project = &self.system.launcher.project;
        if project.is_empty()
            || !project
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            err(
                "/system/launcher/project".into(),
                format!("system.launcher.project {project:?} must match ^[A-Za-z0-9_-]+$"),
            );
        }
        if self.launch_options.len() > MAX_LAUNCH_OPTIONS {
            err(
                "/launchOptions".into(),
                format!(
                    "{} launch options (at most {MAX_LAUNCH_OPTIONS})",
                    self.launch_options.len()
                ),
            );
        }
        let mut opt_ids = BTreeSet::new();
        for (i, opt) in self.launch_options.iter().enumerate() {
            if !opt_ids.insert(opt.id()) {
                err(
                    format!("/launchOptions/{i}/id"),
                    format!("duplicate launch option id {:?}", opt.id()),
                );
            }
            if let Err(e) = args::check_definition(opt) {
                err(
                    format!("/launchOptions/{i}"),
                    format!("launch option {:?}: {e}", opt.id()),
                );
            }
        }
        out
    }

    /// The server-status endpoint (`values.statusUrl`), if one is set. Checked by [`parse`](Self::parse).
    pub fn status_url(&self) -> Option<Url> {
        match self.values.get(STATUS_URL_KEY) {
            Some(serde_json::Value::String(s)) if !s.is_empty() => crate::web::web_url(s).ok(),
            _ => None,
        }
    }

    /// `{cdn}/p/{launcher.project}/{file}`, keeping any path prefix of the CDN (query and fragment
    /// dropped); built like `tauri_plugin_ludix::launcher::endpoint`. The project is checked by
    /// [`parse`](Self::parse), and `file` is a plain file name.
    pub fn content_url(&self, file: &str) -> Url {
        self.cdn_url(&["p", self.system.launcher.project.as_str(), file])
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

    /// Id of the game the launch options apply to.
    pub fn first_game_id(&self) -> &str {
        &self.system.games[0].id
    }

    pub fn game_ids(&self) -> Vec<&str> {
        self.system.games.iter().map(|g| g.id.as_str()).collect()
    }

    /// The Ludix plugin's config: every game at its system default install dir (saved player
    /// dirs are applied after startup). Only the first game accepts extra args, and only the
    /// core passes them: the app must not grant page script `ludix:allow-launch`.
    pub fn plugin_config(&self) -> Config {
        let first = self.first_game_id();
        Config {
            cdn: self.system.cdn.clone(),
            launcher: Some(LauncherConfig {
                project: self.system.launcher.project.clone(),
                channel: self.system.launcher.channel.clone(),
            }),
            games: self
                .system
                .games
                .iter()
                .map(|g| GameConfig {
                    id: g.id.clone(),
                    project: g.project.clone(),
                    public_key: g.public_key.clone(),
                    channel: g.channel.clone(),
                    install_dir: g.install_dir.clone(),
                    launch: Some(LaunchSpec {
                        exe: g.exe.clone(),
                        args: Vec::new(),
                        allow_extra_args: g.id == first,
                        cwd: None,
                    }),
                })
                .collect(),
        }
    }

    pub fn public_config(&self, launcher_version: &str) -> PublicConfig {
        PublicConfig {
            template: self.template.clone(),
            values: self.values.clone(),
            launch_options: self.launch_options.clone(),
            games: self
                .system
                .games
                .iter()
                .map(|g| PublicGame { id: g.id.clone() })
                .collect(),
            launcher_version: launcher_version.to_string(),
            cdn: {
                let mut cdn = self.system.cdn.clone();
                cdn.set_query(None);
                cdn.set_fragment(None);
                cdn.as_str().trim_end_matches('/').to_string()
            },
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
