//! What the everyday commands (`switch`, `status`, `push` without `--channel`, `promote`, `patch`) share: whether a
//! person is at the terminal, and how a channel, its versions and its players are described.

use std::io::IsTerminal;

use ludix_core::system::{family, Family};

use crate::api::{Api, ChannelInfo};
use crate::channels::{has_intel_mac, others, NOT_FOR_INTEL};

/// The game a command acts on.
pub struct Game {
    pub api: Api,
    pub token: String,
    /// Its `prj_` id.
    pub id: String,
    /// Its name, as stored at login; the id when there is none (`LUDIX_TOKEN`).
    pub name: String,
    /// What a command shown to the user needs to act on this game: empty, or ` --project prj_...` when a command without it
    /// would act on another one.
    pub flag: String,
}

/// Shows a question and reads the answer: whether it was yes.
pub type Ask<'a> = &'a (dyn Fn(&str) -> anyhow::Result<bool> + Sync);

/// A question's last line.
pub const CONTINUE: &str = "Continue? [y/N] ";

/// Whether someone is there to read a question and answer it. Anything else is a script, and for a script a folder's
/// remembered channel is never used.
pub fn is_person() -> bool {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    person(
        std::io::stdin().is_terminal(),
        std::io::stderr().is_terminal(),
        &set,
    )
}

/// Questions go to stderr, so `ldx push ... | tee log` is still a person. `CI` and a token in `LUDIX_TOKEN` mean
/// automation, also on a terminal.
fn person(stdin: bool, stderr: bool, set: &dyn Fn(&str) -> bool) -> bool {
    stdin && stderr && !set("CI") && !set("LUDIX_TOKEN")
}

/// Who gets a version the moment a channel is set to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Players {
    /// A public channel.
    All,
    /// A private game's open channel.
    Everyone,
    /// Players with an invite to the channel.
    Invited,
    /// A private channel of a server that doesn't say which of the two it is.
    Private,
}

impl Players {
    pub fn of(c: &ChannelInfo) -> Players {
        match (c.private, c.everyone) {
            (false, _) => Players::All,
            (true, Some(true)) => Players::Everyone,
            (true, Some(false)) => Players::Invited,
            (true, None) => Players::Private,
        }
    }

    /// Whether a push that didn't name the channel asks first. Without knowing who is on a private channel, it does.
    pub fn asks(self) -> bool {
        self != Players::Invited
    }

    /// `All players on live get 2.1.0 as soon as it is ready.`
    pub fn get(self, channel: &str, version: &str, when: &str) -> String {
        let who = match self {
            Players::All => format!("All players on {channel}"),
            Players::Everyone => "Everyone who can see the game".to_string(),
            Players::Invited => format!("Testers with an invite to {channel}"),
            Players::Private => format!("Players on the private channel {channel}"),
        };
        format!(
            "{who} {} {version} {when}.",
            if self == Players::Everyone {
                "gets"
            } else {
                "get"
            }
        )
    }

    /// As shown after the channel's name: `live (all players)`.
    pub fn short(self) -> &'static str {
        match self {
            Players::All => "all players",
            Players::Everyone => "everyone who can see the game",
            Players::Invited => "testers with an invite",
            Players::Private => "private",
        }
    }
}

/// `live has 2.0.5`, and a line per version when its systems are on different ones.
pub fn versions(c: &ChannelInfo) -> Vec<String> {
    let mut out = vec![format!(
        "{} has {}",
        c.name,
        c.version.as_deref().unwrap_or("no version yet")
    )];
    let mut groups: Vec<(&str, &str, Vec<Family>)> = Vec::new();
    for b in &c.builds {
        let Some(f) = family(&b.system) else { continue };
        match groups.iter_mut().find(|(rel, ..)| *rel == b.release_id) {
            Some((.., families)) if families.contains(&f) => {}
            Some((.., families)) => families.push(f),
            None => groups.push((&b.release_id, &b.version, vec![f])),
        }
    }
    if groups.len() > 1 {
        let names = |families: &[Family]| -> String {
            let all: Vec<&str> = families.iter().map(|f| f.title()).collect();
            all.join(", ")
        };
        let width = (groups.iter().map(|(.., f)| names(f).len()).max()).unwrap_or(0);
        for (_, version, families) in &groups {
            out.push(format!("  {:width$}  {version}", names(families)));
        }
    }
    out
}

/// Before `channel` gets a release with builds for `systems`: a line for each system whose players stay on the version they
/// have. `this` is the release in "This push has no Mac build."
pub fn who_stays(channel: &ChannelInfo, systems: &[&str], this: &str) -> Vec<String> {
    let new: Vec<Family> = systems.iter().filter_map(|s| family(s)).collect();
    let mut out: Vec<String> = (others(channel, "").into_iter())
        .filter(|(f, _)| !new.contains(f))
        .map(|(f, version)| {
            let name = f.title();
            format!("{name} players stay on {version}. {this} has no {name} build.")
        })
        .collect();
    let now = channel.builds.iter().map(|b| b.system.as_str());
    if new.contains(&Family::Mac) && has_intel_mac(now) && !has_intel_mac(systems.iter().copied()) {
        out.push(NOT_FOR_INTEL.to_string());
    }
    out
}

/// `it has 2.0.6 now`, for a channel that someone else changed.
pub async fn has_now(api: &Api, channel: &str) -> String {
    let all = api.list_channels().await.unwrap_or_default();
    match all.into_iter().find(|c| c.name == channel) {
        Some(ChannelInfo {
            version: Some(v), ..
        }) => format!("it has {v} now"),
        _ => "someone else set it".to_string(),
    }
}

/// Before the question: the server refuses a version that is published already, but only after it.
pub async fn not_used(api: &Api, version: &str) -> anyhow::Result<()> {
    let releases = api.list_releases().await?;
    if (releases.iter()).any(|r| r.version == version && r.status == "published") {
        anyhow::bail!("version {version} is published already. Give this one another version");
    }
    Ok(())
}

/// The error for a channel that isn't there. A new one is made by pushing to it by name, so a typing mistake never
/// makes one.
pub fn no_channel(game: &str, channel: &str, all: &[ChannelInfo]) -> anyhow::Error {
    let has = match all.is_empty() {
        true => "It has none yet.".to_string(),
        false => {
            let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
            format!("It has: {}", names.join(", "))
        }
    };
    anyhow::anyhow!(
        "{game} has no channel {channel}. {has}\n\
         To start a new channel, push to it by name: ldx push ./Game --version VERSION --channel {channel}"
    )
}

/// The error for a folder whose channel was deleted.
pub fn channel_gone(game: &str, channel: &str, all: &[ChannelInfo]) -> anyhow::Error {
    let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
    match names.first() {
        Some(first) => anyhow::anyhow!(
            "this folder uses {channel}, but {game} has no channel {channel} any more. It has: {}\n\
             To use another one here: ldx switch {first}",
            names.join(", ")
        ),
        None => anyhow::anyhow!(
            "this folder uses {channel}, but {game} has no channels any more. To forget it here: ldx switch --none"
        ),
    }
}

/// A path in a command shown to the user.
pub fn quoted(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    match text.contains(char::is_whitespace) {
        true => format!("\"{text}\""),
        false => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn a_person_has_a_terminal_both_ways_and_no_automation() {
        let none = |_: &str| false;
        assert!(person(true, true, &none));
        assert!(!person(false, true, &none), "input from a pipe");
        assert!(!person(true, false, &none), "the question can't be seen");
        for var in ["CI", "LUDIX_TOKEN"] {
            assert!(!person(true, true, &|k| k == var), "{var}");
        }
    }

    fn channel(extra: Value) -> ChannelInfo {
        let mut c = json!({"name": "live", "seq": 1, "release_id": "rel_1", "version": "2.0.6"});
        let more = extra.as_object().unwrap().clone();
        c.as_object_mut().unwrap().extend(more);
        serde_json::from_value(c).unwrap()
    }

    #[test]
    fn who_gets_a_version() {
        for (c, players) in [
            (json!({}), Players::All),
            (json!({"private": false, "everyone": true}), Players::All),
            (json!({"private": true}), Players::Private),
            (
                json!({"private": true, "everyone": true}),
                Players::Everyone,
            ),
            (
                json!({"private": true, "everyone": false}),
                Players::Invited,
            ),
        ] {
            assert_eq!(Players::of(&channel(c.clone())), players, "{c}");
        }
    }

    #[test]
    fn versions_name_the_systems_only_when_they_differ() {
        let build = |s: &str, r: &str, v: &str| json!({"system": s, "release_id": r, "version": v});
        let same = json!([
            build("windows", "rel_1", "2.0.6"),
            build("linux", "rel_1", "2.0.6")
        ]);
        for builds in [json!([]), same] {
            let c = channel(json!({ "builds": builds }));
            assert_eq!(versions(&c), ["live has 2.0.6"]);
        }
        let c = channel(json!({"builds": [
            build("windows", "rel_1", "2.0.6"),
            build("macos-arm64", "rel_0", "2.0.4"),
            build("macos-x64", "rel_0", "2.0.4"),
            build("linux", "rel_1", "2.0.6"),
        ]}));
        assert_eq!(
            versions(&c),
            [
                "live has 2.0.6",
                "  Windows, Linux  2.0.6",
                "  Mac             2.0.4",
            ]
        );
    }
}
