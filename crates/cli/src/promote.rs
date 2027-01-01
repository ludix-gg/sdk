//! `ldx promote beta live`: the version last set on one channel, set on another. Nothing is uploaded.

use anyhow::{bail, Result};

use crate::api::ChannelInfo;
use crate::channels::{move_unchanged, others, Wait};
use crate::diff::release_systems;
use crate::everyday::{has_now, no_channel, who_stays, Ask, Game, Players, CONTINUE};
use crate::out::Out;
use crate::ui::{paint, Kind};

pub struct Promote<'a> {
    pub from: &'a str,
    pub to: &'a str,
    /// `--yes`: show, don't ask.
    pub yes: bool,
}

/// How it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The channel has the version already.
    Nothing,
    /// The answer was no.
    Declined,
}

/// `ask` shows its text and reads the answer.
pub async fn promote(
    game: &Game,
    p: Promote<'_>,
    ask: Ask<'_>,
    wait: Wait,
    out: &dyn Out,
) -> Result<Outcome> {
    let (api, name) = (&game.api, p.to);
    if p.from == name {
        bail!("name two channels: the one that has the version, and the one that gets it");
    }
    let all = api.list_channels().await?;
    let find = |name: &str| {
        (all.iter().find(|c| c.name == name)).ok_or_else(|| no_channel(&game.name, name, &all))
    };
    let (from, to) = (find(p.from)?, find(name)?);
    // The version that is shown is the one that is set, also when `from` gets a newer one meanwhile.
    let release = api.get_release(&from.release_id).await?;
    let version = release.version.as_str();
    if to.release_id == release.release_id {
        out.say(&format!("{name} already has {version}. Nothing to do."));
        return Ok(Outcome::Nothing);
    }
    let checked = api.has_feature("expected_seq").await?;

    let mut lines = vec![format!(
        "{}: {version} from {} to {name}",
        game.name, from.name
    )];
    let players = Players::of(to);
    let gets = players.get(name, version, "right away");
    lines.push(match &to.version {
        Some(now) => format!("{name} has {now}. {gets}"),
        None => gets,
    });
    if release.visibility.as_deref() == Some("private") && !to.private {
        lines.push(format!(
            "{version} is private now. This makes its files public."
        ));
    }
    lines.extend(who_stays(to, &release_systems(&release), version));
    lines.extend(left_out(from, to));
    if p.yes {
        for line in &lines {
            out.say(line);
        }
    } else if !ask(&format!("{}\n{CONTINUE}", lines.join("\n")))? {
        return Ok(Outcome::Declined);
    }

    let seq = checked.then_some(to.seq);
    let set = move_unchanged(api, name, &release.release_id, true, seq, wait, out).await?;
    if set.is_none() {
        bail!(
            "{name} changed meanwhile: {}. Nothing was promoted. Look at it, then promote again",
            has_now(api, name).await
        );
    }
    out.say(&paint(Kind::Ok, &format!("{name} has {version}")));
    Ok(Outcome::Done)
}

/// The systems `from` serves from another version than its last one, when `to` has something else for them.
fn left_out(from: &ChannelInfo, to: &ChannelInfo) -> Vec<String> {
    let target = others(to, "");
    (others(from, &from.release_id).into_iter())
        .filter(|old| !target.contains(old))
        .map(|(family, version)| {
            format!(
                "Not included: {}, which is on {version} on {}.",
                family.title(),
                from.name
            )
        })
        .collect()
}
