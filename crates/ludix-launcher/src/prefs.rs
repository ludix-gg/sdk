//! Player preferences, saved as `prefs.json` in the launcher's app-data folder. Pure: no Tauri
//! APIs.
//!
//! Loading never fails: a missing or unreadable file, invalid JSON, a value of the wrong type,
//! a choice the baked launch options no longer accept, or an unknown option each fall back to the
//! default for the affected key only. What is saved for a game that isn't in the launcher right now
//! (a private game whose access or card is missing at this start) is kept as it is: the game may
//! come back, and its folder must not be forgotten.
//!
//! Launch-option choices are kept per game (`gameChoices`). A file or a `set_prefs` call in the
//! old shape (one `choices` map, for the first game) is read as the first game's choices; the
//! next save writes the new shape.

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
    /// Game id → (launch-option id → choice).
    pub game_choices: BTreeMap<String, Choices>,
    /// The old single `choices` map (the first game's). Read, never written: see [`Prefs::migrate`].
    #[serde(rename = "choices", skip_serializing)]
    pub legacy_choices: Choices,
    /// Close the launcher once the game has started.
    pub close_on_play: bool,
    /// The player's UI language; empty means the template's default.
    pub language: String,
    /// Start the launcher with Windows.
    pub autostart: bool,
    /// Game id → install folder the player chose (absent: the system default). Always the default
    /// (live) channel's folder; other channels' folders are in `channel_dirs`.
    pub install_dirs: BTreeMap<String, String>,
    /// Game id → the channel the player last selected (absent: the default channel). Saved by
    /// `set_channel`, never by `set_prefs`.
    pub selected_channels: BTreeMap<String, String>,
    /// Game id → (channel → folder) for channels other than the default one: the player's choice, or
    /// the sibling folder the launcher set up first, so a channel keeps its folder. Saved by the
    /// channel commands, never by `set_prefs`.
    pub channel_dirs: BTreeMap<String, BTreeMap<String, String>>,
}

impl Prefs {
    /// Move old-shape `choices` under `first_game`, unless that game already has choices.
    pub fn migrate(&mut self, first_game: &str) {
        let legacy = std::mem::take(&mut self.legacy_choices);
        if !legacy.is_empty() && !self.game_choices.contains_key(first_game) {
            self.game_choices.insert(first_game.to_string(), legacy);
        }
    }
}

/// A game and its launch options, as [`sanitize`] and [`load`] take them; the first game first.
pub type GameOptions<'a> = (&'a str, &'a [LaunchOption]);

/// True if `lang` is empty or a plausible language tag (`en`, `pt-BR`).
pub fn valid_language(lang: &str) -> bool {
    lang.len() <= MAX_LANGUAGE_LEN
        && lang
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The valid choices in `choices` for `opts`.
fn sanitize_choices(choices: &serde_json::Map<String, Value>, opts: &[LaunchOption]) -> Choices {
    let mut out = Choices::new();
    for opt in opts {
        if let Some(c) = choices.get(opt.id()) {
            if args::option_args(opt, Some(c)).is_ok() {
                out.insert(opt.id().to_string(), c.clone());
            }
        }
    }
    out
}

/// The choices saved for a game that just joined the launcher, checked against its options.
pub fn recheck_choices(prefs: &mut Prefs, game: &str, opts: &[LaunchOption]) {
    if let Some(saved) = prefs.game_choices.remove(game) {
        let kept = sanitize_choices(&saved.into_iter().collect(), opts);
        if !kept.is_empty() {
            prefs.game_choices.insert(game.to_string(), kept);
        }
    }
}

/// Keep what is valid in `v`, per key, against the baked games and their launch options.
pub fn sanitize(v: &Value, games: &[GameOptions<'_>]) -> Prefs {
    let mut p = Prefs::default();
    let Some(obj) = v.as_object() else {
        return p;
    };
    if let Some(all) = obj.get("gameChoices").and_then(Value::as_object) {
        for (id, opts) in games {
            if let Some(choices) = all.get(*id).and_then(Value::as_object) {
                let kept = sanitize_choices(choices, opts);
                if !kept.is_empty() {
                    p.game_choices.insert(id.to_string(), kept);
                }
            }
        }
    }
    let known_game = |id: &str| games.iter().any(|(g, _)| *g == id);
    if let Some(all) = obj.get("gameChoices").and_then(Value::as_object) {
        for (id, choices) in all.iter().filter(|(id, _)| !known_game(id)) {
            let kept: Choices = choices
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, c)| c.is_boolean() || c.is_string())
                .map(|(k, c)| (k.clone(), c.clone()))
                .collect();
            if !kept.is_empty() {
                p.game_choices.insert(id.clone(), kept);
            }
        }
    }
    // The old shape: one map, for the first game.
    if let (Some(choices), Some((first, opts))) =
        (obj.get("choices").and_then(Value::as_object), games.first())
    {
        if !p.game_choices.contains_key(*first) {
            let kept = sanitize_choices(choices, opts);
            if !kept.is_empty() {
                p.game_choices.insert(first.to_string(), kept);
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
                p.install_dirs.insert(id.clone(), dir.to_string());
            }
        }
    }
    if let Some(sel) = obj.get("selectedChannels").and_then(Value::as_object) {
        for (id, ch) in sel {
            if let Some(ch) = ch.as_str().filter(|c| is_channel_name(c)) {
                p.selected_channels.insert(id.clone(), ch.to_string());
            }
        }
    }
    if let Some(all) = obj.get("channelDirs").and_then(Value::as_object) {
        for (id, dirs) in all {
            let Some(dirs) = dirs.as_object() else {
                continue;
            };
            let kept: BTreeMap<String, String> = dirs
                .iter()
                .filter(|(ch, _)| is_channel_name(ch))
                .filter_map(|(ch, d)| {
                    let d = d.as_str().filter(|d| !d.trim().is_empty())?;
                    Some((ch.clone(), d.to_string()))
                })
                .collect();
            if !kept.is_empty() {
                p.channel_dirs.insert(id.clone(), kept);
            }
        }
    }
    p
}

/// A channel name the server can issue (`^[a-z0-9][a-z0-9-]{0,31}$`).
fn is_channel_name(c: &str) -> bool {
    tauri_plugin_ludix::registry::is_channel_name(c)
}

/// Read and sanitise `path`; defaults if it is missing or unreadable.
pub fn load(path: &Path, games: &[GameOptions<'_>]) -> Prefs {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Prefs::default();
    };
    let v = serde_json::from_str(&text).unwrap_or(Value::Null);
    sanitize(&v, games)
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
                args_off: vec![],
                value_on: None,
                value_off: None,
                target: None,
            },
            LaunchOption::Select {
                id: "quality".into(),
                label: "Quality".into(),
                choices: vec![SelectChoice {
                    id: "low".into(),
                    label: "Low".into(),
                    args: vec![],
                    value: None,
                }],
                default: "low".into(),
                target: None,
            },
        ]
    }

    fn games(opts: &[LaunchOption]) -> Vec<GameOptions<'_>> {
        vec![("main", opts), ("second", &[])]
    }

    fn sample() -> Prefs {
        Prefs {
            game_choices: [(
                "main".to_string(),
                [
                    ("windowed".to_string(), json!(true)),
                    ("quality".to_string(), json!("low")),
                ]
                .into(),
            )]
            .into(),
            legacy_choices: Choices::new(),
            close_on_play: true,
            language: "pt-BR".into(),
            autostart: true,
            install_dirs: [("second".to_string(), r"D:\Games\Second".to_string())].into(),
            selected_channels: BTreeMap::new(),
            channel_dirs: BTreeMap::new(),
        }
    }

    #[test]
    fn prefs_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("nested").join(FILE_NAME);
        save(&path, &sample()).unwrap();
        assert_eq!(load(&path, &games(&opts())), sample());
        // Overwrite works (rename onto an existing file).
        let mut changed = sample();
        changed.close_on_play = false;
        save(&path, &changed).unwrap();
        assert_eq!(load(&path, &games(&opts())), changed);
    }

    #[test]
    fn prefs_missing_file_defaults() {
        let t = tempfile::tempdir().unwrap();
        let p = load(&t.path().join(FILE_NAME), &games(&opts()));
        assert_eq!(p, Prefs::default());
        assert!(p.game_choices.is_empty() && p.install_dirs.is_empty());
        assert!(!p.close_on_play && !p.autostart && p.language.is_empty());
    }

    #[test]
    fn prefs_corrupt_falls_back() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join(FILE_NAME);

        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(load(&path, &games(&opts())), Prefs::default());

        std::fs::write(&path, b"[1, 2]").unwrap();
        assert_eq!(load(&path, &games(&opts())), Prefs::default());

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
        let p = load(&path, &games(&opts()));
        assert_eq!(
            p.game_choices,
            [(
                "main".to_string(),
                [("quality".to_string(), json!("low"))].into()
            )]
            .into()
        );
        assert!(!p.close_on_play && !p.autostart);
        assert_eq!(p.language, "en");
        assert_eq!(
            p.install_dirs,
            [
                // Kept: a private game that isn't in the launcher right now.
                ("gone".to_string(), r"C:\x".to_string()),
                ("second".to_string(), r"D:\s".to_string())
            ]
            .into()
        );

        // A select choice the baked options no longer offer falls back to the default.
        let v = json!({ "choices": { "quality": "ultra" }, "language": "<script>" });
        std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        let p = load(&path, &games(&opts()));
        assert!(p.game_choices.is_empty());
        assert!(p.language.is_empty());
    }

    #[test]
    fn prefs_keep_install_dirs_as_live() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join(FILE_NAME);
        let o = opts();
        // A prefs file from before channels loads unchanged: installDirs is live's folder.
        let old = json!({ "closeOnPlay": true, "installDirs": { "main": r"D:\Games\Main" } });
        std::fs::write(&path, old.to_string()).unwrap();
        let p = load(&path, &games(&o));
        assert_eq!(
            p.install_dirs,
            [("main".to_string(), r"D:\Games\Main".to_string())].into()
        );
        assert!(p.selected_channels.is_empty() && p.channel_dirs.is_empty());
        assert!(p.close_on_play);

        // Channel folders and selections are kept apart from installDirs and survive a round trip.
        let mut p = p;
        p.selected_channels.insert("main".into(), "beta".into());
        p.channel_dirs.insert(
            "main".into(),
            [("beta".to_string(), r"D:\Games\Main (Beta)".to_string())].into(),
        );
        save(&path, &p).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["installDirs"]["main"], r"D:\Games\Main");
        assert_eq!(v["selectedChannels"]["main"], "beta");
        assert_eq!(v["channelDirs"]["main"]["beta"], r"D:\Games\Main (Beta)");
        assert_eq!(load(&path, &games(&o)), p);

        // Names that aren't channel names and blank folders are dropped, per key;
        // what is saved for a game that isn't in the launcher right now stays.
        let v = json!({
            "selectedChannels": { "main": "Beta!", "second": "alpha", "gone": "beta" },
            "channelDirs": {
                "main": { "beta": r"D:\B", "../x": r"D:\X", "alpha": " ", "gamma": 5 },
                "gone": { "beta": r"D:\G" }
            }
        });
        let p = sanitize(&v, &games(&o));
        assert_eq!(
            p.selected_channels,
            [
                ("gone".to_string(), "beta".to_string()),
                ("second".to_string(), "alpha".to_string())
            ]
            .into()
        );
        assert_eq!(
            p.channel_dirs,
            [
                (
                    "gone".to_string(),
                    [("beta".to_string(), r"D:\G".to_string())].into()
                ),
                (
                    "main".to_string(),
                    [("beta".to_string(), r"D:\B".to_string())].into()
                )
            ]
            .into()
        );

        // A page can't change them through set_prefs input (the serde shape still reads them).
        let p: Prefs = serde_json::from_value(json!({})).unwrap();
        assert!(p.selected_channels.is_empty() && p.channel_dirs.is_empty());
    }

    #[test]
    fn old_single_choices_move_to_the_first_game() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join(FILE_NAME);
        let o = opts();
        std::fs::write(
            &path,
            json!({ "choices": { "windowed": true }, "closeOnPlay": true }).to_string(),
        )
        .unwrap();
        let p = load(&path, &games(&o));
        assert_eq!(
            p.game_choices,
            [(
                "main".to_string(),
                [("windowed".to_string(), json!(true))].into()
            )]
            .into()
        );
        assert!(p.close_on_play);
        // Saved again: the new shape only.
        save(&path, &p).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(v.get("choices").is_none(), "{v}");
        assert_eq!(v["gameChoices"]["main"]["windowed"], true);

        // A new-shape entry for the first game wins over old-shape choices.
        let v = json!({ "choices": { "windowed": true }, "gameChoices": { "main": { "quality": "low" } } });
        let p = sanitize(&v, &games(&o));
        assert_eq!(
            p.game_choices["main"],
            [("quality".to_string(), json!("low"))].into()
        );

        // Per game, against that game's own options: "second" has none. Those of a game that isn't in the launcher now
        // are kept, and checked when it joins.
        let v = json!({ "gameChoices": { "second": { "windowed": true }, "gone": { "windowed": true } } });
        let mut p = sanitize(&v, &games(&o));
        assert_eq!(p.game_choices.keys().collect::<Vec<_>>(), ["gone"]);
        recheck_choices(&mut p, "gone", &o);
        assert_eq!(p.game_choices["gone"]["windowed"], json!(true));
        recheck_choices(&mut p, "gone", &[]);
        assert!(p.game_choices.is_empty());

        // set_prefs input in the old shape.
        let mut p: Prefs =
            serde_json::from_value(json!({ "choices": { "windowed": false } })).unwrap();
        p.migrate("main");
        assert_eq!(p.game_choices["main"]["windowed"], json!(false));
        assert!(p.legacy_choices.is_empty());
    }
}
