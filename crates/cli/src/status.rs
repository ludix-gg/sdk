//! `ldx status`: the folder's game and channel, the version the channel has, and what changed here since. It is
//! `ldx diff` with a shorter report; it changes nothing on the server.

use std::path::PathBuf;

use anyhow::Result;

use crate::api::ChannelInfo;
use crate::diff::{self, DiffArgs, Label, Report, Reports};
use crate::everyday::{channel_gone, quoted, versions, Game, Players};
use crate::folders::Entry;
use crate::game_build::{flag_of, label, Input};
use crate::out::Out;
use crate::syncing::Endpoints;
use crate::ui::render::{count, size};
use crate::ui::{paint, Kind};

pub const STEPS: [&str; 2] = [diff::STEPS[0], diff::STEPS[1]];

/// How many files of each kind are named.
const SHOWN: usize = 10;

/// The build to compare.
pub struct Build {
    pub input: Input,
    pub config: Option<PathBuf>,
}

/// `entry`: what the folder remembers for `game`. `build`: the one named, or the one of the last push from here.
pub async fn status(
    ep: &Endpoints,
    game: &Game,
    entry: Option<&Entry>,
    build: Option<Build>,
    hash_cache: Option<PathBuf>,
    out: &dyn Out,
) -> Result<()> {
    let channels = game.api.list_channels().await?;
    let Some(entry) = entry else {
        return no_entry(game, &channels, build, out);
    };
    let Some(channel) = channels.iter().find(|c| c.name == entry.channel) else {
        return Err(channel_gone(&game.name, &entry.channel, &channels));
    };
    out.result(&format!(
        "{}, channel {} ({})",
        game.name,
        channel.name,
        Players::of(channel).short()
    ));
    for line in versions(channel) {
        out.result(&line);
    }
    for v in game.api.list_open().await? {
        let systems: Vec<&str> = v.systems.iter().map(|s| label(s)).collect();
        out.result(&format!(
            "{} isn't finished yet ({})",
            v.version,
            systems.join(", ")
        ));
    }
    out.result("");
    let Some(build) = build else {
        out.result("To see what changed, name the build: ldx status ./Game");
        return Ok(());
    };
    let args = DiffArgs {
        project: game.id.clone(),
        token: Some(game.token.clone()),
        public_key: None,
        channel: channel.name.clone(),
        config: build.config.clone(),
        json: false,
        verbose: false,
        rehash: false,
        hash_cache,
    };
    let reports = diff::compare_builds(ep, &args, &build.input, out).await?;
    let list = match reports {
        Reports::One(r) => vec![*r],
        Reports::Systems { list, .. } => list,
    };
    // A system that only the channel has isn't a change: this build is for the others.
    let differs = list.iter().any(|r| r.diff.differs());
    for r in &list {
        for line in lines(r, &channel.name) {
            out.result(&line);
        }
    }
    if differs {
        out.result("");
        out.result(&format!(
            "For every detail: {}",
            diff_command(&build, &channel.name, &game.flag)
        ));
    }
    Ok(())
}

/// The game's channels, and how to use one here.
fn no_entry(
    game: &Game,
    channels: &[ChannelInfo],
    build: Option<Build>,
    out: &dyn Out,
) -> Result<()> {
    if let Some(build) = build {
        let example = channels.first().map_or("live", |c| c.name.as_str());
        anyhow::bail!(
            "this folder has no channel to compare with. Choose one with ldx switch, or name it: {}",
            diff_command(&build, example, &game.flag)
        );
    }
    out.result(&format!(
        "{}. This folder has no channel of its own",
        game.name
    ));
    for c in channels {
        let mut lines = versions(c).into_iter();
        let first = lines.next().unwrap_or_default();
        out.result(&format!("  {first} ({})", Players::of(c).short()));
        for line in lines {
            out.result(&format!("  {line}"));
        }
    }
    out.result(&match channels.first() {
        Some(c) => format!(
            "To use one of them here: ldx switch {}{}",
            c.name, game.flag
        ),
        None => "It has no channels yet. The first push to one makes it: ldx push ./Game --version VERSION \
                 --channel live"
            .to_string(),
    });
    Ok(())
}

/// The `ldx diff` that compares the same build.
fn diff_command(build: &Build, channel: &str, flag: &str) -> String {
    let mut c = "ldx diff".to_string();
    match &build.input {
        Input::Plain(path) => c += &format!(" {}", quoted(path)),
        Input::Systems { builds, common } => {
            for (system, path) in builds {
                c += &format!(" --{} {}", flag_of(system), quoted(path));
            }
            if let Some(path) = common {
                c += &format!(" --common {}", quoted(path));
            }
        }
    }
    if let Some(path) = &build.config {
        c += &format!(" --config {}", quoted(path));
    }
    format!("{c} --channel {channel}{flag}")
}

/// One system's comparison.
fn lines(r: &Report, channel: &str) -> Vec<String> {
    let d = &r.diff;
    let here = match &r.new {
        Label::Folder(path) => path.as_str(),
        _ => label(&r.system),
    };
    let with = match &r.old {
        Label::Channel { version, .. } | Label::Release { version, .. } => {
            format!("compared with {version}")
        }
        Label::NoBuild { system, .. } => {
            let files = count(d.added.len() as u64);
            return vec![format!(
                "{here}: {channel} has no {} build yet. All {files} files are new",
                label(system)
            )];
        }
        Label::EmptyChannel(_) | Label::Folder(_) => {
            let files = count(d.added.len() as u64);
            return vec![format!(
                "{here}: {channel} has no version yet. All {files} files are new"
            )];
        }
    };
    if !d.differs() {
        return vec![format!("{here} {with}: nothing changed")];
    }
    let mut out = vec![format!("{here} {with}")];
    let mut names = |kind: Kind, mark: &str, all: Vec<String>| {
        for name in all.iter().take(SHOWN) {
            out.push(format!("  {} {name}", paint(kind, mark)));
        }
        if all.len() > SHOWN {
            let more = count((all.len() - SHOWN) as u64);
            out.push(format!("  {} and {more} more", paint(kind, mark)));
        }
    };
    let changed = (d.changed.iter())
        .map(|(old, new)| match old.size == new.size {
            true => format!("{}  {}", new.path, size(new.size)),
            false => format!("{}  {} (was {})", new.path, size(new.size), size(old.size)),
        })
        .collect();
    names(Kind::Note, "~", changed);
    let added = d.added.iter();
    names(
        Kind::Ok,
        "+",
        added
            .map(|e| format!("{}  {}", e.path, size(e.size)))
            .collect(),
    );
    names(
        Kind::Bad,
        "-",
        d.removed.iter().map(|e| e.path.clone()).collect(),
    );
    let files = d.changed.len() + d.added.len() + d.removed.len();
    let other = d.policy.len()
        + d.exec.len()
        + d.links_added.len()
        + d.links_changed.len()
        + d.links_removed.len()
        + d.remove_added.len()
        + d.remove_dropped.len();
    let mut sum = format!(
        "  {} {}, {} {} the same",
        count(files as u64),
        if files == 1 {
            "file differs"
        } else {
            "files differ"
        },
        count(d.unchanged.len() as u64),
        if d.unchanged.len() == 1 { "is" } else { "are" },
    );
    if other > 0 {
        sum += &format!(
            ". {} {} in links, permissions or ludix.toml rules",
            count(other as u64),
            if other == 1 { "change" } else { "changes" }
        );
    }
    out.push(sum);
    out
}
