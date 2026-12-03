//! `ldx sync` and `ldx verify` against the public CDN layout.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::endpoints::CDN_URL;
use ludix_core::fetch::HttpFetcher;
use ludix_core::sign::PublicKey;
use ludix_core::sync::{
    sync, verify_install, FileProblem, Remote, SyncEvent, SyncOptions, SyncOutcome, VerifyResult,
};

pub struct RemoteArgs {
    pub project: String,
    pub public_key: String,
    pub channel: String,
}

fn remote(a: &RemoteArgs) -> Result<Remote> {
    let url = reqwest::Url::parse(CDN_URL)
        .with_context(|| format!("bad built-in CDN URL {CDN_URL:?}"))?;
    Ok(Remote::new(
        Arc::new(HttpFetcher::new(url)),
        a.project.clone(),
        PublicKey::from_base64(&a.public_key).context("bad --public-key")?,
    ))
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
    let remote = remote(a)?;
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
    verify_with(&remote(a)?, &a.channel, dir).await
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
