//! `ldx releases finish`: publishes a version whose builds were pushed in parts (`ldx push --part`), and shows the ones
//! still waiting for it.

use std::path::PathBuf;

use anyhow::{anyhow, Result};
use ludix_core::system::{LINUX, MACOS, MACOS_ARM64, MACOS_X64, WINDOWS};

use crate::api::{Api, OpenVersion};
use crate::channels::Wait;
use crate::game_build::label;
use crate::out::Out;
use crate::push::{publish_and_set, read_notes, PUBLIC_HINT};
use crate::ui::render::size;

pub const STEPS: [&str; 2] = ["Finish version", "Publish"];

pub struct FinishArgs {
    pub version: String,
    /// Systems the version must have a build for.
    pub require: Vec<&'static str>,
    pub channel: Option<String>,
    pub private: bool,
    pub notes: Option<PathBuf>,
}

/// The system of a `--require` name: the names of `ldx push`'s flags.
pub fn system_of_flag(name: &str) -> Result<&'static str> {
    match name.trim() {
        "windows" => Ok(WINDOWS),
        "mac" => Ok(MACOS),
        "mac-arm64" => Ok(MACOS_ARM64),
        "mac-intel" => Ok(MACOS_X64),
        "linux" => Ok(LINUX),
        _ => Err(anyhow!(
            "use windows, mac, mac-arm64, mac-intel or linux, separated by commas"
        )),
    }
}

/// Run again for a version that is already finished (a repeated CI job), it waits and sets the channel all the same, but
/// never takes players back to an older version.
pub async fn finish(api: &Api, args: FinishArgs, wait: Wait, out: &dyn Out) -> Result<()> {
    out.step(STEPS[0]);
    let notes = args.notes.as_deref().map(read_notes).transpose()?;
    let channel = args.channel.as_deref();
    if !args.private && goes_public(api, &args.version, channel).await? {
        out.warn(PUBLIC_HINT);
    }
    let finished = api
        .finish_version(
            &args.version,
            &args.require,
            notes.as_deref(),
            args.private,
            channel,
        )
        .await?;
    if finished.already_finished && notes.is_some() {
        out.warn(&format!(
            "Version {0} was already finished, so its notes weren't changed. To change them: \
             ldx releases notes {0} --file FILE",
            args.version
        ));
    }
    out.done(Some(&format!("version {}", args.version)));
    out.step(STEPS[1]);
    publish_and_set(api, &finished.release_id, channel, true, wait, out).await
}

/// Whether finishing makes the version public in a project that also has private channels. A version that is already
/// finished isn't asked about again.
async fn goes_public(api: &Api, version: &str, channel: Option<&str>) -> Result<bool> {
    let private: Vec<String> = (api.list_channels().await?.into_iter())
        .filter(|c| c.private)
        .map(|c| c.name)
        .collect();
    if private.is_empty() || channel.is_some_and(|c| private.iter().any(|p| p == c)) {
        return Ok(false);
    }
    let open = api.list_open().await?;
    Ok((open.iter()).any(|v| v.version == version && v.visibility != "private"))
}

/// One `ldx releases list` line of a version that isn't finished.
pub fn open_line(v: &OpenVersion) -> String {
    let systems: Vec<&str> = v.systems.iter().map(|s| label(s)).collect();
    format!(
        "{}  {}  unfinished  {}  {}  deleted on {} unless it is finished",
        v.release_id,
        v.version,
        systems.join(", "),
        size(v.total_size),
        v.open_until.get(..10).unwrap_or(&v.open_until)
    )
}
