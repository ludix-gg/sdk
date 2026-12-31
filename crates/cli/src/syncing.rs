//! `ldx sync` and `ldx verify`: the public CDN layout, or a private channel through `/play/v1` with the project token.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{bail, Context, Result};

use crate::api::Api;
use crate::endpoints::{API_URL, CDN_URL};
use crate::game_build::label;
use crate::out::Out;
use crate::ui;
use crate::ui::render::{count, size};
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::play::PlayFetcher;
use ludix_core::sign::PublicKey;
use ludix_core::state::LocalState;
use ludix_core::sync::{
    channel_systems, sync, verify_install, FileProblem, Remote, SyncEvent, SyncOptions,
    SyncOutcome, VerifyResult,
};
use ludix_core::system::{pick, runs_intel, Computer, WINDOWS};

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
/// computer, else the only one there is (a server that mirrors a game for another system).
async fn choose_system(
    remote: &Remote,
    channel: &str,
    dir: &Path,
    asked: Option<&'static str>,
    out: &dyn Out,
) -> Result<SyncOptions> {
    let offered = channel_systems(remote, channel).await?;
    let names: Vec<&str> = offered.iter().map(|s| label(s)).collect();
    let state = LocalState::load(dir)?;
    // Without a name it holds a Windows build: an older install, or one made on another system.
    let holds = (state.system.as_deref()).or(state.release_id.as_ref().map(|_| WINDOWS));
    let held = offered.iter().find(|s| Some(**s) == holds);
    let system = match (asked, held, offered.as_slice()) {
        (Some(s), ..) if offered.contains(&s) => s,
        (Some(s), ..) => bail!(
            "channel {channel} has no build for {}. It has: {}",
            label(s),
            names.join(", ")
        ),
        (None, Some(s), _) => s,
        (None, None, []) => bail!("channel {channel} has no build this version of ldx knows; run ldx upgrade"),
        (None, None, all) => match (pick(Computer::current(), all, runs_intel), all) {
            (Ok(s), _) => s,
            (Err(_), [only]) => only,
            (Err(_), _) => bail!(
                "channel {channel} has no build for this computer. It has: {}. Choose one with --system",
                names.join(", ")
            ),
        },
    };
    if offered != [WINDOWS] {
        out.say(&format!("build: {}", label(system)));
    }
    let mut opts = SyncOptions::new(channel);
    opts.system = Some(system.into());
    Ok(opts)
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
