//! `ldx sync` and `ldx verify`: the public CDN layout, or a private channel through `/play/v1` with the project token.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::api::Api;
use crate::endpoints::{API_URL, CDN_URL};
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::play::PlayFetcher;
use ludix_core::sign::PublicKey;
use ludix_core::sync::{
    sync, verify_install, FileProblem, Remote, SyncEvent, SyncOptions, SyncOutcome, VerifyResult,
};

pub struct RemoteArgs {
    pub project: String,
    pub public_key: String,
    pub channel: String,
    /// The project API token, when `ldx` has one for the project. With it, a private channel is read through
    /// `/play/v1`; without it, everything is read from the public CDN (where a private channel has no pointer).
    pub token: Option<String>,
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
    if let Some(token) = &a.token {
        let channels = Api::with_base(&ep.api, &a.project, token)
            .list_channels_if_allowed()
            .await?
            .unwrap_or_default();
        if channels.iter().any(|c| c.name == a.channel && c.private) {
            let api = reqwest::Url::parse(&ep.api)
                .with_context(|| format!("bad built-in API URL {:?}", ep.api))?;
            return Ok(Arc::new(
                PlayFetcher::with_token(api, token.clone()).for_channel(&a.project, &a.channel),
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

fn print_event(e: SyncEvent) {
    match e {
        SyncEvent::Checking => println!("checking for updates ..."),
        SyncEvent::Planned {
            download_files,
            download_bytes,
            delete,
        } => println!(
            "plan: download {download_files} file(s) ({download_bytes} bytes), delete {delete}"
        ),
        SyncEvent::Progress {
            done_bytes,
            total_bytes,
        } => println!("downloaded {done_bytes}/{total_bytes} bytes"),
        SyncEvent::Deleting(p) => println!("deleting {p}"),
        SyncEvent::Done => println!("done"),
    }
}

/// A stale pointer is not an error: nothing is changed and the caller exits 0.
pub async fn run_sync(a: &RemoteArgs, dir: &Path, repair: bool) -> Result<()> {
    run_sync_at(&Endpoints::built_in(), a, dir, repair).await
}

/// [`run_sync`] against `ep` (tests).
pub async fn run_sync_at(ep: &Endpoints, a: &RemoteArgs, dir: &Path, repair: bool) -> Result<()> {
    let remote = remote(ep, a).await?;
    let mut opts = SyncOptions::new(a.channel.clone());
    opts.full_repair = repair;
    match sync(&remote, dir, &opts, print_event).await? {
        SyncOutcome::UpToDate => println!("already up to date"),
        SyncOutcome::Updated {
            release_id,
            version,
        } => {
            println!("updated to {version} (release {release_id})")
        }
        SyncOutcome::StalePointer { seen, last } => {
            println!("note: channel pointer is stale (seq {seen} < last accepted {last}); nothing changed");
        }
    }
    Ok(())
}

pub async fn run_verify(a: &RemoteArgs, dir: &Path) -> Result<usize> {
    run_verify_at(&Endpoints::built_in(), a, dir).await
}

/// [`run_verify`] against `ep` (tests).
pub async fn run_verify_at(ep: &Endpoints, a: &RemoteArgs, dir: &Path) -> Result<usize> {
    verify_with(&remote(ep, a).await?, &a.channel, dir).await
}

/// Hashes every local file against the channel's release and downloads nothing.
/// Returns the number of missing or mismatched files (0 on a stale pointer).
pub async fn verify_with(remote: &Remote, channel: &str, dir: &Path) -> Result<usize> {
    let rep = match verify_install(remote, dir, &SyncOptions::new(channel)).await? {
        VerifyResult::Stale { seen, last } => {
            println!("note: channel pointer is stale (seq {seen} < last accepted {last}); nothing to verify against");
            return Ok(0);
        }
        VerifyResult::Verified(rep) => rep,
    };
    println!(
        "verifying {} against release {} (version {})",
        dir.display(),
        rep.release_id,
        rep.version
    );
    for (path, problem) in &rep.problems {
        let label = match problem {
            FileProblem::Missing => "missing",
            FileProblem::Mismatch => "mismatch",
        };
        println!("{label}: {path}");
    }
    for d in &rep.extra {
        println!("stale (would be removed): {d}");
    }
    let bad = rep.problems.len();
    if bad == 0 {
        println!("ok: all files match");
    } else {
        println!("{bad} file(s) missing or mismatched");
    }
    Ok(bad)
}
