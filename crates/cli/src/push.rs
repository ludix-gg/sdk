//! `ldx push`: scan, draft, upload missing blobs, finalize, optionally set a channel.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use bytes::Bytes;
use ludix_core::blob;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;

use crate::api::{Api, Part, UploadTarget};
use crate::config::Config;
use crate::scan::{read_source, scan, zip_config, ScannedFile, CONFIG_FILE};

pub const UPLOAD_CONCURRENCY: usize = 4;
/// Total blob bytes (raw size, per MiB) held in memory by in-flight uploads.
pub const MEMORY_BUDGET_MIB: u32 = 1024;
const MIB: u64 = 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const POLL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const MAX_POLL_ERRORS: u32 = 5;

/// Limits concurrent uploads by count and by total in-flight bytes. A blob
/// larger than the budget takes the whole budget and so runs alone.
#[derive(Clone)]
pub struct UploadLimiter {
    budget: u32,
    count: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
}

pub struct UploadPermit {
    _count: OwnedSemaphorePermit,
    _bytes: OwnedSemaphorePermit,
}

/// Memory permits for a blob of `size` bytes: one per MiB, at least 1, at most the budget.
pub fn weight(size: u64) -> u32 {
    size.div_ceil(MIB).clamp(1, MEMORY_BUDGET_MIB as u64) as u32
}

impl UploadLimiter {
    pub fn new(max_concurrent: usize, budget_mib: u32) -> UploadLimiter {
        UploadLimiter {
            budget: budget_mib,
            count: Arc::new(Semaphore::new(max_concurrent)),
            bytes: Arc::new(Semaphore::new(budget_mib as usize)),
        }
    }

    pub async fn acquire(&self, size: u64) -> UploadPermit {
        let w = weight(size).min(self.budget);
        let count = self.count.clone().acquire_owned().await.expect("open");
        let bytes = self
            .bytes
            .clone()
            .acquire_many_owned(w)
            .await
            .expect("open");
        UploadPermit {
            _count: count,
            _bytes: bytes,
        }
    }
}

pub struct PushArgs {
    pub input: PathBuf,
    pub version: String,
    pub channel: Option<String>,
    pub config: Option<PathBuf>,
    /// Markdown release notes file.
    pub notes: Option<PathBuf>,
}

/// Read a release notes file: UTF-8 Markdown (the server checks the length).
pub fn read_notes(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("cannot read the notes file {}", path.display()))?;
    String::from_utf8(bytes)
        .map_err(|_| anyhow!("the notes file {} is not UTF-8 text", path.display()))
}

fn load_config(args: &PushArgs) -> Result<Config> {
    if let Some(p) = &args.config {
        return Config::load(p);
    }
    if args.input.is_dir() {
        let default = args.input.join(CONFIG_FILE);
        if default.is_file() {
            return Config::load(&default);
        }
        Ok(Config::default())
    } else {
        Ok(zip_config(&args.input)?.unwrap_or_default())
    }
}

pub async fn push(api: &Api, args: PushArgs) -> Result<()> {
    let notes = args.notes.as_deref().map(read_notes).transpose()?;
    let cfg = load_config(&args)?;
    let files = {
        let (input, cfg) = (args.input.clone(), cfg.clone());
        tokio::task::spawn_blocking(move || scan(&input, &cfg)).await??
    };
    if files.is_empty() {
        bail!(
            "nothing to push: no files found in {}",
            args.input.display()
        );
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    println!("scanned {} files ({} bytes)", files.len(), total);

    let draft = api
        .create_release(
            &args.version,
            &files,
            cfg.remove.as_deref(),
            notes.as_deref(),
        )
        .await?;
    println!(
        "draft {} created, {} blob(s) to upload",
        draft.release_id,
        draft.missing.len()
    );

    let mut by_sha: BTreeMap<&str, &ScannedFile> = BTreeMap::new();
    for f in &files {
        by_sha.entry(f.sha256.as_str()).or_insert(f);
    }
    let limiter = UploadLimiter::new(UPLOAD_CONCURRENCY, MEMORY_BUDGET_MIB);
    let mut set = JoinSet::new();
    for sha in &draft.missing {
        let f = by_sha
            .get(sha.as_str())
            .ok_or_else(|| anyhow!("server asked for unknown blob {sha}"))?;
        let (api, input, f, limiter) = (
            api.clone(),
            args.input.clone(),
            (*f).clone(),
            limiter.clone(),
        );
        set.spawn(async move {
            let _permit = limiter.acquire(f.size).await;
            upload_blob(&api, &input, &f).await.map(|()| f.path)
        });
    }
    let mut first_err: Option<anyhow::Error> = None;
    while let Some(r) = set.join_next().await {
        match r {
            Ok(Ok(path)) => println!("uploaded {path}"),
            Ok(Err(e)) => {
                first_err.get_or_insert(e);
            }
            Err(e) => {
                first_err.get_or_insert(anyhow!("upload task failed: {e}"));
            }
        }
    }
    if let Some(e) = first_err {
        return Err(e);
    }

    api.finalize(&draft.release_id).await?;
    println!("finalizing {} ...", draft.release_id);
    let started = Instant::now();
    let mut last_status = String::new();
    let mut errors = 0;
    let info = loop {
        match api.get_release(&draft.release_id).await {
            Ok(info) => {
                errors = 0;
                if info.status != last_status {
                    println!("status: {}", info.status);
                    last_status = info.status.clone();
                }
                match info.status.as_str() {
                    "published" => break info,
                    "failed" => bail!(
                        "release {} failed: {}",
                        info.release_id,
                        info.error.as_deref().unwrap_or("unknown error")
                    ),
                    _ => {}
                }
            }
            Err(e) => {
                errors += 1;
                if errors >= MAX_POLL_ERRORS {
                    return Err(e.context("giving up polling the release status"));
                }
                eprintln!("warning: {e:#} (retrying)");
            }
        }
        if started.elapsed() > POLL_TIMEOUT {
            bail!(
                "timed out waiting for release {} to publish (last status: {last_status})",
                draft.release_id
            );
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    };

    if let Some(channel) = &args.channel {
        let set = api.set_channel(channel, &info.release_id).await?;
        println!("channel {} -> seq {}", set.channel, set.seq);
    }
    println!("release {} version {}", info.release_id, info.version);
    Ok(())
}

/// Reads and encodes one blob (per blob, so memory stays bounded), then uploads it.
/// The stored bytes live in a `Bytes`, so retries and parts are zero-copy slices.
async fn upload_blob(api: &Api, input: &Path, f: &ScannedFile) -> Result<()> {
    let (input_p, f2) = (input.to_path_buf(), f.clone());
    let (encoding, stored) = tokio::task::spawn_blocking(move || -> Result<_> {
        let data = read_source(&input_p, &f2)?;
        let (enc, stored) = blob::encode_owned(data);
        Ok((enc, Bytes::from(stored)))
    })
    .await??;
    let Some(target) = api
        .request_upload(&f.sha256, f.size, encoding, stored.len() as u64)
        .await
        .with_context(|| format!("upload of {}", f.path))?
    else {
        return Ok(()); // the server already holds a verified copy
    };
    match target {
        UploadTarget::Single { url } => {
            api.put_presigned(&url, stored)
                .await
                .with_context(|| format!("upload of {}", f.path))?;
        }
        UploadTarget::Multipart {
            upload_id,
            part_size,
            part_urls,
        } => {
            let chunk = part_size.max(1) as usize;
            let n_parts = stored.len().div_ceil(chunk);
            if n_parts > part_urls.len() {
                bail!(
                    "{}: server provided {} part URLs for {} parts",
                    f.path,
                    part_urls.len(),
                    n_parts
                );
            }
            let mut parts = Vec::with_capacity(n_parts);
            for (i, url) in part_urls.iter().take(n_parts).enumerate() {
                let data = stored.slice(i * chunk..((i + 1) * chunk).min(stored.len()));
                let etag = api
                    .put_presigned(url, data)
                    .await
                    .with_context(|| format!("upload of {} part {}", f.path, i + 1))?
                    .ok_or_else(|| anyhow!("{}: part {} returned no ETag", f.path, i + 1))?;
                parts.push(Part {
                    part_number: i as u32 + 1,
                    etag,
                });
            }
            api.complete_upload(&f.sha256, &upload_id, &parts)
                .await
                .with_context(|| format!("completing upload of {}", f.path))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn blocked(l: &UploadLimiter, size: u64) -> bool {
        tokio::time::timeout(Duration::from_millis(50), l.acquire(size))
            .await
            .is_err()
    }

    #[test]
    fn read_notes_needs_a_utf8_file() {
        let dir = tempfile::tempdir().unwrap();
        let ok = dir.path().join("notes.md");
        std::fs::write(&ok, "## שלום\n").unwrap();
        assert_eq!(read_notes(&ok).unwrap(), "## שלום\n");
        let bad = dir.path().join("bad.md");
        std::fs::write(&bad, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_notes(&bad)
            .unwrap_err()
            .to_string()
            .contains("not UTF-8"));
        let missing = dir.path().join("missing.md");
        assert!(read_notes(&missing)
            .unwrap_err()
            .to_string()
            .contains("cannot read the notes file"));
    }

    #[test]
    fn weight_is_per_mib_clamped() {
        assert_eq!(weight(0), 1);
        assert_eq!(weight(MIB), 1);
        assert_eq!(weight(MIB + 1), 2);
        assert_eq!(weight(10 * 1024 * MIB), MEMORY_BUDGET_MIB);
    }

    #[tokio::test]
    async fn limiter_caps_count() {
        let l = UploadLimiter::new(2, 100);
        let (a, _b) = (l.acquire(MIB).await, l.acquire(MIB).await);
        assert!(blocked(&l, MIB).await);
        drop(a);
        assert!(!blocked(&l, MIB).await);
    }

    #[tokio::test]
    async fn limiter_caps_bytes() {
        let l = UploadLimiter::new(4, 100);
        let _a = l.acquire(60 * MIB).await;
        assert!(blocked(&l, 60 * MIB).await);
        assert!(!blocked(&l, 40 * MIB).await);
    }

    #[tokio::test]
    async fn oversize_blob_runs_alone() {
        let l = UploadLimiter::new(4, 100);
        let big = l.acquire(500 * MIB).await;
        assert!(blocked(&l, MIB).await);
        drop(big);
        assert!(!blocked(&l, MIB).await);
    }
}
