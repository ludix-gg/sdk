//! `ldx push`: scan, draft, upload missing blobs, finalize, optionally set a channel.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use bytes::Bytes;
use ludix_core::blob;
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;

use ludix_core::system::{family, WINDOWS};

use crate::api::{
    Api, LinkAnswer, LinkItem, Part, PartCreated, Parts, ReleaseInfo, ReportOutcome,
    StorageRefused, UploadTarget,
};
use crate::channels::{
    has_intel_mac, move_channel, move_unchanged, say_who_stays, serves_intel_macs, Wait,
    MAX_POLL_ERRORS, VERIFY_WAIT,
};
use crate::everyday;
use crate::game_build::{self, label, Build, Contents, Input};
use crate::links::LinkBatcher;
use crate::out::Out;
use crate::scan::{read_source, ScannedFile};
use crate::ui::render::{count, size};

/// Most uploads at once.
pub const UPLOAD_CONCURRENCY: usize = 16;
/// Most uploads of files over 1 MiB at once (the old overall limit), so large files go as before.
pub const LARGE_UPLOAD_CONCURRENCY: usize = 4;
/// Total blob bytes (raw size, per MiB) held in memory by in-flight uploads.
pub const MEMORY_BUDGET_MIB: u32 = 1024;
const MIB: u64 = 1024 * 1024;

/// On stderr when the project has a private channel and this release is public (spec §7).
pub const PUBLIC_HINT: &str = "This release is public. Use --private to keep it for testers.";

/// The steps of `ldx push`, as the live view lists them.
pub const STEPS: [&str; 4] = ["Scan files", "Create release", "Upload files", "Publish"];

/// The steps of `ldx push --part`.
pub const PART_STEPS: [&str; 4] = ["Scan files", "Add to version", "Upload files", "Check"];

/// "1,322 / 3,944 files, 90 MB / 247 MB".
fn upload_progress(files: usize, of_files: usize, bytes: u64, of_bytes: u64) -> String {
    format!(
        "{} / {} files, {} / {}",
        count(files as u64),
        count(of_files as u64),
        size(bytes),
        size(of_bytes)
    )
}

/// Limits uploads in two parts. [`UploadLimiter::memory`] holds a blob's bytes (one permit per MiB of the total
/// budget; a blob larger than the budget takes the whole budget and so runs alone; large ones, over 1 MiB, also by their
/// own count) from reading it until its upload ends. [`UploadLimiter::slot`] is one of the transfers at once, taken
/// only for the upload itself, so many small blobs can wait for their links (asked in batches) while a few upload.
#[derive(Clone)]
pub struct UploadLimiter {
    budget: u32,
    count: Arc<Semaphore>,
    large: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
}

/// The push is stopping (another upload failed for good): [`UploadLimiter::stop`].
#[derive(Debug)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the push is stopping")
    }
}

impl std::error::Error for Stopped {}

/// A blob's memory (see [`UploadLimiter::memory`]).
pub struct MemoryPermit {
    _large: Option<OwnedSemaphorePermit>,
    _bytes: OwnedSemaphorePermit,
}

/// Both parts at once.
pub struct UploadPermit {
    _memory: MemoryPermit,
    _count: OwnedSemaphorePermit,
}

/// Memory permits for a blob of `size` bytes: one per MiB, at least 1, at most the budget.
pub fn weight(size: u64) -> u32 {
    size.div_ceil(MIB).clamp(1, MEMORY_BUDGET_MIB as u64) as u32
}

impl UploadLimiter {
    pub fn new(max_concurrent: usize, max_large: usize, budget_mib: u32) -> UploadLimiter {
        UploadLimiter {
            budget: budget_mib,
            count: Arc::new(Semaphore::new(max_concurrent)),
            large: Arc::new(Semaphore::new(max_large.max(1))),
            bytes: Arc::new(Semaphore::new(budget_mib as usize)),
        }
    }

    /// The memory for a blob of `size` bytes, held from reading it until its upload ends.
    pub async fn memory(&self, size: u64) -> Result<MemoryPermit, Stopped> {
        let w = weight(size).min(self.budget);
        // The large-file permit first, so a large file waiting for one doesn't hold memory small files could use.
        let large = if size > MIB {
            Some(
                self.large
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|_| Stopped)?,
            )
        } else {
            None
        };
        let bytes = self
            .bytes
            .clone()
            .acquire_many_owned(w)
            .await
            .map_err(|_| Stopped)?;
        Ok(MemoryPermit {
            _large: large,
            _bytes: bytes,
        })
    }

    /// One transfer at once (an upload request and its PUTs), taken after the blob's memory.
    pub async fn slot(&self) -> Result<OwnedSemaphorePermit, Stopped> {
        self.count
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Stopped)
    }

    /// Ends the waits: every blob waiting for memory or a slot, now or later, gets [`Stopped`]. The transfers already
    /// under way go on until they end or are cancelled.
    pub fn stop(&self) {
        self.count.close();
        self.large.close();
        self.bytes.close();
    }

    /// [`UploadLimiter::memory`] then [`UploadLimiter::slot`] (for tests: panics once stopped).
    pub async fn acquire(&self, size: u64) -> UploadPermit {
        let memory = self.memory(size).await.expect("not stopped");
        UploadPermit {
            _memory: memory,
            _count: self.slot().await.expect("not stopped"),
        }
    }
}

/// How often, at most, `ldx push` reports upload progress (the console's task manager shows it).
const PROGRESS_EVERY: Duration = Duration::from_secs(2);

/// Raw (file-size) bytes of the draft's missing blobs this run has uploaded, shared by the upload tasks. Raw, not
/// stored (compressed) bytes: the server's total is the raw size of the missing blobs.
#[derive(Clone, Default)]
pub struct Uploaded(Arc<AtomicU64>);

impl Uploaded {
    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sub(&self, n: u64) {
        self.0.fetch_sub(n, Ordering::Relaxed);
    }
}

/// What one upload attempt added to [`Uploaded`], so a failed attempt can take it back: a retry sends the blob
/// from its first byte (part) again, and progress must not count those bytes twice.
struct Attempt<'a> {
    uploaded: &'a Uploaded,
    added: u64,
}

impl Attempt<'_> {
    fn add(&mut self, n: u64) {
        self.uploaded.add(n);
        self.added += n;
    }
}

/// The raw bytes of a blob of `size` that its stored bytes `..end` stand for: parts count in proportion to their
/// stored length, and the end of the blob counts as all of it, so a finished blob always adds exactly `size`.
pub fn raw_done(size: u64, stored_len: usize, end: usize) -> u64 {
    if end >= stored_len {
        return size;
    }
    (size as u128 * end as u128 / stored_len as u128) as u64
}

/// Where progress reports go (the API in `ldx push`, a fake in tests).
pub trait ProgressSink: Send + Sync + 'static {
    fn report(&self, uploaded: u64) -> impl Future<Output = ReportOutcome> + Send;
}

struct ReleaseProgress {
    api: Api,
    release_id: String,
}

impl ProgressSink for ReleaseProgress {
    async fn report(&self, uploaded: u64) -> ReportOutcome {
        self.api.report_progress(&self.release_id, uploaded).await
    }
}

/// Sends the counter when it changed since the last report the server took, until the server says stop.
pub struct Reporter<S> {
    uploaded: Uploaded,
    sink: S,
    last_sent: u64,
    stopped: bool,
}

impl<S: ProgressSink> Reporter<S> {
    pub fn new(uploaded: Uploaded, sink: S) -> Reporter<S> {
        Reporter {
            uploaded,
            sink,
            last_sent: 0,
            stopped: false,
        }
    }

    /// One report, if there is news and the server still wants them.
    pub async fn tick(&mut self) {
        let n = self.uploaded.get();
        if self.stopped || n == self.last_sent {
            return;
        }
        match self.sink.report(n).await {
            ReportOutcome::Sent => self.last_sent = n,
            ReportOutcome::Retry => {}
            ReportOutcome::Stop => self.stopped = true,
        }
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// Reports every `every` until `stop` fires (or is dropped), then hands the reporter back for the final report.
    pub async fn run(mut self, every: Duration, mut stop: oneshot::Receiver<()>) -> Reporter<S> {
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = ticks.tick() => self.tick().await,
                _ = &mut stop => break,
            }
            if self.stopped {
                // Nothing more to send this run; wait for the uploads to finish.
                let _ = stop.await;
                break;
            }
        }
        self
    }
}

pub struct PushArgs {
    pub input: Input,
    pub version: String,
    pub channel: Option<String>,
    /// `--private`: a private release without a channel (a private `channel` makes it private too).
    pub private: bool,
    /// `--part`: add the builds to a version that `ldx releases finish` publishes later.
    pub part: bool,
    pub config: Option<PathBuf>,
    /// Markdown release notes file.
    pub notes: Option<PathBuf>,
    /// Where the hashes found are remembered for `ldx diff` ([`crate::hashes`]); push itself reads every file.
    pub hash_cache: Option<PathBuf>,
}

/// What the default skip list left out, said once: the release is public, and these usually hold secrets.
pub fn skipped_notice(skipped: &[String]) -> Option<String> {
    const SHOWN: usize = 5;
    if skipped.is_empty() {
        return None;
    }
    let mut list = skipped[..skipped.len().min(SHOWN)].join(", ");
    if skipped.len() > SHOWN {
        list.push_str(&format!(" and {} more", skipped.len() - SHOWN));
    }
    Some(format!(
        "skipped {list}: version control and files like .env and private keys stay out of releases; \
         to publish them, list them under `include` in ludix.toml"
    ))
}

/// Read a release notes file: UTF-8 Markdown (the server checks the length).
pub fn read_notes(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("cannot read the notes file {}", path.display()))?;
    String::from_utf8(bytes)
        .map_err(|_| anyhow!("the notes file {} is not UTF-8 text", path.display()))
}

pub async fn push(api: &Api, args: PushArgs, out: &dyn Out) -> Result<()> {
    push_with(api, args, VERIFY_WAIT, out).await
}

/// [`push`] with the verify wait's (and a promotion's) pace given, for tests.
pub async fn push_with(api: &Api, args: PushArgs, wait: Wait, out: &dyn Out) -> Result<()> {
    push_to(api, args, None, wait, out).await
}

/// A push to a folder's remembered channel, which `args.channel` names: [`crate::plain_push`] has shown who gets it.
pub async fn push_agreed(
    api: &Api,
    args: PushArgs,
    agreed: &Agreed,
    wait: Wait,
    out: &dyn Out,
) -> Result<()> {
    push_to(api, args, Some(agreed), wait, out).await
}

/// The state of the channel that the user was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agreed {
    pub seq: u64,
    /// Whether the server can refuse a change when the channel has another `seq` by then.
    pub checked: bool,
    /// See [`crate::everyday::Game::flag`].
    pub flag: String,
}

async fn push_to(
    api: &Api,
    args: PushArgs,
    agreed: Option<&Agreed>,
    wait: Wait,
    out: &dyn Out,
) -> Result<()> {
    let steps = if args.part { PART_STEPS } else { STEPS };
    out.step(steps[0]);
    let notes = args.notes.as_deref().map(read_notes).transpose()?;
    let scanned = {
        let (input, config) = (args.input.clone(), args.config.clone());
        let cache = args.hash_cache.clone();
        tokio::task::spawn_blocking(move || {
            game_build::scan(&input, config.as_deref(), cache.as_deref(), false)
        })
        .await??
    };
    let builds = scanned.contents.builds();
    let total = |files: &[ScannedFile]| files.iter().map(|f| f.size).sum::<u64>();
    for b in builds {
        let line = format!("{} files ({} bytes)", b.files.len(), total(&b.files));
        out.say(&match scanned.contents {
            Contents::Plain(_) => format!("scanned {line}"),
            Contents::Systems(_) => format!("scanned {}: {line}", label(b.system)),
        });
    }
    if let Some(line) = skipped_notice(&scanned.skipped) {
        out.warn(&line);
    }
    for line in &scanned.warnings {
        out.warn(line);
    }
    let summary = |b: &Build| {
        format!(
            "{} files, {}",
            count(b.files.len() as u64),
            size(total(&b.files))
        )
    };
    out.done(Some(&match &scanned.contents {
        Contents::Plain(b) => summary(b),
        Contents::Systems(all) => {
            let each: Vec<String> = (all.iter())
                .map(|b| format!("{}: {}", label(b.system), summary(b)))
                .collect();
            each.join("; ")
        }
    }));

    out.step(steps[1]);
    if args.part {
        let part = api.create_part(&args.version, builds, args.private).await?;
        say_missing(
            out,
            &format!("version {}", args.version),
            part.missing.len(),
        );
        send_part(api, &args.version, &part, builds, out).await?;
        return check_part(api, &args.version, &part, builds, wait, out).await;
    }

    // Which channels are private decides the release's visibility; if the list can't be read, the push fails
    // rather than guess "public".
    let channels = api.list_channels().await?;
    if let (Some(agreed), Some(name)) = (agreed, &args.channel) {
        // Also keeps a channel that was deleted from being made again, as a public one.
        let now = channels.iter().find(|c| &c.name == name);
        if now.map(|c| c.seq) != Some(agreed.seq) {
            bail!("{name} changed while the files were read. Nothing was pushed. Look at it with ldx status, then push again");
        }
    }
    let private = args.private
        || args
            .channel
            .as_ref()
            .is_some_and(|ch| channels.iter().any(|c| &c.name == ch && c.private));
    // Who gets it was shown already, when it was agreed to.
    if !private && agreed.is_none() && channels.iter().any(|c| c.private) {
        out.warn(PUBLIC_HINT);
    }

    let draft = api
        .create_release(
            &args.version,
            &scanned.contents,
            notes.as_deref(),
            private,
            args.channel.as_deref(),
        )
        .await?;
    say_missing(
        out,
        &format!("draft {} created", draft.release_id),
        draft.missing.len(),
    );
    upload(api, &draft.release_id, &draft.missing, builds, out).await?;

    out.step(steps[3]);
    api.finalize(&draft.release_id).await?;
    out.say(&format!("finalizing {} ...", draft.release_id));
    // Asked again only when someone may stay behind, so a push to a Windows-only channel sends what it always did.
    let pushed: Vec<_> = builds.iter().map(|b| family(b.system)).collect();
    let now: Vec<&str> = (channels.iter())
        .filter(|c| Some(&c.name) == args.channel.as_ref())
        .flat_map(|c| c.builds.iter().map(|b| b.system.as_str()))
        .collect();
    let others = now.iter().any(|s| !pushed.contains(&family(s)));
    let intel = has_intel_mac(now.into_iter()) && !has_intel_mac(builds.iter().map(|b| b.system));
    let mode = SetMode {
        only_forward: false,
        say_who_stays: agreed.is_none() && (others || intel),
        agreed,
    };
    let channel = args.channel.as_deref();
    publish_and_set(api, &draft.release_id, channel, mode, wait, out).await
}

pub(crate) fn say_missing(out: &dyn Out, what: &str, missing: usize) {
    out.say(&format!("{what}, {missing} blob(s) to upload"));
    out.done(Some(&match missing {
        0 => "nothing new to upload".to_string(),
        1 => "1 file to upload".to_string(),
        n => format!("{} files to upload", count(n as u64)),
    }));
}

/// What the server says of a part that was pushed.
enum PartState {
    Waiting,
    Checked,
    /// The version was finished with this part in it.
    Finished,
}

/// Fails when the part can't get into the version any more, or its check failed.
fn part_state(
    now: Option<Parts>,
    version: &str,
    push_id: &str,
    builds: &[Build],
) -> Result<PartState> {
    let Some(now) = now else {
        bail!("version {version} was deleted while this part was being pushed. Push all its parts again");
    };
    let mine: Vec<_> = (now.parts.iter())
        .filter(|p| p.push_id.as_deref() == Some(push_id))
        .collect();
    // A finished version for Windows alone keeps no list of its parts.
    let windows_alone =
        !now.open && now.parts.is_empty() && builds.iter().all(|b| b.system == WINDOWS);
    if mine.is_empty() && !windows_alone {
        bail!("another machine has pushed this part of version {version} again since. Only the newest push counts");
    }
    if let Some(bad) = mine.iter().find(|p| p.status == "failed") {
        let why = bad.error.as_deref().unwrap_or("unknown error");
        bail!("the {} build failed its check: {why}", label(&bad.system));
    }
    Ok(match now.open {
        false => PartState::Finished,
        true if mine.iter().all(|p| p.status == "checked") => PartState::Checked,
        true => PartState::Waiting,
    })
}

/// Uploads a part's files and hands it over to be checked.
async fn send_part(
    api: &Api,
    version: &str,
    part: &PartCreated,
    builds: &[Build],
    out: &dyn Out,
) -> Result<()> {
    let sent = async {
        upload(api, &part.release_id, &part.missing, builds, out).await?;
        out.step(PART_STEPS[3]);
        api.finalize_part(&part.release_id, &part.push_id).await
    };
    let Err(e) = sent.await else { return Ok(()) };
    // The server takes no more files of a part that was replaced or deleted meanwhile: say that instead.
    match api.get_parts(&part.release_id).await {
        Ok(now) => part_state(now, version, &part.push_id, builds).and(Err(e)),
        Err(_) => Err(e),
    }
}

/// Waits until the server has checked the part, so a bad file fails here, on the machine that sent it.
async fn check_part(
    api: &Api,
    version: &str,
    part: &PartCreated,
    builds: &[Build],
    wait: Wait,
    out: &dyn Out,
) -> Result<()> {
    out.say("checking the uploaded files ...");
    let started = Instant::now();
    let mut errors = 0;
    loop {
        match api.get_parts(&part.release_id).await {
            Ok(now) => {
                errors = 0;
                match part_state(now, version, &part.push_id, builds)? {
                    PartState::Waiting => {}
                    PartState::Checked => {
                        out.done(Some("checked"));
                        out.result(&format!(
                            "added to version {version}. When all its parts are pushed, publish it with \
                             `ldx releases finish {version}`"
                        ));
                        return Ok(());
                    }
                    PartState::Finished => {
                        out.done(Some("checked"));
                        out.result(&format!(
                            "added to version {version}, which is finished now"
                        ));
                        return Ok(());
                    }
                }
            }
            Err(e) => {
                errors += 1;
                if errors >= MAX_POLL_ERRORS {
                    return Err(e.context("giving up waiting for the check"));
                }
                out.warn(&format!("warning: {e:#} (retrying)"));
            }
        }
        if started.elapsed() > wait.timeout {
            bail!("timed out waiting for the check of version {version}");
        }
        tokio::time::sleep(wait.interval).await;
    }
}

/// Uploads what the server misses of `builds`' files.
pub(crate) async fn upload(
    api: &Api,
    release_id: &str,
    missing: &[String],
    builds: &[Build],
    out: &dyn Out,
) -> Result<()> {
    let mut by_sha: BTreeMap<&str, &ScannedFile> = BTreeMap::new();
    for f in builds.iter().flat_map(|b| &b.files) {
        by_sha.entry(f.sha256.as_str()).or_insert(f);
    }
    // Once per blob, even if the list repeats one (files with the same content): a batch link request refuses a
    // repeated hash.
    let mut to_upload = Vec::with_capacity(missing.len());
    let mut queued = std::collections::BTreeSet::new();
    for sha in missing.iter().filter(|sha| queued.insert(sha.as_str())) {
        let f = by_sha
            .get(sha.as_str())
            .ok_or_else(|| anyhow!("server asked for unknown blob {sha}"))?;
        to_upload.push((*f).clone());
    }

    // Progress for the console's task manager: best effort, it never fails or holds up the push.
    let uploaded = Uploaded::default();
    let (stop_reports, stop) = oneshot::channel();
    let reporter = tokio::spawn(
        Reporter::new(
            uploaded.clone(),
            ReleaseProgress {
                api: api.clone(),
                release_id: release_id.to_string(),
            },
        )
        .run(PROGRESS_EVERY, stop),
    );

    out.step(STEPS[2]); // the same in PART_STEPS
    let (upload_files, upload_bytes) = (
        to_upload.len(),
        to_upload.iter().map(|f| f.size).sum::<u64>(),
    );
    let mut uploaded_files = 0;
    out.progress(&upload_progress(0, upload_files, 0, upload_bytes));
    let limiter = UploadLimiter::new(
        UPLOAD_CONCURRENCY,
        LARGE_UPLOAD_CONCURRENCY,
        MEMORY_BUDGET_MIB,
    );
    let links = LinkBatcher::start(api.clone(), release_id.to_string());
    let mut set = JoinSet::new();
    for f in to_upload {
        let (api, links, limiter, uploaded) = (
            api.clone(),
            links.clone(),
            limiter.clone(),
            uploaded.clone(),
        );
        set.spawn(async move {
            let Ok(_memory) = limiter.memory(f.size).await else {
                return Ok(None);
            };
            match upload_blob(&api, &links, &limiter, &f, &uploaded).await {
                Ok(()) => Ok(Some(f.path)),
                Err(e) if e.is::<Stopped>() => Ok(None),
                Err(e) => {
                    // Failed for good: nothing else starts, so the push stops after the transfers under way.
                    limiter.stop();
                    Err(e)
                }
            }
        });
    }
    // The first upload that fails for good (upload_blob has done its retries) ends the push: the uploads not yet
    // started never start, the ones in flight are cancelled, and that first error is returned.
    let mut first_err: Option<anyhow::Error> = None;
    while let Some(r) = set.join_next().await {
        let e = match r {
            Ok(Ok(None)) => continue, // not started: the push is stopping
            Ok(Ok(Some(path))) => {
                uploaded_files += 1;
                out.item(&path, &format!("uploaded {path}"));
                out.progress(&upload_progress(
                    uploaded_files,
                    upload_files,
                    uploaded.get().min(upload_bytes),
                    upload_bytes,
                ));
                continue;
            }
            Ok(Err(e)) => e,
            Err(e) if e.is_cancelled() => continue,
            Err(e) => anyhow!("upload task failed: {e}"),
        };
        if first_err.is_none() {
            set.abort_all();
            first_err = Some(e);
        }
    }
    if let Some(e) = first_err {
        reporter.abort();
        return Err(e);
    }
    let _ = stop_reports.send(());
    if let Ok(mut reporter) = reporter.await {
        reporter.tick().await; // the final count, before finalize
    }

    out.done(Some(&if upload_files == 0 {
        "nothing to upload".to_string()
    } else {
        format!(
            "{} files, {}",
            count(upload_files as u64),
            size(upload_bytes)
        )
    }));

    Ok(())
}

pub(crate) struct SetMode<'a> {
    /// Never to a release older than the one the channel has.
    pub only_forward: bool,
    /// See [`say_who_stays`].
    pub say_who_stays: bool,
    /// Only if the channel is still as it was shown.
    pub agreed: Option<&'a Agreed>,
}

/// Waits until a finalized release is published, then points `channel` at it.
pub(crate) async fn publish_and_set(
    api: &Api,
    release_id: &str,
    channel: Option<&str>,
    mode: SetMode<'_>,
    wait: Wait,
    out: &dyn Out,
) -> Result<()> {
    let info = wait_published(api, release_id, wait, out).await?;
    if let Some(channel) = channel {
        let intel = mode.say_who_stays && serves_intel_macs(api, channel).await;
        let (rid, forward) = (&info.release_id, mode.only_forward);
        let set = match mode.agreed {
            None => move_channel(api, channel, rid, forward, wait, out).await?,
            Some(agreed) => {
                let seq = agreed.checked.then_some(agreed.seq);
                let set = move_unchanged(api, channel, rid, forward, seq, wait, out).await?;
                match set {
                    Some(set) => set,
                    None => bail!(
                        "{channel} changed while this was uploading: {}. {} is published, but on no channel.\n\
                         To put it on {channel} anyway: ldx channels set {channel} {rid}{}",
                        everyday::has_now(api, channel).await,
                        info.version,
                        agreed.flag
                    ),
                }
            }
        };
        out.result(&format!("channel {} -> seq {}", set.channel, set.seq));
        if mode.say_who_stays {
            say_who_stays(api, &set, intel, out).await;
        }
        out.done(Some(&format!("live on channel \"{}\"", set.channel)));
    } else {
        out.done(Some(&format!("published {}", info.version)));
    }
    out.result(&format!(
        "release {} version {}",
        info.release_id, info.version
    ));
    Ok(())
}

/// Waits until a finalized release is published.
pub(crate) async fn wait_published(
    api: &Api,
    release_id: &str,
    wait: Wait,
    out: &dyn Out,
) -> Result<ReleaseInfo> {
    let started = Instant::now();
    let mut last_status = String::new();
    let mut errors = 0;
    loop {
        match api.get_release(release_id).await {
            Ok(info) => {
                errors = 0;
                if info.status != last_status {
                    out.say(&format!("status: {}", info.status));
                    out.totals(&info.status);
                    last_status = info.status.clone();
                }
                match info.status.as_str() {
                    "published" => return Ok(info),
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
                out.warn(&format!("warning: {e:#} (retrying)"));
            }
        }
        if started.elapsed() > wait.timeout {
            bail!(
                "timed out waiting for release {release_id} to publish (last status: {last_status})"
            );
        }
        tokio::time::sleep(wait.interval).await;
    }
}

/// [`upload_blob_once`], tried a second time with fresh upload links when the storage answers 403: the links may
/// simply have expired (a slow upload, a stalled machine). Any other failure, or a second 403, is final.
/// Its link comes from a batch ([`LinkBatcher`]); the second try asks the per-blob endpoint for a fresh link.
/// A failed attempt takes back what it added to `uploaded`.
async fn upload_blob(
    api: &Api,
    links: &LinkBatcher,
    limiter: &UploadLimiter,
    f: &ScannedFile,
    uploaded: &Uploaded,
) -> Result<()> {
    // One slot for both tries: the second doesn't queue again behind every blob waiting for one.
    let mut slot = Slot {
        limiter,
        held: None,
    };
    match counted(api, Some(links), &mut slot, f, uploaded).await {
        Err(e) if is_forbidden(&e) => counted(api, None, &mut slot, f, uploaded).await,
        r => r,
    }
}

/// A blob's transfer slot, taken when its first transfer starts and kept until the blob is done.
struct Slot<'a> {
    limiter: &'a UploadLimiter,
    held: Option<OwnedSemaphorePermit>,
}

impl Slot<'_> {
    async fn take(&mut self) -> Result<(), Stopped> {
        if self.held.is_none() {
            self.held = Some(self.limiter.slot().await?);
        }
        Ok(())
    }
}

/// One [`upload_blob_once`] whose progress is undone if it fails.
async fn counted(
    api: &Api,
    links: Option<&LinkBatcher>,
    slot: &mut Slot<'_>,
    f: &ScannedFile,
    uploaded: &Uploaded,
) -> Result<()> {
    let mut attempt = Attempt { uploaded, added: 0 };
    let r = upload_blob_once(api, links, slot, f, &mut attempt).await;
    if r.is_err() {
        uploaded.sub(attempt.added);
    }
    r
}

/// A [`StorageRefused`] with HTTP 403, under any context.
fn is_forbidden(e: &anyhow::Error) -> bool {
    e.downcast_ref::<StorageRefused>()
        .is_some_and(|r| r.status == 403)
}

/// Reads and encodes one blob (per blob, so memory stays bounded), then requests its upload links and uploads it.
/// The stored bytes live in a `Bytes`, so retries and parts are zero-copy slices.
/// Adds the blob's raw size to `uploaded` as it goes (per part for a multipart upload). The caller holds the blob's
/// memory; the transfer slot is taken here, once the link is known (none for a blob the server already holds).
async fn upload_blob_once(
    api: &Api,
    links: Option<&LinkBatcher>,
    slot: &mut Slot<'_>,
    f: &ScannedFile,
    uploaded: &mut Attempt<'_>,
) -> Result<()> {
    let f2 = f.clone();
    let (encoding, stored) = tokio::task::spawn_blocking(move || -> Result<_> {
        let data = read_source(&f2)?;
        let (enc, stored) = blob::encode_owned(data);
        Ok((enc, Bytes::from(stored)))
    })
    .await??;
    let batched = match links {
        Some(links) => links
            .link(LinkItem {
                sha256: f.sha256.clone(),
                size: f.size,
                encoding,
                stored_size: stored.len() as u64,
            })
            .await
            .with_context(|| format!("could not upload {}", f.path))?,
        None => LinkAnswer::UseSingle,
    };
    if !matches!(batched, LinkAnswer::Stored) {
        slot.take().await?;
    }
    let target = match batched {
        LinkAnswer::Upload { url } => Some(UploadTarget::Single { url }),
        LinkAnswer::Stored => None,
        LinkAnswer::UseSingle => api
            .request_upload(&f.sha256, f.size, encoding, stored.len() as u64)
            .await
            .with_context(|| format!("could not upload {}", f.path))?,
    };
    let Some(target) = target else {
        uploaded.add(f.size); // the server already holds a verified copy: done as far as progress goes
        return Ok(());
    };
    match target {
        UploadTarget::Single { url } => {
            api.put_presigned(&url, stored)
                .await
                .with_context(|| format!("could not upload {}", f.path))?;
            uploaded.add(f.size);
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
                let (start, end) = (i * chunk, ((i + 1) * chunk).min(stored.len()));
                let data = stored.slice(start..end);
                let etag = api
                    .put_presigned(url, data)
                    .await
                    .with_context(|| format!("could not upload {} (part {})", f.path, i + 1))?
                    .ok_or_else(|| anyhow!("{}: part {} returned no ETag", f.path, i + 1))?;
                parts.push(Part {
                    part_number: i as u32 + 1,
                    etag,
                });
                uploaded.add(
                    raw_done(f.size, stored.len(), end) - raw_done(f.size, stored.len(), start),
                );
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

    #[test]
    fn the_skipped_notice_names_up_to_five_and_counts_the_rest() {
        assert_eq!(skipped_notice(&[]), None);
        let one = skipped_notice(&[".git/".into()]).unwrap();
        assert!(one.starts_with("skipped .git/: "), "{one}");
        assert!(one.contains("`include` in ludix.toml"), "{one}");
        let many: Vec<String> = (1..=7).map(|i| format!("k{i}.key")).collect();
        let n = skipped_notice(&many).unwrap();
        assert!(
            n.starts_with("skipped k1.key, k2.key, k3.key, k4.key, k5.key and 2 more: "),
            "{n}"
        );
    }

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
        let l = UploadLimiter::new(2, 2, 100);
        let (a, _b) = (l.acquire(MIB).await, l.acquire(MIB).await);
        assert!(blocked(&l, MIB).await);
        drop(a);
        assert!(!blocked(&l, MIB).await);
    }

    #[tokio::test]
    async fn limiter_caps_bytes() {
        let l = UploadLimiter::new(4, 4, 100);
        let _a = l.acquire(60 * MIB).await;
        assert!(blocked(&l, 60 * MIB).await);
        assert!(!blocked(&l, 40 * MIB).await);
    }

    #[tokio::test]
    async fn oversize_blob_runs_alone() {
        let l = UploadLimiter::new(4, 4, 100);
        let big = l.acquire(500 * MIB).await;
        assert!(blocked(&l, MIB).await);
        drop(big);
        assert!(!blocked(&l, MIB).await);
    }

    #[tokio::test]
    async fn large_uploads_have_their_own_cap_and_small_ones_pass_them() {
        let l = UploadLimiter::new(8, 2, 1000);
        let (_a, _b) = (l.acquire(2 * MIB).await, l.acquire(2 * MIB).await);
        assert!(blocked(&l, 2 * MIB).await);
        assert!(!blocked(&l, MIB).await);
        assert!(!blocked(&l, 1024).await);
    }

    #[test]
    fn parts_add_up_to_the_raw_size_exactly() {
        // 1000 raw bytes compressed to 301 stored bytes, in parts of 100: proportional, and the last part rounds up.
        let (size, stored) = (1000u64, 301usize);
        let mut total = 0;
        let mut shares = vec![];
        for start in (0..stored).step_by(100) {
            let end = (start + 100).min(stored);
            let share = raw_done(size, stored, end) - raw_done(size, stored, start);
            shares.push(share);
            total += share;
        }
        assert_eq!(total, size);
        assert_eq!(shares[..3], [332, 332, 332]);
        assert_eq!(raw_done(size, stored, 0), 0);
        assert_eq!(raw_done(u64::MAX, 10, 5), u64::MAX / 2);
    }

    #[test]
    fn report_statuses_map_to_what_happens_next() {
        use crate::api::report_outcome;
        assert_eq!(report_outcome(204), ReportOutcome::Sent);
        for retry in [429, 500, 502, 503] {
            assert_eq!(report_outcome(retry), ReportOutcome::Retry, "{retry}");
        }
        for stop in [401, 403, 404, 405, 409, 410] {
            assert_eq!(report_outcome(stop), ReportOutcome::Stop, "{stop}");
        }
    }

    /// Answers with the scripted outcomes in order (then `Sent`), and records what was reported.
    #[derive(Clone, Default)]
    struct Fake {
        script: Arc<std::sync::Mutex<Vec<ReportOutcome>>>,
        seen: Arc<std::sync::Mutex<Vec<u64>>>,
    }

    impl Fake {
        fn scripted(outcomes: &[ReportOutcome]) -> Fake {
            let f = Fake::default();
            f.script.lock().unwrap().extend(outcomes.iter().rev());
            f
        }
        fn seen(&self) -> Vec<u64> {
            self.seen.lock().unwrap().clone()
        }
        /// Waits for the first report: on a busy machine a timer can fire much later than asked.
        async fn first_report(&self) {
            let seen = async {
                while self.seen().is_empty() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(60), seen)
                .await
                .expect("no report within a minute");
        }
    }

    impl ProgressSink for Fake {
        async fn report(&self, uploaded: u64) -> ReportOutcome {
            self.seen.lock().unwrap().push(uploaded);
            self.script
                .lock()
                .unwrap()
                .pop()
                .unwrap_or(ReportOutcome::Sent)
        }
    }

    #[tokio::test]
    async fn reports_only_news_and_retries_until_taken() {
        let (up, fake) = (Uploaded::default(), Fake::scripted(&[ReportOutcome::Retry]));
        let mut r = Reporter::new(up.clone(), fake.clone());
        r.tick().await; // nothing uploaded yet: no report
        up.add(10);
        r.tick().await; // 429/5xx: not taken
        r.tick().await; // sent again
        r.tick().await; // no news
        up.add(5);
        r.tick().await;
        assert_eq!(fake.seen(), [10, 10, 15]);
        assert!(!r.stopped());
    }

    #[tokio::test]
    async fn an_older_server_stops_the_reports_for_the_run() {
        let (up, fake) = (Uploaded::default(), Fake::scripted(&[ReportOutcome::Stop]));
        let mut r = Reporter::new(up.clone(), fake.clone());
        up.add(10);
        r.tick().await;
        up.add(10);
        r.tick().await;
        assert_eq!(fake.seen(), [10]);
        assert!(r.stopped());
    }

    #[tokio::test]
    async fn run_reports_on_ticks_and_hands_back_for_the_final_report() {
        let (up, fake) = (Uploaded::default(), Fake::default());
        let (stop_tx, stop) = oneshot::channel();
        let task = tokio::spawn(
            Reporter::new(up.clone(), fake.clone()).run(Duration::from_millis(20), stop),
        );
        up.add(7);
        fake.first_report().await;
        // Time for more ticks. A slow machine has fewer of them, which can't fail the test.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(fake.seen(), [7], "one report per change, not per tick");
        up.add(3);
        stop_tx.send(()).unwrap();
        let mut r = task.await.unwrap();
        r.tick().await;
        assert_eq!(fake.seen(), [7, 10]);
    }

    #[tokio::test]
    async fn a_stopped_reporter_still_waits_for_the_uploads() {
        let (up, fake) = (Uploaded::default(), Fake::scripted(&[ReportOutcome::Stop]));
        let (stop_tx, stop) = oneshot::channel();
        up.add(1);
        let task = tokio::spawn(
            Reporter::new(up.clone(), fake.clone()).run(Duration::from_millis(10), stop),
        );
        fake.first_report().await;
        assert!(!task.is_finished());
        stop_tx.send(()).unwrap();
        let mut r = task.await.unwrap();
        up.add(1);
        r.tick().await;
        assert_eq!(fake.seen(), [1]);
    }
}
