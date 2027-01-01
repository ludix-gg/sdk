//! Names both the launcher and `ldx` derive from the same inputs, so they always agree: the launcher's URI scheme
//! (the launcher registers it at every start, `ldx launcher build` has the installer register and remove it) and
//! the cleaned game name in desktop shortcut file names (the launcher creates the shortcuts, the uninstaller
//! `ldx` generates deletes them).

/// The scheme of the address a launcher serves a private game's pictures from, on this computer only.
pub const PICTURE_SCHEME: &str = "ludix-media";

/// The launcher's URI scheme: `ludix-` plus the launcher project id, lower-cased, `_` → `-`.
pub fn uri_scheme(launcher_project: &str) -> String {
    format!(
        "ludix-{}",
        launcher_project.to_ascii_lowercase().replace('_', "-")
    )
}

/// One part of a shortcut file name: characters Windows doesn't allow in file names (and control characters)
/// turned into spaces, runs of whitespace collapsed, outer spaces and dots trimmed, at most 80 characters, and
/// `fallback` when nothing is left.
pub fn clean_file_part(s: &str, fallback: &str) -> String {
    let replaced: String = s
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined.trim_matches(|c: char| c == '.' || c == ' ');
    let short: String = trimmed.chars().take(80).collect();
    if short.is_empty() {
        fallback.to_string()
    } else {
        short.trim_end_matches(['.', ' ']).to_string()
    }
}

/// The game part of a shortcut file name ([`clean_file_part`] with the fallback `Game`).
pub fn shortcut_game_part(game: &str) -> String {
    clean_file_part(game, "Game")
}

/// `<Game> (<Label>).lnk`, the desktop shortcut a launcher creates for a channel.
pub fn shortcut_file_name(game: &str, label: &str) -> String {
    format!(
        "{} ({}).lnk",
        shortcut_game_part(game),
        clean_file_part(label, "Channel")
    )
}
/// The game's name players see: `values.games.<id>.name`, else `values.serverName`, else the id; each trimmed, an
/// empty one skipped. The launcher's UI and `ldx launcher build`'s uninstall hook (shortcut names) both use it.
pub fn game_display_name(values: &serde_json::Value, id: &str) -> String {
    let text = |v: Option<&serde_json::Value>| {
        v.and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    text(
        values
            .get("games")
            .and_then(|g| g.get(id))
            .and_then(|g| g.get("name")),
    )
    .or_else(|| text(values.get("serverName")))
    .unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_scheme_from_project() {
        assert_eq!(uri_scheme("prj_01J0ABC"), "ludix-prj-01j0abc");
        assert_eq!(uri_scheme("Launcher-X_y"), "ludix-launcher-x-y");
    }

    #[test]
    fn clean_file_part_matches_the_launcher() {
        assert_eq!(shortcut_file_name("A:b", "x/y"), "A b (x y).lnk");
        assert_eq!(clean_file_part("Realms: Hard*", "Game"), "Realms Hard");
        assert_eq!(clean_file_part("  ..  ", "Game"), "Game");
        assert_eq!(clean_file_part("שרת", "Game"), "שרת");
    }
}

#[cfg(test)]
mod display_name_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn game_display_name_falls_back() {
        let v = json!({ "serverName": " Srv ", "games": { "a": { "name": "  Aurora " }, "b": { "name": "  " } } });
        assert_eq!(game_display_name(&v, "a"), "Aurora");
        assert_eq!(game_display_name(&v, "b"), "Srv");
        assert_eq!(game_display_name(&json!({}), "c"), "c");
        assert_eq!(game_display_name(&serde_json::Value::Null, "c"), "c");
    }
}
