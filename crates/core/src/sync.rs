//! The client sync engine (spec 5.5). Holds no global state: every call is
//! independent, so several projects can sync concurrently in one process.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::task::JoinSet;

use crate::blob;
use crate::cancel::{check_cancel, CancelToken};
use crate::fetch::Fetcher;
use crate::fsio::{Fs, RealFs};
use crate::hash::sha256_bytes;
use crate::model::{FileEntry, Manifest, Pointer, Policy};
use crate::paths::{fold, validate_file_path, validate_remove_path};
use crate::plan::build_plan;
use crate::sign::{verify, PublicKey};
use crate::state::{mtime_ns, FileRecord, InstallLock, LocalState};
use crate::tmp::{is_part_name, part_path};
use crate::CoreError;

/// Where and how to fetch one project's releases.
pub struct Remote {
    pub fetcher: Arc<dyn Fetcher>,
    pub project_id: String,
    pub public_key: PublicKey,
    /// Waits between refetches when the pointer's signature does not verify
    /// (the CDN can briefly serve the new pointer with the old `.sig`, or the
    /// reverse). One entry per retry; empty disables retrying.
    pub pointer_retry_delays: Vec<Duration>,
}

/// Default pointer refetch schedule: 5 retries over about 87 s, which outlasts
/// the 60 s edge cache of the pointer and its `.sig`.
pub const POINTER_RETRY_SECS: [u64; 5] = [2, 5, 10, 20, 50];

impl Remote {
    pub fn new(fetcher: Arc<dyn Fetcher>, project_id: String, public_key: PublicKey) -> Remote {
        Remote {
            fetcher,
            project_id,
            public_key,
            pointer_retry_delays: POINTER_RETRY_SECS
                .iter()
                .map(|&s| Duration::from_secs(s))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOptions {
    pub channel: String,
    /// Hash every file instead of trusting size + mtime.
    pub full_repair: bool,
    /// Most blob downloads at once (default [`DEFAULT_CONCURRENCY`]; 0 is treated as 1). Many small files go in
    /// parallel; large ones are held back by [`SyncOptions::max_bytes_in_flight`].
    pub concurrency: usize,
    /// Most bytes of large blobs (over [`SMALL_BLOB`]) being downloaded at once (default [`DEFAULT_BYTES_IN_FLIGHT`]),
    /// so large files don't swamp a slow connection, memory or the disk. A blob larger than this still downloads, as
    /// the only large one; small blobs keep going beside it.
    pub max_bytes_in_flight: u64,
    /// Checked between steps and before every blob is written.
    pub cancel: Option<CancelToken>,
    /// Sibling installs of the same project (for example the live install, when syncing a Beta channel) to copy
    /// unchanged files from instead of downloading them. Each is read-only to us: its `.ludix/state.json` names the
    /// candidates, size + mtime must still match on disk, and the copy is hashed before it is used. Empty by default.
    pub seed_from: Vec<PathBuf>,
}

/// Default [`SyncOptions::concurrency`].
pub const DEFAULT_CONCURRENCY: usize = 32;
/// Default [`SyncOptions::max_bytes_in_flight`]: 256 MiB, so two blobs of up to 128 MiB download side by side (a
/// blob is held in memory until it is checked and written).
pub const DEFAULT_BYTES_IN_FLIGHT: u64 = 256 * 1024 * 1024;
/// Blobs up to this size are limited only by [`SyncOptions::concurrency`]: 1 MiB ([`crate::fetch::LARGE_BLOB`]).
pub const SMALL_BLOB: u64 = crate::fetch::LARGE_BLOB;

impl SyncOptions {
    pub fn new(channel: impl Into<String>) -> SyncOptions {
        SyncOptions {
            channel: channel.into(),
            full_repair: false,
            concurrency: DEFAULT_CONCURRENCY,
            max_bytes_in_flight: DEFAULT_BYTES_IN_FLIGHT,
            cancel: None,
            seed_from: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    Checking,
    Planned {
        download_files: usize,
        download_bytes: u64,
        delete: usize,
    },
    /// Bytes are blob (transfer) sizes.
    Progress {
        done_bytes: u64,
        total_bytes: u64,
    },
    Deleting(String),
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    UpToDate,
    Updated {
        release_id: String,
        version: String,
    },
    /// The pointer's `seq` is lower than the last accepted one; nothing was changed.
    StalePointer {
        seen: u64,
        last: u64,
    },
}

/// Syncs `install` to the release the channel pointer names.
pub async fn sync(
    remote: &Remote,
    install: &Path,
    opts: &SyncOptions,
    on_event: impl Fn(SyncEvent) + Send + Sync,
) -> Result<SyncOutcome, CoreError> {
    sync_with_fs(remote, install, opts, Arc::new(RealFs), on_event).await
}

pub(crate) async fn sync_with_fs(
    remote: &Remote,
    install: &Path,
    opts: &SyncOptions,
    fs: Arc<dyn Fs>,
    on_event: impl Fn(SyncEvent) + Send + Sync,
) -> Result<SyncOutcome, CoreError> {
    on_event(SyncEvent::Checking);
    check_id("project_id", &remote.project_id)?;
    check_id("channel", &opts.channel)?;
    let install_owned = install.to_path_buf();
    let _lock = blocking(move || InstallLock::acquire(&install_owned)).await?;
    check_cancel(&opts.cancel)?;
    let mut state = LocalState::load(install)?;

    // 1. Pointer: verify, check identity, apply the seq rule.
    let last = state.last_seq.get(&opts.channel).copied();
    let pointer = fetch_pointer(remote, &opts.channel).await?;
    check_cancel(&opts.cancel)?;
    if let Some(last) = last {
        if pointer.seq < last {
            return Ok(SyncOutcome::StalePointer {
                seen: pointer.seq,
                last,
            });
        }
    }

    // 2. Same release and the quick check finds nothing to do.
    if !opts.full_repair
        && state.release_id.as_deref() == Some(pointer.release_id.as_str())
        && quick_check(install, &state)
    {
        if last != Some(pointer.seq) {
            state.last_seq.insert(opts.channel.clone(), pointer.seq);
            state.save(install)?;
        }
        on_event(SyncEvent::Done);
        return Ok(SyncOutcome::UpToDate);
    }

    // 3. Manifest: verify, pin to the pointer, check identity.
    let manifest = fetch_manifest(remote, &pointer).await?;
    check_cancel(&opts.cancel)?;

    // 4. Plan (hashes files: run off the async threads).
    let plan = {
        let (install, manifest, state) = (install.to_path_buf(), manifest.clone(), state.clone());
        let full = opts.full_repair;
        blocking(move || build_plan(&install, &manifest, &state, full)).await?
    };
    let total_bytes: u64 = plan.download.iter().map(|f| f.blob.size).sum();
    on_event(SyncEvent::Planned {
        download_files: plan.download.len(),
        download_bytes: total_bytes,
        delete: plan.delete.len(),
    });
    check_cancel(&opts.cancel)?;

    // 5. Sweep part files left by an interrupted run, then download.
    {
        let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
        for f in &plan.download {
            if let Some(parent) = join_rel(install, &f.path)?.parent() {
                dirs.insert(parent.to_path_buf());
            }
        }
        // A manifest file may itself look like a part file; never sweep those.
        let mut protected: BTreeSet<String> = BTreeSet::new();
        for f in &manifest.files {
            protected.insert(fold(&join_rel(install, &f.path)?.to_string_lossy()));
        }
        let fs = fs.clone();
        blocking(move || sweep_part_files(&*fs, &dirs, &protected)).await?;
    }
    // Copy what sibling installs already have. Seeded files count toward progress like downloaded ones
    // (their blob size is added to `done_bytes`; `total_bytes` stays the whole plan).
    let mut download = plan.download;
    let mut seeded_bytes = 0u64;
    if !opts.seed_from.is_empty() && !download.is_empty() {
        let (install, seeds, fs, cancel) = (
            install.to_path_buf(),
            opts.seed_from.clone(),
            fs.clone(),
            opts.cancel.clone(),
        );
        let files = std::mem::take(&mut download);
        let (rest, bytes) =
            blocking(move || seed_files(&*fs, &install, &seeds, files, &cancel)).await?;
        download = rest;
        seeded_bytes = bytes;
        if seeded_bytes > 0 {
            on_event(SyncEvent::Progress {
                done_bytes: seeded_bytes,
                total_bytes,
            });
        }
        check_cancel(&opts.cancel)?;
    }
    // Let the fetcher resolve every blob it is about to be asked for in one go (private channels
    // ask the server for download URLs here). Seeded blobs are not among them.
    if !download.is_empty() {
        let rels: Vec<String> = download
            .iter()
            .map(|f| format!("p/{}/blobs/{}", remote.project_id, f.sha256))
            .collect();
        remote.fetcher.prepare(&rels).await?;
        check_cancel(&opts.cancel)?;
    }
    download_all(
        remote,
        install,
        download,
        opts.concurrency,
        opts.max_bytes_in_flight,
        &fs,
        seeded_bytes,
        total_bytes,
        &opts.cancel,
        &on_event,
    )
    .await?;

    // 6. Delete.
    for d in plan.delete {
        check_cancel(&opts.cancel)?;
        on_event(SyncEvent::Deleting(d.clone()));
        let (fs, install) = (fs.clone(), install.to_path_buf());
        blocking(move || delete_one(&*fs, &install, &d)).await?;
    }

    // 7. State last.
    let (release_id, version) = (manifest.release_id.clone(), manifest.version.clone());
    {
        let install = install.to_path_buf();
        let channel = opts.channel.clone();
        blocking(move || {
            let mut files = BTreeMap::new();
            for f in &manifest.files {
                let meta = std::fs::metadata(join_rel(&install, &f.path)?)?;
                files.insert(
                    f.path.clone(),
                    FileRecord {
                        size: meta.len(),
                        mtime_ns: mtime_ns(&meta),
                        sha256: f.sha256.clone(),
                        policy: f.policy,
                    },
                );
            }
            state.release_id = Some(manifest.release_id);
            state.last_seq.insert(channel, pointer.seq);
            state.files = files;
            state.save(&install)
        })
        .await?;
    }

    on_event(SyncEvent::Done);
    Ok(SyncOutcome::Updated {
        release_id,
        version,
    })
}

/// What a channel currently resolves to, relative to local state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Current {
        pointer: Box<Pointer>,
        manifest: Box<Manifest>,
    },
    /// The pointer's `seq` is lower than the last accepted one.
    Stale { seen: u64, last: u64 },
}

/// Fetches and verifies the channel pointer and its manifest, applying the
/// `seq` rule against `state`. Downloads no blobs and changes nothing.
pub async fn resolve_channel(
    remote: &Remote,
    state: &LocalState,
    channel: &str,
) -> Result<Resolved, CoreError> {
    check_id("project_id", &remote.project_id)?;
    check_id("channel", channel)?;
    let pointer = fetch_pointer(remote, channel).await?;
    if let Some(&last) = state.last_seq.get(channel) {
        if pointer.seq < last {
            return Ok(Resolved::Stale {
                seen: pointer.seq,
                last,
            });
        }
    }
    let manifest = fetch_manifest(remote, &pointer).await?;
    Ok(Resolved::Current {
        pointer: Box::new(pointer),
        manifest: Box::new(manifest),
    })
}

async fn fetch_pointer(remote: &Remote, channel: &str) -> Result<Pointer, CoreError> {
    let base = format!("p/{}", remote.project_id);
    let rel = format!("{base}/channels/{channel}.json");
    let mut retry = 0;
    let bytes = loop {
        // Retries bypass the CDN edge cache with a throwaway query string.
        let query = if retry == 0 {
            String::new()
        } else {
            let mut r = [0u8; 8];
            getrandom::fill(&mut r).expect("OS random source unavailable");
            format!("?r={}", hex::encode(r))
        };
        match fetch_verified(remote, &rel, &query).await {
            Err(CoreError::BadSignature) if retry < remote.pointer_retry_delays.len() => {
                tokio::time::sleep(remote.pointer_retry_delays[retry]).await;
                retry += 1;
            }
            other => break other?,
        }
    };
    let pointer = Pointer::parse(&bytes)?;
    if pointer.project_id != remote.project_id || pointer.channel != channel {
        return Err(CoreError::Invalid(format!(
            "pointer is for {}/{}, expected {}/{}",
            pointer.project_id, pointer.channel, remote.project_id, channel
        )));
    }
    check_id("release_id", &pointer.release_id)?;
    Ok(pointer)
}

async fn fetch_manifest(remote: &Remote, pointer: &Pointer) -> Result<Manifest, CoreError> {
    let base = format!("p/{}", remote.project_id);
    let man_bytes = fetch_verified(
        remote,
        &format!("{base}/releases/{}.json", pointer.release_id),
        "",
    )
    .await?;
    let actual = sha256_bytes(&man_bytes);
    if actual != pointer.manifest_sha256 {
        return Err(CoreError::HashMismatch {
            expected: pointer.manifest_sha256.clone(),
            actual,
        });
    }
    let manifest = Manifest::parse(&man_bytes)?;
    if manifest.project_id != remote.project_id || manifest.release_id != pointer.release_id {
        return Err(CoreError::Invalid(format!(
            "manifest is {}/{}, expected {}/{}",
            manifest.project_id, manifest.release_id, remote.project_id, pointer.release_id
        )));
    }
    for f in &manifest.files {
        check_sha(&f.sha256)?;
    }
    Ok(manifest)
}

/// Removes `<name>.part-<8 hex>` files directly inside `dirs`. Missing dirs are fine.
fn sweep_part_files(
    fs: &dyn Fs,
    dirs: &BTreeSet<PathBuf>,
    protected: &BTreeSet<String>,
) -> Result<(), CoreError> {
    for dir in dirs {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for ent in rd {
            let ent = ent?;
            let is_part = ent.file_name().to_str().is_some_and(is_part_name);
            if is_part
                && ent.file_type()?.is_file()
                && !protected.contains(&fold(&ent.path().to_string_lossy()))
            {
                match fs.remove_file(&ent.path()) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    Ok(())
}

/// Identifiers become URL/path segments: keep them to a safe alphabet.
fn check_id(kind: &str, s: &str) -> Result<(), CoreError> {
    let ok = !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    if ok {
        Ok(())
    } else {
        Err(CoreError::Invalid(format!("bad {kind}: {s:?}")))
    }
}

fn check_sha(s: &str) -> Result<(), CoreError> {
    if s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(CoreError::Invalid(format!("bad sha256: {s:?}")))
    }
}

async fn fetch_verified(remote: &Remote, rel: &str, query: &str) -> Result<Bytes, CoreError> {
    let data = remote.fetcher.get(&format!("{rel}{query}")).await?;
    let sig = remote.fetcher.get(&format!("{rel}.sig{query}")).await?;
    let sig = std::str::from_utf8(&sig).map_err(|_| CoreError::BadSignature)?;
    verify(&remote.public_key, &data, sig)?;
    Ok(data)
}

/// Joins a validated relative file path onto `install`, segment by segment.
fn join_rel(install: &Path, rel: &str) -> Result<PathBuf, CoreError> {
    validate_file_path(rel)?;
    Ok(rel.split('/').fold(install.to_path_buf(), |p, s| p.join(s)))
}

/// Managed files must match size + mtime; preserve files must exist.
fn quick_check(install: &Path, state: &LocalState) -> bool {
    state.files.iter().all(|(rel, rec)| {
        let Ok(path) = join_rel(install, rel) else {
            return false;
        };
        match std::fs::metadata(path) {
            Ok(m) if m.is_file() => {
                rec.policy == Policy::Preserve
                    || (m.len() == rec.size && mtime_ns(&m) == rec.mtime_ns)
            }
            _ => false,
        }
    })
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CoreError::Invalid(format!("worker task failed: {e}")))?
}

/// Maps an I/O failure on `target` to `FileLocked` when another process holds it.
/// Only for operations on `target` itself (rename over it, delete it): a
/// directory or read-only parent must not read as "close the game".
fn io_error(e: io::Error, target: &Path, rel: &str) -> CoreError {
    let sharing_violation = cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33));
    let denied_existing = e.kind() == io::ErrorKind::PermissionDenied && target.is_file();
    if sharing_violation || denied_existing {
        CoreError::FileLocked(rel.to_string())
    } else {
        e.into()
    }
}

/// How far past the head of the queue [`download_all`] looks for a file that fits the bytes left.
const LOOK_AHEAD: usize = 64;

#[allow(clippy::too_many_arguments)]
async fn download_all(
    remote: &Remote,
    install: &Path,
    files: Vec<FileEntry>,
    concurrency: usize,
    max_bytes: u64,
    fs: &Arc<dyn Fs>,
    seeded_bytes: u64,
    total_bytes: u64,
    cancel: &Option<CancelToken>,
    on_event: &(impl Fn(SyncEvent) + Send + Sync),
) -> Result<(), CoreError> {
    // Resolve every target before starting any work.
    let mut queue = Vec::with_capacity(files.len());
    for f in files {
        let target = join_rel(install, &f.path)?;
        queue.push((f, target));
    }
    let mut queue: std::collections::VecDeque<_> = queue.into();
    let limit = concurrency.max(1);
    let max_bytes = max_bytes.max(1);
    let mut set = JoinSet::new();
    // Bytes of large blobs being downloaded.
    let mut in_flight = 0u64;
    let mut done_bytes = seeded_bytes;
    let mut first_err: Option<CoreError> = None;
    loop {
        if first_err.is_none() {
            if let Err(e) = check_cancel(cancel) {
                first_err = Some(e);
            }
        }
        // The count limits every blob; the bytes limit only large ones, and one larger than the whole budget starts
        // once no other large one runs. A large file waiting for bytes lets small ones behind it start (looking a
        // little way ahead), so it doesn't hold them up.
        while first_err.is_none() && set.len() < limit {
            let fits =
                |size: u64| size <= SMALL_BLOB || in_flight == 0 || in_flight + size <= max_bytes;
            let Some(i) = queue
                .iter()
                .take(LOOK_AHEAD)
                .position(|(e, _)| fits(e.blob.size))
            else {
                break;
            };
            let (entry, target) = queue.remove(i).expect("position is in the queue");
            if entry.blob.size > SMALL_BLOB {
                in_flight += entry.blob.size;
            }
            let blob_rel = format!("p/{}/blobs/{}", remote.project_id, entry.sha256);
            let (fetcher, fs) = (remote.fetcher.clone(), fs.clone());
            set.spawn(download_one(
                fetcher,
                fs,
                blob_rel,
                entry,
                target,
                cancel.clone(),
            ));
        }
        // On error, stop scheduling but drain in-flight work so nothing is
        // written after `sync` returns.
        match set.join_next().await {
            None => break,
            Some(Ok(Ok(n))) => {
                if n > SMALL_BLOB {
                    in_flight = in_flight.saturating_sub(n);
                }
                done_bytes += n;
                on_event(SyncEvent::Progress {
                    done_bytes,
                    total_bytes,
                });
            }
            Some(Ok(Err(e))) => {
                first_err.get_or_insert(e);
            }
            Some(Err(e)) => {
                first_err.get_or_insert(CoreError::Invalid(format!("download task failed: {e}")));
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// Copies planned files from seed installs. Returns the files still to download and the blob bytes seeded.
/// A seed that cannot be read, has changed since its state was written, or yields the wrong hash is skipped.
fn seed_files(
    fs: &dyn Fs,
    install: &Path,
    seeds: &[PathBuf],
    files: Vec<FileEntry>,
    cancel: &Option<CancelToken>,
) -> Result<(Vec<FileEntry>, u64), CoreError> {
    let own = std::fs::canonicalize(install).ok();
    // sha256 -> (seed dir, relative path, size, mtime) for every record in every usable seed.
    let mut index: BTreeMap<String, Vec<(PathBuf, String, u64, u64)>> = BTreeMap::new();
    for seed in seeds {
        if own.is_some() && std::fs::canonicalize(seed).ok() == own {
            continue;
        }
        let Ok(state) = LocalState::load(seed) else {
            continue;
        };
        for (rel, rec) in state.files {
            index
                .entry(rec.sha256)
                .or_default()
                .push((seed.clone(), rel, rec.size, rec.mtime_ns));
        }
    }
    let mut rest = Vec::new();
    let mut bytes = 0u64;
    for f in files {
        check_cancel(cancel)?;
        let mut done = false;
        for (seed, rel, size, mtime) in index.get(&f.sha256).into_iter().flatten() {
            if *size != f.size {
                continue;
            }
            let Ok(src) = join_rel(seed, rel) else {
                continue;
            };
            match std::fs::metadata(&src) {
                Ok(m) if m.is_file() && m.len() == *size && mtime_ns(&m) == *mtime => {}
                _ => continue,
            }
            if copy_seed(fs, &src, &join_rel(install, &f.path)?, &f)? {
                done = true;
                break;
            }
        }
        if done {
            bytes += f.blob.size;
        } else {
            rest.push(f);
        }
    }
    Ok((rest, bytes))
}

/// Copies `src` (opened read-only) to a part file beside `target`, hashing as it goes, and renames it into place
/// when the hash is the entry's. `Ok(false)` means the seed could not be used (read error or wrong content);
/// errors on our own side propagate.
fn copy_seed(fs: &dyn Fs, src: &Path, target: &Path, entry: &FileEntry) -> Result<bool, CoreError> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    let Ok(mut input) = std::fs::File::open(src) else {
        return Ok(false);
    };
    if let Some(parent) = target.parent() {
        fs.create_dir_all(parent)?;
    }
    let part = part_path(target);
    let mut out = std::fs::File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut total = 0u64;
    let outcome = (|| -> Result<bool, CoreError> {
        loop {
            let n = match input.read(&mut buf) {
                Ok(n) => n,
                Err(_) => return Ok(false),
            };
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            total += n as u64;
            out.write_all(&buf[..n])?;
        }
        out.flush()?;
        out.sync_all()?;
        Ok(total == entry.size && hex::encode(hasher.finalize()) == entry.sha256)
    })();
    drop(out);
    match outcome {
        Ok(true) => {
            if let Err(e) = fs.rename(&part, target) {
                let _ = fs.remove_file(&part);
                return Err(io_error(e, target, &entry.path));
            }
            Ok(true)
        }
        other => {
            let _ = fs.remove_file(&part);
            other
        }
    }
}

async fn download_one(
    fetcher: Arc<dyn Fetcher>,
    fs: Arc<dyn Fs>,
    blob_rel: String,
    entry: FileEntry,
    target: PathBuf,
    cancel: Option<CancelToken>,
) -> Result<u64, CoreError> {
    check_cancel(&cancel)?;
    let size = entry.blob.size;
    let stored = fetcher.get_blob(&blob_rel, size).await?;
    blocking(move || {
        check_cancel(&cancel)?;
        let data = blob::decode(entry.blob.encoding, &stored, &entry.sha256, entry.size)?;
        write_atomic(&*fs, &target, &data, &entry.path)
    })
    .await?;
    Ok(size)
}

/// Writes `<name>.part-<hex>` next to `target`, then renames it into place.
fn write_atomic(fs: &dyn Fs, target: &Path, data: &[u8], rel: &str) -> Result<(), CoreError> {
    if let Some(parent) = target.parent() {
        fs.create_dir_all(parent)?;
    }
    let part = part_path(target);
    if let Err(e) = fs.write(&part, data) {
        let _ = fs.remove_file(&part);
        return Err(e.into());
    }
    if let Err(e) = fs.rename(&part, target) {
        let _ = fs.remove_file(&part);
        return Err(io_error(e, target, rel));
    }
    Ok(())
}

/// Deletes a plan entry; a trailing `/` removes a directory tree. Missing is fine.
fn delete_one(fs: &dyn Fs, install: &Path, entry: &str) -> Result<(), CoreError> {
    validate_remove_path(entry)?;
    let rel = entry.strip_suffix('/');
    let path = join_rel(install, rel.unwrap_or(entry))?;
    let res = match rel {
        Some(_) => fs.remove_dir_all(&path),
        None => fs.remove_file(&path),
    };
    match res {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(e, &path, entry)),
    }
}

/// Result of [`check`]: what a sync would do, without doing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    UpdateAvailable {
        version: String,
        download_files: usize,
        download_bytes: u64,
        delete: usize,
    },
    Stale {
        seen: u64,
        last: u64,
    },
}

/// Reports whether `sync` would change `install`. Downloads no blobs and
/// writes nothing (not even the install lock), so it can run alongside a game.
pub async fn check(
    remote: &Remote,
    install: &Path,
    opts: &SyncOptions,
) -> Result<CheckResult, CoreError> {
    check_cancel(&opts.cancel)?;
    let state = {
        let install = install.to_path_buf();
        blocking(move || LocalState::load(&install)).await?
    };
    let (pointer, manifest) = match resolve_channel(remote, &state, &opts.channel).await? {
        Resolved::Stale { seen, last } => return Ok(CheckResult::Stale { seen, last }),
        Resolved::Current { pointer, manifest } => (pointer, manifest),
    };
    check_cancel(&opts.cancel)?;
    let same_release = state.release_id.as_deref() == Some(pointer.release_id.as_str());
    let full = opts.full_repair;
    let plan = {
        let install = install.to_path_buf();
        let manifest = (*manifest).clone();
        blocking(move || build_plan(&install, &manifest, &state, full)).await?
    };
    if same_release && plan.download.is_empty() && plan.delete.is_empty() {
        return Ok(CheckResult::UpToDate);
    }
    Ok(CheckResult::UpdateAvailable {
        version: manifest.version.clone(),
        download_files: plan.download.len(),
        download_bytes: plan.download.iter().map(|f| f.blob.size).sum(),
        delete: plan.delete.len(),
    })
}

/// Why a release file failed verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileProblem {
    Missing,
    Mismatch,
}

/// Result of a full-hash comparison of an install against a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub release_id: String,
    pub version: String,
    /// Release files that are missing or differ, in manifest order.
    pub problems: Vec<(String, FileProblem)>,
    /// Files a sync would remove (dropped from the release or listed in `remove`).
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyResult {
    Verified(VerifyReport),
    /// The pointer's `seq` is lower than the last accepted one; nothing to verify against.
    Stale {
        seen: u64,
        last: u64,
    },
}

/// Hashes every local file against the channel's release (`opts.full_repair` is ignored:
/// verification is always full). Downloads no blobs and changes no game files; holds the
/// install lock so it never reads a half-applied update.
pub async fn verify_install(
    remote: &Remote,
    install: &Path,
    opts: &SyncOptions,
) -> Result<VerifyResult, CoreError> {
    check_cancel(&opts.cancel)?;
    let dir = install.to_path_buf();
    let _lock = {
        let dir = dir.clone();
        blocking(move || InstallLock::acquire(&dir)).await?
    };
    let state = {
        let dir = dir.clone();
        blocking(move || LocalState::load(&dir)).await?
    };
    let manifest = match resolve_channel(remote, &state, &opts.channel).await? {
        Resolved::Stale { seen, last } => return Ok(VerifyResult::Stale { seen, last }),
        Resolved::Current { manifest, .. } => manifest,
    };
    check_cancel(&opts.cancel)?;
    let (release_id, version) = (manifest.release_id.clone(), manifest.version.clone());
    let report = blocking(move || {
        let plan = build_plan(&dir, &manifest, &state, true)?;
        let mut problems = Vec::with_capacity(plan.download.len());
        for f in plan.download {
            let missing = !join_rel(&dir, &f.path)?.exists();
            let kind = if missing {
                FileProblem::Missing
            } else {
                FileProblem::Mismatch
            };
            problems.push((f.path, kind));
        }
        Ok(VerifyReport {
            release_id,
            version,
            problems,
            extra: plan.delete,
        })
    })
    .await?;
    Ok(VerifyResult::Verified(report))
}
