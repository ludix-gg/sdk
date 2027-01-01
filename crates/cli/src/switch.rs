//! `ldx switch`: the game and channel of a folder ([`crate::folders`]).

use std::path::Path;

use anyhow::{bail, Result};

use crate::everyday::{no_channel, versions, Game, Players};
use crate::folders::{key_of, Entry, Folders};
use crate::out::Out;
use crate::ui::{paint, Kind};

/// Remembers `channel` of `game` for the folder `dir`. The channel must exist.
pub async fn switch(
    game: &Game,
    channel: &str,
    dir: &Path,
    home: Option<&Path>,
    file: &Path,
    out: &dyn Out,
) -> Result<()> {
    let key = key_of(dir)?;
    let mut folders = Folders::load(file)?;
    let entry = Entry {
        project: game.id.clone(),
        channel: channel.to_string(),
        // The same game's builds are still where they were.
        sent: (folders.folders.get(&key))
            .filter(|e| e.project == game.id)
            .and_then(|e| e.sent.clone()),
    };
    folders.set(&key, home, entry)?; // refused before any request
    let all = game.api.list_channels().await?;
    let Some(c) = all.iter().find(|c| c.name == channel) else {
        return Err(no_channel(&game.name, channel, &all));
    };
    folders.save(file)?;
    let done = format!(
        "{}: this folder now uses {channel} ({})",
        game.name,
        Players::of(c).short()
    );
    out.say(&paint(Kind::Ok, &done));
    for line in versions(c) {
        out.say(&line);
    }
    Ok(())
}

/// `ldx switch --none`.
pub fn forget(dir: &Path, file: &Path, out: &dyn Out) -> Result<()> {
    let key = key_of(dir)?;
    let mut folders = Folders::load(file)?;
    if folders.folders.remove(&key).is_some() {
        folders.save(file)?;
        out.say("This folder has no remembered channel any more");
        return Ok(());
    }
    if let Some((above, e)) = folders.nearest(&key) {
        bail!(
            "this folder uses {} because {above} does. To forget it, run ldx switch --none there",
            e.channel
        );
    }
    out.say("This folder has no remembered channel");
    Ok(())
}
