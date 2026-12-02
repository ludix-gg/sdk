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

impl BakedConfig {
    /// Parse and validate the baked config. Every launch option is checked as `play` will use
    /// it (patterns compile, defaults resolve), so a bad config fails at startup, not on Play.
    pub fn parse(text: &str) -> Result<BakedConfig, SpecError> {
        let baked: BakedConfig =
            serde_json::from_str(text).map_err(|e| SpecError(e.to_string()))?;
        baked.validate()?;
        Ok(baked)
    }

    fn validate(&self) -> Result<(), SpecError> {
        let err = |m: String| Err(SpecError(m));
        if self.system.games.is_empty() {
            return err("system.games is empty".into());
        }
        let mut ids = BTreeSet::new();
        for g in &self.system.games {
            if !ids.insert(g.id.as_str()) {
                return err(format!("duplicate game id {:?}", g.id));
            }
        }
        if !self.values.is_object() {
            return err("values is not an object".into());
        }
        if self.launch_options.len() > MAX_LAUNCH_OPTIONS {
            return err(format!(
                "{} launch options (at most {MAX_LAUNCH_OPTIONS})",
                self.launch_options.len()
            ));
        }
        let mut opt_ids = BTreeSet::new();
        for opt in &self.launch_options {
            if !opt_ids.insert(opt.id()) {
                return err(format!("duplicate launch option id {:?}", opt.id()));
            }
            args::check_definition(opt)
                .map_err(|e| SpecError(format!("launch option {:?}: {e}", opt.id())))?;
        }
        Ok(())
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
        }
    }
}
