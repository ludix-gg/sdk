//! `ldx push` without `--channel`, by a person, in a folder that remembers a channel: what it will do is shown, and agreed
//! to when all players would get the version. This comes before the scan, so the rest runs with nobody waiting.

use anyhow::{bail, Result};

use crate::everyday::{channel_gone, who_stays, Game, Players};
use crate::game_build::Input;
use crate::out::Out;
use crate::push::Agreed;

/// The question's last line.
pub const CONTINUE: &str = "Continue? [y/N] ";

pub struct Plan<'a> {
    /// The folder's channel.
    pub channel: &'a str,
    pub version: &'a str,
    pub input: &'a Input,
    /// `--yes`: show, don't ask.
    pub yes: bool,
}

/// `None`: the answer was no. `ask` shows its text and reads the answer.
pub async fn agree(
    game: &Game,
    plan: Plan<'_>,
    ask: &(dyn Fn(&str) -> Result<bool> + Sync),
    out: &dyn Out,
) -> Result<Option<Agreed>> {
    let version = plan.version;
    let all = game.api.list_channels().await?;
    let Some(channel) = all.iter().find(|c| c.name == plan.channel) else {
        return Err(channel_gone(&game.name, plan.channel, &all));
    };
    // The server refuses it too, but only after the question and the scan.
    let releases = game.api.list_releases().await?;
    if (releases.iter()).any(|r| r.version == version && r.status == "published") {
        bail!("version {version} is published already. Give this one another version");
    }
    let checked = game.api.has_feature("expected_seq").await?;

    let players = Players::of(channel);
    let gets = players.get(&channel.name, version, "as soon as it is ready");
    let mut lines = vec![
        format!("{}, channel {}", game.name, channel.name),
        match &channel.version {
            Some(now) => format!("{} has {now}. {gets}", channel.name),
            None => gets,
        },
    ];
    let systems: Vec<&str> = match plan.input {
        Input::Plain(_) => vec![ludix_core::system::WINDOWS],
        Input::Systems { builds, .. } => builds.iter().map(|(s, _)| *s).collect(),
    };
    lines.extend(who_stays(channel, &systems, "This push"));
    if players.asks() && !plan.yes {
        // All of it with the question, on stderr: stdout may go to a file.
        if !ask(&format!("{}\n{CONTINUE}", lines.join("\n")))? {
            return Ok(None);
        }
    } else {
        for line in &lines {
            out.say(line);
        }
    }
    Ok(Some(Agreed {
        seq: channel.seq,
        checked,
        flag: game.flag.clone(),
    }))
}
