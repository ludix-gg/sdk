//! A launcher's games against its resolved values: fixed args (`{setting}` placeholders against the game's own
//! launch options), registry keys, and the settings rules that need the game. Twin of `_check_games` in
//! `validate.py` and `checkValues({games})` in the kit.

use super::issue::{Issue, Source};
use super::rules::{arr, s};
use super::schema;
use crate::baked::LaunchOption;
use crate::settings::{args_issues, cross_issues_at, registry_key_issue, MSG_REGISTRY_KEY};
use serde_json::Value;

fn pointer_token(t: &str) -> String {
    t.replace('~', "~0").replace('/', "~1")
}

/// A game's id and its launch-option lists, each with its pointer.
type GameLists<'a> = (Option<String>, Vec<(String, &'a [Value])>);

/// Each game's launch-option lists in the resolved `values`, with their pointer: top-level ones belong to the
/// first game, a `perGame` item's to its game. In game order.
fn option_lists<'a>(template: &Value, values: &'a Value, games: &[Value]) -> Vec<GameLists<'a>> {
    let mut by_game: Vec<GameLists<'a>> = games
        .iter()
        .map(|g| {
            (
                g.get("id").and_then(Value::as_str).map(str::to_string),
                Vec::new(),
            )
        })
        .collect();
    let first = by_game.first().and_then(|(id, _)| id.clone());
    for o in arr(template, "options") {
        let key = s(o, "key");
        let v = &values[key];
        match s(o, "type") {
            "launchOptions" => {
                if let (Some(list), Some(first)) = (v.as_array(), &first) {
                    if let Some((_, lists)) = by_game
                        .iter_mut()
                        .find(|(id, _)| id.as_ref() == Some(first))
                    {
                        lists.push((format!("/values/{key}"), list.as_slice()));
                    }
                }
            }
            "perGame" => {
                let Some(per) = v.as_object() else { continue };
                for item in arr(o, "item") {
                    if s(item, "type") != "launchOptions" {
                        continue;
                    }
                    let ik = s(item, "key");
                    for (gid, entry) in per {
                        let Some(list) = entry.get(ik).and_then(Value::as_array) else {
                            continue;
                        };
                        if let Some((_, lists)) = by_game
                            .iter_mut()
                            .find(|(id, _)| id.as_deref() == Some(gid.as_str()))
                        {
                            lists.push((
                                format!(
                                    "/values/{}/{}/{}",
                                    pointer_token(key),
                                    pointer_token(gid),
                                    pointer_token(ik)
                                ),
                                list.as_slice(),
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    by_game
}

/// Check `games` (`[{id, args?, registryKey?}]`: a look's games, or a build config's `system.games`) against the
/// resolved `values`. Game issues go under `base` (`/games` or `/system/games`), option issues under their list.
pub(crate) fn check_games(
    out: &mut Vec<Issue>,
    template: &Value,
    values: &Value,
    games: &[Value],
    base: &str,
) {
    let lists = option_lists(template, values, games);
    for (i, (g, (_, game_lists))) in games.iter().zip(&lists).enumerate() {
        if !g.is_object() {
            continue;
        }
        let gp = format!("{base}/{i}");
        // Only the options that passed the schema take part (the others are reported where they are).
        let mut good: Vec<(&str, usize, LaunchOption)> = Vec::new();
        for (path, items) in game_lists {
            for (j, lo) in items.iter().enumerate() {
                if schema::LAUNCH_OPTION.is_valid(lo) {
                    if let Ok(opt) = serde_json::from_value::<LaunchOption>(lo.clone()) {
                        good.push((path.as_str(), j, opt));
                    }
                }
            }
        }
        let ids: Vec<&str> = good.iter().map(|(_, _, o)| o.id()).collect();
        // A non-string arg is reported like an empty one.
        let args: Option<Vec<String>> = g.get("args").and_then(Value::as_array).map(|a| {
            a.iter()
                .map(|x| x.as_str().unwrap_or_default().to_string())
                .collect()
        });
        if let Some(args) = &args {
            for (p, m) in args_issues(args, Some(&ids)) {
                out.push(Issue::new(Source::Config, format!("{gp}/args{p}"), m));
            }
        }
        let key = g.get("registryKey").filter(|k| !k.is_null());
        if let Some(k) = key {
            let m = match k.as_str() {
                Some(k) => registry_key_issue(k),
                None => Some(MSG_REGISTRY_KEY.to_string()),
            };
            if let Some(m) = m {
                out.push(Issue::new(Source::Config, format!("{gp}/registryKey"), m));
            }
        }
        let key = key.and_then(Value::as_str);
        let args = args.unwrap_or_default();
        // Cross rules per list (top-level and per-game never both hold options for one game).
        let mut paths: Vec<&str> = Vec::new();
        for (p, _, _) in &good {
            if !paths.contains(p) {
                paths.push(p);
            }
        }
        for path in paths {
            let pairs: Vec<(usize, &LaunchOption)> = good
                .iter()
                .filter(|(p, _, _)| *p == path)
                .map(|(_, j, o)| (*j, o))
                .collect();
            for (p, m) in cross_issues_at(key, &args, &pairs) {
                out.push(Issue::new(Source::Config, format!("{path}{p}"), m));
            }
        }
    }
}
