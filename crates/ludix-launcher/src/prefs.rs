//! Player preferences, saved as `prefs.json` in the launcher's app-data folder. Pure: no Tauri
//! APIs.
//!
//! Loading never fails: a missing or unreadable file, invalid JSON, a value of the wrong type,
//! a choice the baked launch options no longer accept, or an unknown option or game id each
//! fall back to the default for the affected key only.

use crate::args::{self, Choices};
use crate::spec::LaunchOption;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE_NAME: &str = "prefs.json";

/// Longest accepted language tag.
pub const MAX_LANGUAGE_LEN: usize = 35;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    /// Launch-option id → choice, for the first game.
    pub choices: Choices,
    /// Close the launcher once the game has started.
    pub close_on_play: bool,
    /// The player's UI language; empty means the template's default.
    pub language: String,
    /// Start the launcher with Windows.
    pub autostart: bool,
    /// Game id → install folder the player chose (absent: the system default).
    pub install_dirs: BTreeMap<String, String>,
}

/// True if `lang` is empty or a plausible language tag (`en`, `pt-BR`).
pub fn valid_language(lang: &str) -> bool {
    lang.len() <= MAX_LANGUAGE_LEN
        && lang
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Keep what is valid in `v`, per key, against the baked launch options and game ids.
pub fn sanitize(v: &Value, opts: &[LaunchOption], game_ids: &[&str]) -> Prefs {
    let mut p = Prefs::default();
    let Some(obj) = v.as_object() else {
        return p;
    };
    if let Some(choices) = obj.get("choices").and_then(Value::as_object) {
        for opt in opts {
            if let Some(c) = choices.get(opt.id()) {
                if args::option_args(opt, Some(c)).is_ok() {
                    p.choices.insert(opt.id().to_string(), c.clone());
                }
            }
        }
    }
    if let Some(b) = obj.get("closeOnPlay").and_then(Value::as_bool) {
        p.close_on_play = b;
    }
    if let Some(s) = obj.get("language").and_then(Value::as_str) {
        if valid_language(s) {
            p.language = s.to_string();
        }
    }
    if let Some(b) = obj.get("autostart").and_then(Value::as_bool) {
        p.autostart = b;
    }
    if let Some(dirs) = obj.get("installDirs").and_then(Value::as_object) {
        for (id, dir) in dirs {
            if let Some(dir) = dir.as_str().filter(|d| !d.trim().is_empty()) {
                if game_ids.contains(&id.as_str()) {
                    p.install_dirs.insert(id.clone(), dir.to_string());
                }
            }
        }
    }
    p
}

/// Read and sanitise `path`; defaults if it is missing or unreadable.
pub fn load(path: &Path, opts: &[LaunchOption], game_ids: &[&str]) -> Prefs {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Prefs::default();
    };
    let v = serde_json::from_str(&text).unwrap_or(Value::Null);
    sanitize(&v, opts, game_ids)
}

/// Write `prefs` to `path` (creating its folder), replacing the old file atomically.
pub fn save(path: &Path, prefs: &Prefs) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(prefs).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::SelectChoice;
    use serde_json::json;

    fn opts() -> Vec<LaunchOption> {
        vec![
            LaunchOption::Checkbox {
                id: "windowed".into(),
                label: "Windowed".into(),
                args_on: vec!["-windowed".into()],
                default: false,
            },
            LaunchOption::Select {
                id: "quality".into(),
                label: "Quality".into(),
                choices: vec![SelectChoice {
                    id: "low".into(),
                    label: "Low".into(),
                    args: vec![],
                }],
                default: "low".into(),
            },
        ]
    }

    const GAMES: &[&str] = &["main", "second"];

    fn sample() -> Prefs {
        Prefs {
            choices: [
                ("windowed".to_string(), json!(true)),
                ("quality".to_string(), json!("low")),
            ]
            .into(),
            close_on_play: true,
            language: "pt-BR".into(),
            autostart: true,
            install_dirs: [("second".to_string(), r"D:\Games\Second".to_string())].into(),
        }
    }

    #[test]
    fn prefs_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("nested").join(FILE_NAME);
        save(&path, &sample()).unwrap();
        assert_eq!(load(&path, &opts(), GAMES), sample());
        // Overwrite works (rename onto an existing file).
        let mut changed = sample();
        changed.close_on_play = false;
        save(&path, &changed).unwrap();
        assert_eq!(load(&path, &opts(), GAMES), changed);
    }

    #[test]
    fn prefs_missing_file_defaults() {
        let t = tempfile::tempdir().unwrap();
        let p = load(&t.path().join(FILE_NAME), &opts(), GAMES);
        assert_eq!(p, Prefs::default());
        assert!(p.choices.is_empty() && p.install_dirs.is_empty());
        assert!(!p.close_on_play && !p.autostart && p.language.is_empty());
    }

    #[test]
    fn prefs_corrupt_falls_back() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join(FILE_NAME);

        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(load(&path, &opts(), GAMES), Prefs::default());

        std::fs::write(&path, b"[1, 2]").unwrap();
        assert_eq!(load(&path, &opts(), GAMES), Prefs::default());

        let v = json!({
            "choices": {
                "windowed": "yes",       // wrong type: dropped
                "quality": "low",        // valid: kept
                "removed": true          // option no longer exists: dropped
            },
            "closeOnPlay": "true",       // wrong type: default
            "language": "en",
            "autostart": 1,              // wrong type: default
            "installDirs": { "main": 5, "gone": "C:\\x", "second": "D:\\s" }
        });
        std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        let p = load(&path, &opts(), GAMES);
        assert_eq!(p.choices, [("quality".to_string(), json!("low"))].into());
        assert!(!p.close_on_play && !p.autostart);
        assert_eq!(p.language, "en");
        assert_eq!(
            p.install_dirs,
            [("second".to_string(), r"D:\s".to_string())].into()
        );

        // A select choice the baked options no longer offer falls back to the default.
        let v = json!({ "choices": { "quality": "ultra" }, "language": "<script>" });
        std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        let p = load(&path, &opts(), GAMES);
        assert!(p.choices.is_empty());
        assert!(p.language.is_empty());
    }
}
