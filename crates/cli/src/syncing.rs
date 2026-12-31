//! `ldx sync` and `ldx verify`: the public CDN layout, or a private channel through `/play/v1` with the project token.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{bail, Context, Result};

use crate::api::Api;
use crate::endpoints::{API_URL, CDN_URL};
use crate::game_build::{flag_of, label};
use crate::out::Out;
use crate::ui;
use crate::ui::render::{count, size};
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::play::PlayFetcher;
use ludix_core::sign::PublicKey;
use ludix_core::state::LocalState;
use ludix_core::sync::{
    channel_systems, sync, verify_install, ChannelSystems, FileProblem, Remote, SyncEvent,
    SyncOptions, SyncOutcome, VerifyResult,
};
use ludix_core::system::{family, pick, runs_intel, Computer, MACOS, WINDOWS};

/// The steps of `ldx sync` and `ldx verify`, as the live view lists them.
pub const STEP_CHECK: &str = "Check for updates";
pub const STEP_DOWNLOAD: &str = "Download files";
pub const STEP_DELETE: &str = "Remove old files";
pub const STEP_VERIFY: &str = "Check files";

pub struct RemoteArgs {
    pub project: String,
    pub public_key: String,
    pub channel: String,
    /// The project API token, when `ldx` has one for the project. With it, a private channel is read through
    /// `/play/v1`; without it, everything is read from the public CDN (where a private channel has no pointer).
    pub token: Option<String>,
    /// `--system`: the build to read (a name in [`ludix_core::system`]); see [`choose_system`].
    pub system: Option<&'static str>,
}

/// Where `sync` and `verify` read from. `ldx` always uses [`Endpoints::built_in`] (the build-time constants); tests
/// give local bases. Nothing in `ldx`'s arguments or environment reaches another value.
pub struct Endpoints {
    /// The API host: the channel list (`/v1`) and private channels (`/play/v1`). The token goes here only.
    pub api: String,
    /// The public CDN.
    pub cdn: String,
}

impl Endpoints {
    pub fn built_in() -> Endpoints {
        Endpoints {
            api: API_URL.to_string(),
            cdn: CDN_URL.to_string(),
        }
    }
}

/// With a token, the channel list says whether `a.channel` is private: then `/play/v1` with the token, otherwise the
/// CDN. A list that can't be read fails the command (a channel is never guessed public), except a 403: the token is
/// another project's (`LUDIX_TOKEN` for A, `--project B`), so this is the no-token case and the CDN is read
/// tokenless, where a private channel has no pointer and fails as missing.
async fn fetcher(ep: &Endpoints, a: &RemoteArgs) -> Result<Arc<dyn Fetcher>> {
    channel_fetcher(ep, &a.project, &a.channel, a.token.as_deref()).await
}

/// [`fetcher`] for `project`'s `channel`, with the project token if there is one (`ldx diff` too).
pub async fn channel_fetcher(
    ep: &Endpoints,
    project: &str,
    channel: &str,
    token: Option<&str>,
) -> Result<Arc<dyn Fetcher>> {
    if let Some(token) = token {
        let channels = Api::with_base(&ep.api, project, token)
            .list_channels_if_allowed()
            .await?
            .unwrap_or_default();
        if channels.iter().any(|c| c.name == channel && c.private) {
            let api = reqwest::Url::parse(&ep.api)
                .with_context(|| format!("bad built-in API URL {:?}", ep.api))?;
            return Ok(Arc::new(
                PlayFetcher::with_token(api, token.to_string()).for_channel(project, channel),
            ));
        }
    }
    let url = reqwest::Url::parse(&ep.cdn)
        .with_context(|| format!("bad built-in CDN URL {:?}", ep.cdn))?;
    Ok(Arc::new(HttpFetcher::new(url)))
}

async fn remote(ep: &Endpoints, a: &RemoteArgs) -> Result<Remote> {
    let key = PublicKey::from_base64(&a.public_key).context("bad --public-key")?;
    Ok(Remote::new(fetcher(ep, a).await?, a.project.clone(), key))
}

/// Shows a sync's events as steps: "Check for updates", then "Download files" and "Remove old files" when there is
/// anything to do. Plain mode prints the lines ldx always printed, the download progress every few seconds and the
/// deleted files with `--verbose`.
fn on_event(out: &dyn Out, in_delete: &AtomicBool, e: SyncEvent) {
    match e {
        // The step started before the remote was read.
        SyncEvent::Checking => out.say("checking for updates ..."),
        SyncEvent::Planned {
            download_files,
            download_bytes,
            delete,
        } => {
            out.say(&format!(
                "plan: download {download_files} file(s) ({download_bytes} bytes), delete {delete}"
            ));
            out.done(Some(&format!(
                "{} to download ({}), {} to delete",
                count(download_files as u64),
                size(download_bytes),
                count(delete as u64)
            )));
            if download_files > 0 {
                out.step(STEP_DOWNLOAD);
                out.progress(&format!("{} / {}", size(0), size(download_bytes)));
            }
        }
        SyncEvent::Progress {
            done_bytes,
            total_bytes,
        } => out.progress(&format!("{} / {}", size(done_bytes), size(total_bytes))),
        SyncEvent::Deleting(p) => {
            if !in_delete.swap(true, Ordering::Relaxed) {
                out.step(STEP_DELETE);
            }
            out.item(&p, &format!("deleting {p}"));
        }
        SyncEvent::Done => {
            out.done(None);
            out.say("done");
        }
    }
}

/// Which of the channel's builds `dir` gets: the one asked for, else the one `dir` holds, else the best for this
/// computer, else the only one there is (a server that mirrors a game for another system). A folder that holds a game
/// never changes to another system's.
async fn choose_system(
    remote: &Remote,
    channel: &str,
    dir: &Path,
    asked: Option<&'static str>,
    out: &dyn Out,
) -> Result<SyncOptions> {
    let ChannelSystems {
        seq,
        systems: offered,
    } = channel_systems(remote, channel).await?;
    let state = LocalState::load(dir)?;
    // Without a name it holds a Windows build: an older install, or one made on another system.
    let holds = (state.system.as_deref()).or(state.release_id.as_ref().map(|_| WINDOWS));
    let mut opts = SyncOptions::new(channel);
    if state.last_seq.get(channel).is_some_and(|&last| seq < last) {
        // An old copy of the pointer says nothing about what the channel has now. The sync itself says it is old.
        opts.system = Some(asked.or(holds).unwrap_or(WINDOWS).to_string());
        return Ok(opts);
    }
    let system = pick_system(channel, &offered, holds, asked, is_empty(dir))?;
    if offered != [WINDOWS] {
        out.say(&format!("build: {}", label(system)));
    }
    opts.system = Some(system.to_string());
    Ok(opts)
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none())
}

fn pick_system(
    channel: &str,
    offered: &[&'static str],
    holds: Option<&str>,
    asked: Option<&'static str>,
    empty: bool,
) -> Result<&'static str> {
    let has = || {
        let named: Vec<String> = (offered.iter())
            .map(|s| format!("{} ({})", label(s), flag_of(s)))
            .collect();
        named.join(", ")
    };
    if let Some(s) = asked {
        if !offered.contains(&s) {
            bail!(
                "channel {channel} has no build for {}. It has: {}",
                label(s),
                has()
            );
        }
        if let Some(h) = holds.filter(|h| family(h) != family(s)) {
            bail!(
                "this folder holds the {} build of the game, not the {} one; use another folder",
                label(h),
                label(s)
            );
        }
        return Ok(s);
    }
    if offered.is_empty() {
        bail!("channel {channel} has no build this version of ldx knows; run ldx upgrade");
    }
    let best = || pick(Computer::current(), offered, runs_intel).ok();
    if let Some(h) = holds {
        if let Some(s) = offered.iter().find(|s| **s == h) {
            return Ok(s);
        }
        // One Mac build for every Mac takes the place of two, and the other way around on a Mac.
        if family(h) == family(MACOS) {
            if offered.contains(&MACOS) {
                return Ok(MACOS);
            }
            if let Some(s) = best().filter(|s| h == MACOS && family(s) == family(MACOS)) {
                return Ok(s);
            }
        }
        let family_offered = offered.iter().any(|s| family(s) == family(h));
        bail!(
            "this folder holds the {} build of the game, and channel {channel} has no such build. It has: {}. {}",
            label(h),
            has(),
            match family_offered {
                true => "Choose one with --system",
                false => "For one of these, use another folder",
            }
        );
    }
    let Some(s) = best() else {
        return match offered {
            [only] => Ok(only),
            _ => bail!(
                "channel {channel} has no build for this computer. It has: {}. Choose one with --system",
                has()
            ),
        };
    };
    // Files without a state: a first sync that was interrupted (one of a Windows build leaves no note of it), or a copy
    // that ldx didn't make. Always the Windows build before there were others.
    if !empty && s != WINDOWS && offered.contains(&WINDOWS) {
        bail!(
            "this folder already has files in it, and ldx can't tell which build they are from. The channel has: {}. \
             Choose one with --system",
            has()
        );
    }
    Ok(s)
}

/// A stale pointer is not an error: nothing is changed and the caller exits 0.
pub async fn run_sync(a: &RemoteArgs, dir: &Path, repair: bool) -> Result<()> {
    run_sync_at(&Endpoints::built_in(), a, dir, repair).await
}

/// [`run_sync`] against `ep` (tests).
pub async fn run_sync_at(ep: &Endpoints, a: &RemoteArgs, dir: &Path, repair: bool) -> Result<()> {
    let out = ui::out();
    out.step(STEP_CHECK);
    let remote = remote(ep, a).await?;
    let mut opts = choose_system(&remote, &a.channel, dir, a.system, out.as_ref()).await?;
    opts.full_repair = repair;
    let in_delete = AtomicBool::new(false);
    let outcome = sync(&remote, dir, &opts, |e| {
        on_event(out.as_ref(), &in_delete, e)
    })
    .await?;
    out.done(None);
    match outcome {
        SyncOutcome::UpToDate => out.result(&ui::paint(ui::Kind::Ok, "already up to date")),
        SyncOutcome::Updated {
            release_id,
            version,
        } => out.result(&ui::paint(
            ui::Kind::Ok,
            &format!("updated to {version} (release {release_id})"),
        )),
        SyncOutcome::StalePointer { seen, last } => out.result(&ui::paint(
            ui::Kind::Note,
            &format!("note: channel pointer is stale (seq {seen} < last accepted {last}); nothing changed"),
        )),
    }
    Ok(())
}

pub async fn run_verify(a: &RemoteArgs, dir: &Path) -> Result<usize> {
    run_verify_at(&Endpoints::built_in(), a, dir).await
}

/// [`run_verify`] against `ep` (tests).
pub async fn run_verify_at(ep: &Endpoints, a: &RemoteArgs, dir: &Path) -> Result<usize> {
    verify_with(&remote(ep, a).await?, &a.channel, dir, a.system).await
}

/// Hashes every local file against the channel's release and downloads nothing.
/// Returns the number of missing or mismatched files (0 on a stale pointer).
pub async fn verify_with(
    remote: &Remote,
    channel: &str,
    dir: &Path,
    system: Option<&'static str>,
) -> Result<usize> {
    let out = ui::out();
    out.step(STEP_VERIFY);
    let opts = choose_system(remote, channel, dir, system, out.as_ref()).await?;
    let rep = match verify_install(remote, dir, &opts).await? {
        VerifyResult::Stale { seen, last } => {
            out.done(Some("nothing to verify against"));
            out.result(&ui::paint(
                ui::Kind::Note,
                &format!("note: channel pointer is stale (seq {seen} < last accepted {last}); nothing to verify against"),
            ));
            return Ok(0);
        }
        VerifyResult::Verified(rep) => rep,
    };
    out.done(Some(&match rep.problems.len() {
        0 => format!("all match release {}", rep.version),
        n => format!("{} missing or mismatched", count(n as u64)),
    }));
    out.result(&format!(
        "verifying {} against release {} (version {})",
        dir.display(),
        rep.release_id,
        rep.version
    ));
    for (path, problem) in &rep.problems {
        let label = match problem {
            FileProblem::Missing => "missing",
            FileProblem::Mismatch => "mismatch",
        };
        out.result(&format!("{}: {path}", ui::paint(ui::Kind::Bad, label)));
    }
    for d in &rep.extra {
        out.result(&format!(
            "{} {d}",
            ui::paint(ui::Kind::Note, "stale (would be removed):")
        ));
    }
    let bad = rep.problems.len();
    if bad == 0 {
        out.result(&ui::paint(ui::Kind::Ok, "ok: all files match"));
    } else {
        out.result(&ui::paint(
            ui::Kind::Bad,
            &format!("{bad} file(s) missing or mismatched"),
        ));
    }
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludix_core::system::{LINUX, MACOS_ARM64, MACOS_X64};

    fn held(offered: &[&'static str], holds: &str) -> Result<&'static str, String> {
        pick_system("live", offered, Some(holds), None, false).map_err(|e| e.to_string())
    }

    #[test]
    fn a_folder_never_changes_to_another_system() {
        for (offered, holds) in [
            (&[LINUX][..], WINDOWS),
            (&[MACOS], WINDOWS),
            (&[MACOS, LINUX], WINDOWS),
            (&[WINDOWS], LINUX),
            (&[WINDOWS, LINUX], MACOS),
        ] {
            let e = held(offered, holds).unwrap_err();
            assert!(
                e.ends_with("use another folder"),
                "{holds} {offered:?}: {e}"
            );
            for asked in offered {
                let e = pick_system("live", offered, Some(holds), Some(asked), false).unwrap_err();
                assert!(e.to_string().ends_with("use another folder"), "{e}");
            }
        }
        assert_eq!(held(&[WINDOWS, MACOS, LINUX], WINDOWS), Ok(WINDOWS));
    }

    #[test]
    fn a_mac_build_that_was_split_or_joined() {
        assert_eq!(held(&[WINDOWS, MACOS, LINUX], MACOS_ARM64), Ok(MACOS));
        assert_eq!(held(&[WINDOWS, MACOS], MACOS_X64), Ok(MACOS));
        let split = [WINDOWS, MACOS_ARM64, MACOS_X64, LINUX];
        let got = held(&split, MACOS);
        if cfg!(target_os = "macos") {
            assert_eq!(family(got.unwrap()), family(MACOS));
        } else {
            let e = got.unwrap_err();
            assert!(
                e.contains("Mac (Apple silicon) (mac-arm64), Mac (Intel) (mac-intel)"),
                "{e}"
            );
            assert!(e.ends_with("Choose one with --system"), "{e}");
        }
        // Never the other kind of Mac's by itself.
        assert!(held(&[WINDOWS, MACOS_ARM64], MACOS_X64).is_err());
        assert_eq!(
            pick_system("live", &split, Some(MACOS), Some(MACOS_X64), false).unwrap(),
            MACOS_X64
        );
    }

    #[test]
    fn files_that_no_sync_noted_are_not_mixed_with_another_build() {
        let all = [WINDOWS, MACOS, LINUX];
        let own = pick(Computer::current(), &all, runs_intel).unwrap();
        assert_eq!(pick_system("live", &all, None, None, true).unwrap(), own);
        let got = pick_system("live", &all, None, None, false);
        match own == WINDOWS {
            true => assert_eq!(got.unwrap(), WINDOWS),
            false => assert!(got.unwrap_err().to_string().contains("already has files")),
        }
        assert_eq!(
            pick_system("live", &all, None, Some(WINDOWS), false).unwrap(),
            WINDOWS
        );
    }
}
