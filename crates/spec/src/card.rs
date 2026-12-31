//! Game cards: what a launcher needs to show a private game, which its installer never contains. Only invited players
//! get one (`GET /play/v1/p/<game>/card`), signed as text by the launcher's update key. This is the part after the
//! signature check: whether the card is for this launcher, and whether the game passes the checks of a built-in one.

use crate::baked::{BakedConfig, LaunchOption, SpecIssue, SystemGame};
use ludix_core::system::Family;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fmt;

/// The card format this launcher reads.
pub const FORMAT: u64 = 1;
const TYPE: &str = "game-card";
/// Most pictures and videos one card may name.
pub const MAX_PICTURES: usize = 500;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameCard {
    pub launcher: CardLauncher,
    /// As in `system.games` of a baked config.
    pub game: SystemGame,
    #[serde(default)]
    pub launch_options: Vec<LaunchOption>,
    /// The game's option values (`values.games[<id>]`); pictures are `<sha256>.<ext>`.
    pub values: Value,
    /// The page of blocks as seen with this game chosen; `None` when no block is shown just for it.
    #[serde(default)]
    pub page: Option<Value>,
    /// Every picture and video named in `values` and `page`.
    #[serde(default)]
    pub pictures: BTreeSet<String>,
}

/// The launcher release the card was made for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CardLauncher {
    pub project: String,
    pub channel: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardError {
    /// Made for a newer launcher: this one has to be updated to show the game.
    Newer(u64),
    /// For the log only.
    Invalid(String),
}

impl fmt::Display for CardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CardError::Newer(n) => write!(f, "card format {n} is newer than {FORMAT}"),
            CardError::Invalid(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for CardError {}

fn invalid(m: impl Into<String>) -> CardError {
    CardError::Invalid(m.into())
}

/// The name of a picture or video of a private game: 64 lower-case hex digits (its SHA-256), a dot and a short
/// extension. It is used as a file name, so nothing else is ever accepted.
pub fn is_picture_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(sha, ext)| {
        sha.len() == 64
            && sha
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && (1..=5).contains(&ext.len())
            && ext
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

impl GameCard {
    /// Reads the text of a card whose signature was already checked, for `project`'s game in the launcher of `baked`.
    pub fn parse(text: &str, baked: &BakedConfig, project: &str) -> Result<GameCard, CardError> {
        let v: Value = serde_json::from_str(text).map_err(|e| invalid(format!("not JSON: {e}")))?;
        if v["type"] != TYPE {
            return Err(invalid("not a game card"));
        }
        match v["format"].as_u64() {
            Some(FORMAT) => {}
            Some(n) if n > FORMAT => return Err(CardError::Newer(n)),
            _ => return Err(invalid("no known card format")),
        }
        let card: GameCard = serde_json::from_value(v).map_err(|e| invalid(e.to_string()))?;
        let own = &baked.system.launcher;
        if (&card.launcher.project, &card.launcher.channel) != (&own.project, &own.channel) {
            return Err(invalid("the card is for another launcher"));
        }
        if card.game.project != project {
            return Err(invalid("the card is for another game"));
        }
        node_semver::Version::parse(&card.launcher.version)
            .map_err(|e| invalid(format!("launcher version: {e}")))?;
        if card.pictures.len() > MAX_PICTURES {
            return Err(invalid(format!("{} pictures", card.pictures.len())));
        }
        if let Some(p) = card.pictures.iter().find(|p| !is_picture_name(p)) {
            return Err(invalid(format!("{p:?} is not a picture name")));
        }
        card.checked(baked)?;
        Ok(card)
    }

    /// A config with only this game, after the checks a built-in game gets.
    fn checked(&self, baked: &BakedConfig) -> Result<BakedConfig, CardError> {
        if !self.values.is_object() {
            return Err(invalid("values is not an object"));
        }
        let id = &self.game.id;
        let mut one = baked.clone();
        one.values = json!({ "games": { id.as_str(): self.values } });
        one.system.games = vec![self.game.clone()];
        one.launch_options = Vec::new();
        one.game_launch_options = [(id.clone(), self.launch_options.clone())].into();
        match one.issues().as_slice() {
            [] => Ok(one),
            [SpecIssue { path, message }, ..] => Err(invalid(format!("{path}: {message}"))),
        }
    }

    /// Whether this card is from an older launcher release than `held`: never taken instead of it.
    pub fn older_than(&self, held: &GameCard) -> bool {
        let version = |c: &GameCard| node_semver::Version::parse(&c.launcher.version).ok();
        version(self) < version(held)
    }
}

/// `v` with each string that names one of `pictures` replaced by `address(name)`.
fn with_addresses(
    v: &Value,
    pictures: &BTreeSet<String>,
    address: &dyn Fn(&str) -> String,
) -> Value {
    match v {
        Value::String(s) if pictures.contains(s) => Value::String(address(s)),
        Value::Array(a) => a
            .iter()
            .map(|x| with_addresses(x, pictures, address))
            .collect(),
        Value::Object(o) => o
            .iter()
            .map(|(k, x)| (k.clone(), with_addresses(x, pictures, address)))
            .collect(),
        other => other.clone(),
    }
}

/// What a card adds to a game in [`BakedConfig::with_card`].
#[derive(Debug, Clone, PartialEq)]
pub struct CardGame {
    pub page: Option<Value>,
}

impl BakedConfig {
    /// Adds the game of `card` after the others, as a computer of `family` runs it, with its pictures at `address`.
    /// Refused when the launcher already has a game with that id or project: the one it has stays.
    pub fn with_card(
        &mut self,
        card: &GameCard,
        family: Option<Family>,
        address: &dyn Fn(&str) -> String,
    ) -> Result<(), CardError> {
        let g = &card.game;
        if self
            .system
            .games
            .iter()
            .any(|x| x.id == g.id || x.project == g.project)
        {
            return Err(invalid(format!("the launcher already has game {:?}", g.id)));
        }
        let one = card.checked(self)?.on(family);
        self.system.games.extend(one.system.games);
        self.game_launch_options.extend(one.game_launch_options);
        if !self.values.is_object() {
            self.values = json!({});
        }
        if !self.values["games"].is_object() {
            self.values["games"] = json!({});
        }
        self.values["games"][g.id.as_str()] = with_addresses(&card.values, &card.pictures, address);
        let page = card
            .page
            .as_ref()
            .map(|p| with_addresses(p, &card.pictures, address));
        self.cards.insert(g.id.clone(), CardGame { page });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baked() -> BakedConfig {
        BakedConfig::parse(
            &json!({
                "values": { "serverName": "Aurora Online", "games": { "main": { "name": "Aurora" } } },
                "system": {
                    "cdn": "https://cdn.x",
                    "games": [{ "id": "main", "project": "prj_main", "publicKey": "k", "channel": "live",
                                "exe": "g.exe", "installDir": "game" }],
                    "launcher": { "project": "prj_l", "channel": "live" }
                },
                "launchOptions": [{ "id": "win", "label": "Windowed", "kind": "checkbox", "argsOn": ["-w"], "default": false }]
            })
            .to_string(),
        )
        .unwrap()
    }

    fn pic(c: char) -> String {
        format!("{}.png", c.to_string().repeat(64))
    }

    fn card() -> Value {
        json!({
            "format": 1, "type": "game-card",
            "launcher": { "project": "prj_l", "channel": "live", "version": "1.4.0" },
            "game": { "id": "vega", "project": "prj_vega", "publicKey": "k", "channel": "live",
                      "exe": "vega.exe", "installDir": "vega", "registryKey": "Studio\\Vega",
                      "systems": { "macos": { "exe": "Vega.app" } } },
            "launchOptions": [
                { "id": "reg", "label": "Reg", "kind": "checkbox", "argsOn": [], "default": false,
                  "target": { "kind": "registry", "name": "Reg" } }
            ],
            "values": { "name": "Vega Rift", "logo": pic('a'), "tags": [pic('b')], "other": pic('c') },
            "page": { "background": pic('b') },
            "pictures": [pic('a'), pic('b')]
        })
    }

    fn parse(v: &Value) -> Result<GameCard, CardError> {
        GameCard::parse(&v.to_string(), &baked(), "prj_vega")
    }

    #[test]
    fn the_game_is_added_after_the_others() {
        let c = parse(&card()).unwrap();
        let mut b = baked();
        b.with_card(&c, Some(Family::Windows), &|p| format!("local/{p}"))
            .unwrap();
        assert_eq!(b.game_ids(), ["main", "vega"]);
        assert_eq!(b.launch_options_for("vega").len(), 1);
        assert_eq!(b.launch_options_for("main")[0].id(), "win", "unchanged");
        let own = &b.values["games"]["vega"];
        assert_eq!(own["logo"], format!("local/{}", pic('a')));
        assert_eq!(own["tags"][0], format!("local/{}", pic('b')));
        assert_eq!(own["other"], pic('c'), "not one of the card's pictures");
        assert_eq!(b.values["games"]["main"]["name"], "Aurora");

        let shown = serde_json::to_value(b.public_config("1.0.0")).unwrap();
        assert_eq!(shown["games"][0], json!({ "id": "main" }));
        assert_eq!(shown["games"][1]["private"], true);
        assert_eq!(
            shown["games"][1]["page"]["background"],
            format!("local/{}", pic('b'))
        );
        // The same game again, or one the launcher has built in: the first one stays.
        assert!(b.with_card(&c, None, &|p| p.into()).is_err());
        assert_eq!(b.system.games.len(), 2);
    }

    #[test]
    fn settings_of_this_system_are_applied() {
        let mut b = baked();
        b.with_card(&parse(&card()).unwrap(), Some(Family::Mac), &|p| p.into())
            .unwrap();
        assert_eq!(b.system.games[1].exe, "Vega.app");
        assert!(
            b.launch_options_for("vega").is_empty(),
            "a registry setting does nothing on a Mac"
        );
    }

    #[test]
    fn cards_for_something_else_are_refused() {
        let bad = |path: &str, v: Value| {
            let mut c = card();
            *c.pointer_mut(path).unwrap() = v;
            parse(&c).unwrap_err()
        };
        assert_eq!(bad("/format", json!(2)), CardError::Newer(2));
        for (path, v) in [
            ("/format", json!("1")),
            ("/type", json!("launcher")),
            ("/launcher/project", json!("prj_other")),
            ("/launcher/channel", json!("beta")),
            ("/launcher/version", json!("new")),
            ("/game/project", json!("prj_other")),
            ("/game/channel", json!("../x")),
            ("/game/registryKey", json!("..\\Microsoft")),
            ("/values", json!([])),
            ("/pictures/0", json!("../../evil.png")),
            ("/pictures/0", json!("aa.png")),
        ] {
            assert!(
                matches!(bad(path, v.clone()), CardError::Invalid(_)),
                "{path} = {v}"
            );
        }
        // A newer format is recognised even when the rest has another shape.
        assert_eq!(
            parse(&json!({ "type": "game-card", "format": 7 })).unwrap_err(),
            CardError::Newer(7)
        );
    }

    #[test]
    fn versions_compare_by_number() {
        let at = |v: &str| {
            let mut c = card();
            c["launcher"]["version"] = json!(v);
            parse(&c).unwrap()
        };
        assert!(at("1.9.0").older_than(&at("1.10.0")));
        assert!(!at("1.10.0").older_than(&at("1.9.0")));
        assert!(!at("1.9.0").older_than(&at("1.9.0")));
    }
}
