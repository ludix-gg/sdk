//! Setting a channel and waiting on a promotion (a private release onto a public channel answers 202 and publishes
//! in the background), shared by `ldx channels set`, `ldx rollback` and `ldx push --channel`.

use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use ludix_core::system::{family, Family, MACOS, MACOS_X64};

use crate::api::{Api, ChannelChanged, ChannelInfo, ChannelSet, Refused, SetChannel};
use crate::out::Out;

/// How often and how long a wait polls the server.
#[derive(Debug, Clone, Copy)]
pub struct Wait {
    pub interval: Duration,
    pub timeout: Duration,
}

/// The verify wait's pace (`ldx push` after finalize); a promotion waits the same way.
pub const VERIFY_WAIT: Wait = Wait {
    interval: Duration::from_secs(2),
    timeout: Duration::from_secs(30 * 60),
};

/// Polling errors in a row before a wait gives up.
pub(crate) const MAX_POLL_ERRORS: u32 = 5;

/// The families `channel` serves another release than `release_id`, each with its version. A channel's builds of one
/// family are always from one release.
pub(crate) fn others<'a>(channel: &'a ChannelInfo, release_id: &str) -> Vec<(Family, &'a str)> {
    let mut out: Vec<(Family, &str)> = Vec::new();
    for b in channel.builds.iter().filter(|b| b.release_id != release_id) {
        if let Some(family) = family(&b.system) {
            if !out.iter().any(|(f, _)| *f == family) {
                out.push((family, &b.version));
            }
        }
    }
    out
}

/// The builds an Intel Mac takes.
const RUNS_ON_INTEL: [&str; 2] = [MACOS, MACOS_X64];

pub(crate) const NOT_FOR_INTEL: &str =
    "Players with an Intel Mac won't get this version: its Mac build is for Apple silicon only.";

/// Whether one of these builds is for players with an Intel Mac.
pub(crate) fn has_intel_mac<'a>(mut systems: impl Iterator<Item = &'a str>) -> bool {
    systems.any(|s| RUNS_ON_INTEL.contains(&s))
}

/// Whether players with an Intel Mac get `channel`'s versions. Asked before the channel is set, for [`say_who_stays`].
/// A list that can't be read counts as no: it only decides a note.
pub async fn serves_intel_macs(api: &Api, channel: &str) -> bool {
    (api.list_channels().await.unwrap_or_default().iter())
        .filter(|c| c.name == channel)
        .any(|c| has_intel_mac(c.builds.iter().map(|b| b.system.as_str())))
}

/// After `channel` was set to a release: a line for each system whose players stay on another version, because the
/// release has no build for them, and one for Intel Macs when they got the channel's versions (`served_intel_macs`)
/// and can't run the new one. The channel is set by then, so a list that can't be read is no error.
pub async fn say_who_stays(api: &Api, set: &ChannelSet, served_intel_macs: bool, out: &dyn Out) {
    let Ok(channels) = api.list_channels().await else {
        return;
    };
    // Someone else may have moved the channel since.
    let Some(channel) =
        (channels.iter()).find(|c| c.name == set.channel && c.release_id == set.release_id)
    else {
        return;
    };
    for (family, version) in others(channel, &set.release_id) {
        let name = family.title();
        out.warn(&format!(
            "{name} players stay on {version}. This version has no {name} build."
        ));
    }
    let new = || {
        (channel.builds.iter())
            .filter(|b| b.release_id == set.release_id)
            .map(|b| b.system.as_str())
    };
    // A new Mac build replaces every older one, also those for Intel.
    if served_intel_macs && new().any(|s| family(s) == Some(Family::Mac)) && !has_intel_mac(new()) {
        out.warn(NOT_FOR_INTEL);
    }
}

/// One `ldx channels` line: name (and label), seq, private, release, version, and the systems on another version.
pub fn channel_line(c: &ChannelInfo) -> String {
    let name = match &c.label {
        Some(label) => format!("{} ({label})", c.name),
        None => c.name.clone(),
    };
    let mut line = format!(
        "{name}  seq {}  private {}  {}  {}",
        c.seq,
        if c.private { "yes" } else { "no" },
        c.release_id,
        c.version.as_deref().unwrap_or_default()
    );
    for (family, version) in others(c, &c.release_id) {
        line += &format!("  {}: {version}", family.title());
    }
    line
}

/// Points `channel` at `release_id`. A 200 returns at once; a 202 (publishing) waits until the channel names the
/// release, see [`wait_for_channel`]. A refusal (409) is the server's text as it is ([`Refused`]).
pub async fn set_channel_and_wait(
    api: &Api,
    channel: &str,
    release_id: &str,
    wait: Wait,
    out: &dyn Out,
) -> Result<ChannelSet> {
    move_channel(api, channel, release_id, false, wait, out).await
}

/// [`set_channel_and_wait`]; with `only_forward`, never to a release older than the one the channel has.
pub(crate) async fn move_channel(
    api: &Api,
    channel: &str,
    release_id: &str,
    only_forward: bool,
    wait: Wait,
    out: &dyn Out,
) -> Result<ChannelSet> {
    match api.set_channel(channel, release_id, only_forward).await? {
        SetChannel::Set(set) => Ok(set),
        SetChannel::Publishing {
            channel,
            release_id,
        } => wait_for_channel(api, &channel, &release_id, wait, out).await,
    }
}

/// [`move_channel`], only if the channel's `seq` is still `expected_seq` (`None`: no check, for an older server). `None`
/// when it isn't: nothing was set. With the check, a lost answer is asked for again, as that can't undo anyone's change.
pub(crate) async fn move_unchanged(
    api: &Api,
    channel: &str,
    release_id: &str,
    only_forward: bool,
    expected_seq: Option<u64>,
    wait: Wait,
    out: &dyn Out,
) -> Result<Option<ChannelSet>> {
    let mut errors = 0;
    loop {
        let set = api.set_channel_expecting(channel, release_id, only_forward, expected_seq);
        match set.await {
            Ok(SetChannel::Set(set)) => return Ok(Some(set)),
            Ok(SetChannel::Publishing {
                channel,
                release_id,
            }) => {
                let set = wait_for_channel(api, &channel, &release_id, wait, out).await?;
                return Ok(Some(set));
            }
            Err(e) if e.is::<ChannelChanged>() => return Ok(None),
            Err(e) if expected_seq.is_some() && e.chain().any(|c| c.is::<reqwest::Error>()) => {
                errors += 1;
                if errors >= MAX_POLL_ERRORS {
                    return Err(e);
                }
                out.warn(&format!("warning: {e:#} (retrying)"));
                tokio::time::sleep(wait.interval).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Polls the channel list until `channel` names `release_id`, at the verify wait's pace. Each round also reads the
/// release: a `publish_error` stops the wait with that text as it is. Times out as the verify wait does.
pub async fn wait_for_channel(
    api: &Api,
    channel: &str,
    release_id: &str,
    wait: Wait,
    out: &dyn Out,
) -> Result<ChannelSet> {
    out.say(&format!("publishing {release_id} to {channel} ..."));
    let started = Instant::now();
    let mut errors = 0;
    loop {
        match round(api, channel, release_id).await {
            Ok(Some(set)) => {
                out.say("status: done");
                return Ok(set);
            }
            Ok(None) => errors = 0,
            Err(e) if e.downcast_ref::<Refused>().is_some() => return Err(e),
            Err(e) => {
                errors += 1;
                if errors >= MAX_POLL_ERRORS {
                    return Err(e.context("giving up polling the channel"));
                }
                out.warn(&format!("warning: {e:#} (retrying)"));
            }
        }
        if started.elapsed() > wait.timeout {
            bail!("timed out waiting for channel {channel} to publish {release_id}");
        }
        tokio::time::sleep(wait.interval).await;
    }
}

/// `Some` once the channel names the release; a [`Refused`] error once the release has a `publish_error`.
async fn round(api: &Api, channel: &str, release_id: &str) -> Result<Option<ChannelSet>> {
    let listed = api.list_channels().await?;
    if let Some(c) = listed
        .into_iter()
        .find(|c| c.name == channel && c.release_id == release_id)
    {
        return Ok(Some(ChannelSet {
            channel: c.name,
            seq: c.seq,
            release_id: c.release_id,
        }));
    }
    if let Some(error) = api.get_release(release_id).await?.publish_error {
        return Err(Refused(error).into());
    }
    Ok(None)
}
