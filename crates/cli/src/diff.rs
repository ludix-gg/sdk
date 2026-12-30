//! `ldx diff`: what `ldx push` would change on a channel, or what changed between two releases. It creates no draft,
//! uploads nothing and leaves the folder as it is; it only remembers file hashes for the next run ([`crate::hashes`]).
//!
//! A folder or zip is scanned exactly as `push` scans it (ludix.toml, the default exclusions, `include`), and compared
//! with the release the channel points at, read and signature-checked the way `sync` and `verify` read it (a private
//! channel through `/play/v1` with the project token).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::model::{Manifest, Policy};
use ludix_core::paths::fold;
use ludix_core::play::PlayFetcher;
use ludix_core::sign::{verify, PublicKey};
use ludix_core::state::LocalState;
use ludix_core::sync::{resolve_channel, Remote, Resolved};
use ludix_core::system::WINDOWS;
use ludix_core::CoreError;
use serde_json::{json, Value};

use crate::api::Api;
use crate::config::Config;
use crate::hashes::Hashes;
use crate::out::Out;
use crate::push::skipped_notice;
use crate::scan::{scan_with, zip_config, ScannedFile, CONFIG_FILE};
use crate::syncing::{channel_fetcher, Endpoints};
use crate::ui::render::{count, size};
use crate::ui::{paint, Kind};

/// The steps of `ldx diff` for a folder or zip, as the live view lists them.
pub const STEPS: [&str; 3] = ["Read channel", "Scan files", "Check uploads"];
/// The step of `ldx diff OLD NEW`.
pub const STEP_RELEASES: &str = "Read releases";

/// How many files of each kind are listed without `--verbose`.
const SHOWN: usize = 20;

/// How many hashes one "which blobs are missing" request asks about.
const MISSING_BATCH: usize = 1000;

/// What `ldx diff`'s arguments name. The rule: one argument is a folder or zip (compared with `--channel`); two are
/// release versions, older first. A single argument that is not on disk is an error that says so, never a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Folder(PathBuf),
    Releases { old: String, new: String },
}

/// Reads `ldx diff`'s positional arguments (see [`Target`]).
pub fn target(args: &[String]) -> Result<Target> {
    match args {
        [one] => {
            let p = PathBuf::from(one);
            if !p.exists() {
                bail!(
                    "no folder or zip at {one}; to compare two releases, give both versions (ldx diff 2.0.5 2.0.6)"
                );
            }
            Ok(Target::Folder(p))
        }
        [old, new] => Ok(Target::Releases {
            old: old.clone(),
            new: new.clone(),
        }),
        _ => bail!("give a folder or zip, or two release versions"),
    }
}

/// One file of a release, or of a scanned folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub policy: Policy,
}

/// One side of a comparison: its files and its remove list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Side {
    pub files: Vec<Entry>,
    pub remove: Vec<String>,
}

impl Side {
    pub fn from_manifest(m: &Manifest) -> Side {
        Side {
            files: m
                .files
                .iter()
                .map(|f| Entry {
                    path: f.path.clone(),
                    size: f.size,
                    sha256: f.sha256.clone(),
                    policy: f.policy,
                })
                .collect(),
            remove: m.remove.clone(),
        }
    }

    /// What a push of `files` with ludix.toml's `remove` would publish.
    pub fn from_scan(files: &[ScannedFile], remove: Option<&[String]>) -> Side {
        Side {
            files: files
                .iter()
                .map(|f| Entry {
                    path: f.path.clone(),
                    size: f.size,
                    sha256: f.sha256.clone(),
                    policy: f.policy,
                })
                .collect(),
            remove: remove.map(<[String]>::to_vec).unwrap_or_default(),
        }
    }
}

/// What changes from one side to the other. Paths match as players' file systems match them (case-insensitively);
/// a file whose content or spelling changed is `changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    pub added: Vec<Entry>,
    /// (old, new)
    pub changed: Vec<(Entry, Entry)>,
    pub removed: Vec<Entry>,
    pub unchanged: Vec<Entry>,
    /// Files on both sides whose policy (managed or preserve) changes: players notice those even when the content is
    /// the same. (old, new)
    pub policy: Vec<(Entry, Entry)>,
    /// Remove-list entries the new side adds, and ones it drops.
    pub remove_added: Vec<String>,
    pub remove_dropped: Vec<String>,
}

impl Diff {
    pub fn differs(&self) -> bool {
        !(self.added.is_empty()
            && self.changed.is_empty()
            && self.removed.is_empty()
            && self.policy.is_empty()
            && self.remove_added.is_empty()
            && self.remove_dropped.is_empty())
    }
}

/// Compares `old` with `new`. Every list is in path order.
pub fn compare(old: &Side, new: &Side) -> Diff {
    let olds: BTreeMap<String, &Entry> = old.files.iter().map(|f| (fold(&f.path), f)).collect();
    let news: BTreeMap<String, &Entry> = new.files.iter().map(|f| (fold(&f.path), f)).collect();
    let mut d = Diff::default();
    for (key, n) in &news {
        match olds.get(key) {
            None => d.added.push((*n).clone()),
            Some(o) => {
                if o.sha256 == n.sha256 && o.path == n.path {
                    d.unchanged.push((*n).clone());
                } else {
                    d.changed.push(((*o).clone(), (*n).clone()));
                }
                if o.policy != n.policy {
                    d.policy.push(((*o).clone(), (*n).clone()));
                }
            }
        }
    }
    for (key, o) in &olds {
        if !news.contains_key(key) {
            d.removed.push((*o).clone());
        }
    }
    let (or, nr): (BTreeSet<&String>, BTreeSet<&String>) =
        (old.remove.iter().collect(), new.remove.iter().collect());
    d.remove_added = nr.difference(&or).map(|s| (*s).clone()).collect();
    d.remove_dropped = or.difference(&nr).map(|s| (*s).clone()).collect();
    for l in [&mut d.added, &mut d.removed, &mut d.unchanged] {
        l.sort_by(|a, b| a.path.cmp(&b.path));
    }
    for l in [&mut d.changed, &mut d.policy] {
        l.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    }
    d
}

/// The contents a push would have to send: each new or changed file's content once, leaving out content the old side
/// already has (a published release's blobs are stored). Sorted by hash.
pub fn upload_candidates(old: &Side, d: &Diff) -> Vec<(String, u64)> {
    let held: BTreeSet<&str> = old.files.iter().map(|f| f.sha256.as_str()).collect();
    let mut out: BTreeMap<String, u64> = BTreeMap::new();
    for e in d.added.iter().chain(d.changed.iter().map(|(_, n)| n)) {
        if !held.contains(e.sha256.as_str()) {
            out.insert(e.sha256.clone(), e.size);
        }
    }
    out.into_iter().collect()
}

/// What "To upload" says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToUpload {
    /// What push would really send: the server said which contents it lacks.
    Exact { files: usize, bytes: u64 },
    /// The server can't say which contents it already has: new contents not in the channel's release, an upper bound.
    AtMost { files: usize, bytes: u64 },
}

/// One side's name in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    Folder(String),
    Channel {
        channel: String,
        version: String,
        release_id: String,
    },
    /// A channel with no release yet: everything is new.
    EmptyChannel(String),
    Release {
        version: String,
        release_id: String,
    },
}

impl Label {
    fn text(&self) -> String {
        match self {
            Label::Folder(p) => p.clone(),
            Label::Channel {
                channel, version, ..
            } => format!("channel {channel} ({version})"),
            Label::EmptyChannel(c) => format!("channel {c} (no release yet)"),
            Label::Release { version, .. } => version.clone(),
        }
    }

    fn json(&self) -> Value {
        match self {
            Label::Folder(p) => json!({"kind": "folder", "path": p}),
            Label::Channel {
                channel,
                version,
                release_id,
            } => {
                json!({"kind": "channel", "channel": channel, "version": version, "release_id": release_id})
            }
            Label::EmptyChannel(c) => {
                json!({"kind": "channel", "channel": c, "version": null, "release_id": null})
            }
            Label::Release {
                version,
                release_id,
            } => json!({"kind": "release", "version": version, "release_id": release_id}),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Report {
    pub old: Label,
    pub new: Label,
    pub diff: Diff,
    /// None between two releases (nothing would be uploaded).
    pub upload: Option<ToUpload>,
}

fn policy_name(p: Policy) -> &'static str {
    match p {
        Policy::Managed => "managed",
        Policy::Preserve => "preserve",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", count(n as u64), if n == 1 { one } else { many })
}

impl Report {
    /// The lines `ldx diff` prints: a summary, the files that change (the first of each kind, or
    /// all with `verbose`), and "To upload".
    pub fn lines(&self, verbose: bool) -> Vec<String> {
        let d = &self.diff;
        let bytes = |l: &mut dyn Iterator<Item = &Entry>| l.map(|e| e.size).sum::<u64>();
        /// Color, mark, count, its label for one and for many, total size.
        type Row = (
            Kind,
            &'static str,
            usize,
            &'static str,
            &'static str,
            Option<u64>,
        );
        let rows: Vec<Row> = [
            (
                Kind::Ok,
                "+",
                d.added.len(),
                "new file",
                "new files",
                Some(bytes(&mut d.added.iter())),
            ),
            (
                Kind::Note,
                "~",
                d.changed.len(),
                "changed file",
                "changed files",
                Some(bytes(&mut d.changed.iter().map(|(_, n)| n))),
            ),
            (
                Kind::Bad,
                "-",
                d.removed.len(),
                "removed file",
                "removed files",
                None,
            ),
            (
                Kind::Dim,
                "=",
                d.unchanged.len(),
                "unchanged",
                "unchanged",
                None,
            ),
        ]
        .into_iter()
        .chain(
            [
                (
                    Kind::Note,
                    "!",
                    d.policy.len(),
                    "file changes policy",
                    "files change policy",
                ),
                (
                    Kind::Bad,
                    "x",
                    d.remove_added.len(),
                    "added to the remove list",
                    "added to the remove list",
                ),
                (
                    Kind::Note,
                    "x",
                    d.remove_dropped.len(),
                    "dropped from the remove list",
                    "dropped from the remove list",
                ),
            ]
            .into_iter()
            .filter(|r| r.2 > 0)
            .map(|(k, m, n, one, many)| (k, m, n, one, many, None)),
        )
        .collect();
        let width = rows
            .iter()
            .map(|r| count(r.2 as u64).len())
            .max()
            .unwrap_or(1);
        let label_width = rows
            .iter()
            .filter(|r| r.5.is_some())
            .map(|r| if r.2 == 1 { r.3 } else { r.4 }.len())
            .max()
            .unwrap_or(0);
        let mut out = vec![format!(
            "{} compared with {}",
            self.new.text(),
            self.old.text()
        )];
        for (kind, mark, n, one, many, b) in &rows {
            let label = if *n == 1 { *one } else { *many };
            let mut line = format!("  {mark} {:>width$} {label}", count(*n as u64));
            if let Some(b) = b.filter(|_| *n > 0) {
                let pad = label_width - label.len();
                line.push_str(&format!("{:pad$}  {:>8}", "", size(b)));
            }
            out.push(paint(*kind, line.trim_end()));
        }
        // The files that change, by name; the unchanged ones stay a count.
        let shown = if verbose { usize::MAX } else { SHOWN };
        let mut group = |lines: Vec<String>| {
            let more = lines.len().saturating_sub(shown);
            out.extend(lines.into_iter().take(shown));
            if more > 0 {
                let n = count(more as u64);
                out.push(paint(
                    Kind::Dim,
                    &format!("  ... and {n} more (--verbose lists them all)"),
                ));
            }
        };
        group(
            (d.added.iter())
                .map(|e| format!("{} {}  {}", paint(Kind::Ok, "+"), e.path, size(e.size)))
                .collect(),
        );
        group(
            (d.changed.iter())
                .map(|(o, n)| {
                    let renamed = if o.path != n.path {
                        format!(" (was {})", o.path)
                    } else {
                        String::new()
                    };
                    let (mark, new, old) = (paint(Kind::Note, "~"), size(n.size), size(o.size));
                    format!("{mark} {}  {new} (was {old}){renamed}", n.path)
                })
                .collect(),
        );
        group(
            (d.removed.iter())
                .map(|e| format!("{} {}", paint(Kind::Bad, "-"), e.path))
                .collect(),
        );
        group(
            (d.policy.iter())
                .map(|(o, n)| {
                    let (old, new) = (policy_name(o.policy), policy_name(n.policy));
                    format!("{} {}  {old} -> {new}", paint(Kind::Note, "!"), n.path)
                })
                .collect(),
        );
        group(
            (d.remove_added.iter())
                .map(|r| format!("{} remove {r}", paint(Kind::Bad, "x")))
                .chain(
                    (d.remove_dropped.iter())
                        .map(|r| format!("{} no longer remove {r}", paint(Kind::Note, "x"))),
                )
                .collect(),
        );
        match self.upload {
            Some(ToUpload::Exact { bytes: 0, .. }) => {
                out.push("To upload: nothing (Ludix has every file already)".to_string())
            }
            Some(ToUpload::Exact { bytes, .. }) => out.push(format!("To upload: {}", size(bytes))),
            Some(ToUpload::AtMost { bytes: 0, .. }) => out.push("To upload: nothing".to_string()),
            Some(ToUpload::AtMost { bytes, .. }) => out.push(format!(
                "To upload: up to {} (files Ludix already has from older releases are skipped when you push)",
                size(bytes)
            )),
            None => {}
        }
        out
    }

    /// `--json`.
    pub fn json(&self) -> Value {
        let d = &self.diff;
        let entry = |e: &Entry| json!({"path": e.path, "size": e.size, "sha256": e.sha256, "policy": policy_name(e.policy)});
        json!({
            "old": self.old.json(),
            "new": self.new.json(),
            "differs": d.differs(),
            "added": d.added.iter().map(entry).collect::<Vec<_>>(),
            "changed": d.changed.iter().map(|(o, n)| json!({
                "path": n.path, "size": n.size, "sha256": n.sha256,
                "old_path": o.path, "old_size": o.size, "old_sha256": o.sha256,
            })).collect::<Vec<_>>(),
            "removed": d.removed.iter().map(entry).collect::<Vec<_>>(),
            "unchanged": d.unchanged.len(),
            "policy_changed": d.policy.iter().map(|(o, n)| json!({
                "path": n.path, "from": policy_name(o.policy), "to": policy_name(n.policy),
            })).collect::<Vec<_>>(),
            "remove_added": d.remove_added,
            "remove_dropped": d.remove_dropped,
            "upload": match self.upload {
                Some(ToUpload::Exact { files, bytes }) => json!({"files": files, "bytes": bytes, "exact": true}),
                Some(ToUpload::AtMost { files, bytes }) => json!({"files": files, "bytes": bytes, "exact": false}),
                None => Value::Null,
            },
        })
    }
}

/// Where the channel's release is read and how its signature is checked.
pub struct DiffArgs {
    pub project: String,
    /// The project token, when ldx is logged in: private channels, releases by version, the project's key and which
    /// contents Ludix already has.
    pub token: Option<String>,
    /// `--public-key`; without it, the project's key from the API (needs the token).
    pub public_key: Option<String>,
    pub channel: String,
    pub config: Option<PathBuf>,
    /// `--json`: no progress lines on stdout, the report as one JSON object.
    pub json: bool,
    pub verbose: bool,
    /// `--rehash`: read every file, trusting no remembered hash.
    pub rehash: bool,
    /// Where hashes are remembered between runs ([`crate::hashes`]); None: every file is read.
    pub hash_cache: Option<PathBuf>,
}

/// `ldx diff` with the built-in endpoints. Prints the report and returns it.
pub async fn run_diff(a: &DiffArgs, t: &Target, out: &dyn Out) -> Result<Report> {
    run_diff_at(&Endpoints::built_in(), a, t, out).await
}

/// [`run_diff`] against `ep` (tests).
pub async fn run_diff_at(
    ep: &Endpoints,
    a: &DiffArgs,
    t: &Target,
    out: &dyn Out,
) -> Result<Report> {
    let report = match t {
        Target::Folder(input) => folder(ep, a, input, out).await?,
        Target::Releases { old, new } => releases(ep, a, old, new, out).await?,
    };
    if a.json {
        out.result(&serde_json::to_string_pretty(&report.json())?);
    } else {
        for l in report.lines(a.verbose) {
            out.result(&l);
        }
    }
    Ok(report)
}

fn api(ep: &Endpoints, a: &DiffArgs) -> Option<Api> {
    a.token
        .as_deref()
        .map(|t| Api::with_base(&ep.api, &a.project, t))
}

/// `--public-key`, else the project's own key from the API.
async fn public_key(ep: &Endpoints, a: &DiffArgs) -> Result<PublicKey> {
    let text = match (&a.public_key, api(ep, a)) {
        (Some(k), _) => k.clone(),
        (None, Some(api)) => api.project_public_key().await?.ok_or_else(|| {
            anyhow!("Ludix didn't send this game's public key; pass --public-key (the console shows it under the game's settings)")
        })?,
        (None, None) => bail!("not logged in to this game: run ldx login, or pass --public-key"),
    };
    PublicKey::from_base64(&text).context("bad --public-key")
}

fn load_config(input: &Path, config: Option<&Path>) -> Result<Config> {
    if let Some(p) = config {
        return Config::load(p);
    }
    if input.is_dir() {
        let default = input.join(CONFIG_FILE);
        return if default.is_file() {
            Config::load(&default)
        } else {
            Ok(Config::default())
        };
    }
    Ok(zip_config(input)?.unwrap_or_default())
}

async fn folder(ep: &Endpoints, a: &DiffArgs, input: &Path, out: &dyn Out) -> Result<Report> {
    // The channel first: a login, key or channel problem shows at once, not after hashing a whole game.
    out.step(STEPS[0]);
    let cfg = load_config(input, a.config.as_deref())?;
    let key = public_key(ep, a).await?;
    let fetcher = channel_fetcher(ep, &a.project, &a.channel, a.token.as_deref()).await?;
    let remote = Remote::new(fetcher, a.project.clone(), key);
    let state = LocalState::default();
    let resolved = resolve_channel(&remote, &state, &a.channel, Some(WINDOWS)).await;
    let (old, old_label) = match resolved {
        Ok(Resolved::Current { manifest, .. }) => (
            Side::from_manifest(&manifest),
            Label::Channel {
                channel: a.channel.clone(),
                version: manifest.version.clone(),
                release_id: manifest.release_id.clone(),
            },
        ),
        // No local state: never stale.
        Ok(Resolved::Stale { .. }) => unreachable!("no last seq to be stale against"),
        // Without a token a private channel looks the same as an empty one: don't call it empty.
        Err(CoreError::NotFound(rel)) if a.token.is_none() && rel.contains("/channels/") => bail!(
            "channel {} has no public release; if it is private, run ldx login",
            a.channel
        ),
        // Only a missing pointer means "no release yet"; a missing manifest is an error.
        Err(CoreError::NotFound(rel)) if rel.contains("/channels/") => {
            (Side::default(), Label::EmptyChannel(a.channel.clone()))
        }
        Err(e) => {
            return Err(
                anyhow::Error::new(e).context(format!("could not read channel {}", a.channel))
            )
        }
    };
    out.done(Some(&match &old_label {
        Label::Channel { version, .. } => format!("{} ({})", a.channel, version),
        _ => format!("{} has no release yet", a.channel),
    }));

    out.step(STEPS[1]);
    let scanned = {
        let (input, cfg) = (input.to_path_buf(), cfg.clone());
        let (cache, trust) = (a.hash_cache.clone(), !a.rehash);
        tokio::task::spawn_blocking(move || {
            let hashes = cache.and_then(|c| Hashes::open(&c, &input, trust));
            scan_with(&input, &cfg, hashes)
        })
        .await??
    };
    if let Some(line) = skipped_notice(&scanned.skipped) {
        out.warn(&line);
    }
    let total: u64 = scanned.files.iter().map(|f| f.size).sum();
    out.done(Some(&format!(
        "{} files, {}",
        count(scanned.files.len() as u64),
        size(total)
    )));
    let new = Side::from_scan(&scanned.files, cfg.remove.as_deref());

    let diff = compare(&old, &new);
    out.step(STEPS[2]);
    let candidates = upload_candidates(&old, &diff);
    let upload = to_upload(api(ep, a).as_ref(), &candidates).await?;
    out.done(Some(&match upload {
        ToUpload::Exact { files, bytes } => format!(
            "{} to upload ({})",
            plural(files, "file", "files"),
            size(bytes)
        ),
        ToUpload::AtMost { bytes, .. } => format!("up to {}", size(bytes)),
    }));
    Ok(Report {
        old: old_label,
        new: Label::Folder(input.display().to_string()),
        diff,
        upload: Some(upload),
    })
}

/// Asks the server which of `candidates` it lacks; without that answer (no token, or a server without the endpoint),
/// all of them, as an upper bound.
async fn to_upload(api: Option<&Api>, candidates: &[(String, u64)]) -> Result<ToUpload> {
    let at_most = ToUpload::AtMost {
        files: candidates.len(),
        bytes: candidates.iter().map(|c| c.1).sum(),
    };
    let Some(api) = api else { return Ok(at_most) };
    if candidates.is_empty() {
        return Ok(ToUpload::Exact { files: 0, bytes: 0 });
    }
    let mut missing = BTreeSet::new();
    for batch in candidates.chunks(MISSING_BATCH) {
        let shas: Vec<&str> = batch.iter().map(|c| c.0.as_str()).collect();
        match api.missing_blobs(&shas).await? {
            Some(m) => missing.extend(m),
            None => return Ok(at_most),
        }
    }
    let sent: Vec<&(String, u64)> = candidates
        .iter()
        .filter(|c| missing.contains(&c.0))
        .collect();
    Ok(ToUpload::Exact {
        files: sent.len(),
        bytes: sent.iter().map(|c| c.1).sum(),
    })
}

async fn releases(
    ep: &Endpoints,
    a: &DiffArgs,
    old: &str,
    new: &str,
    out: &dyn Out,
) -> Result<Report> {
    out.step(STEP_RELEASES);
    let Some(api) = api(ep, a) else {
        bail!("comparing releases needs a login to this game: run ldx login");
    };
    let key = public_key(ep, a).await?;
    let list = api.list_releases().await?;
    let find = |v: &str| {
        list.iter()
            .find(|r| r.version == v && r.status == "published")
            .ok_or_else(|| anyhow!("no published release with version {v}"))
    };
    let (o, n) = (find(old)?, find(new)?);
    let token = a.token.clone().expect("checked above");
    let mut sides = Vec::new();
    for r in [o, n] {
        let fetcher: Arc<dyn Fetcher> = if r.visibility.as_deref() == Some("private") {
            let url = reqwest::Url::parse(&ep.api)
                .with_context(|| format!("bad built-in API URL {:?}", ep.api))?;
            Arc::new(PlayFetcher::with_token(url, token.clone()))
        } else {
            let url = reqwest::Url::parse(&ep.cdn)
                .with_context(|| format!("bad built-in CDN URL {:?}", ep.cdn))?;
            Arc::new(HttpFetcher::new(url))
        };
        let private = r.visibility.as_deref() == Some("private");
        let m = match release_manifest(fetcher.as_ref(), &a.project, &r.release_id, &key).await {
            // Ludix gives out a private release's file list only through a private channel that has (or lately had) it.
            // Only this refusal means that: a rate limit, a refused token or a missing file keeps its own text.
            Err(e)
                if private
                    && matches!(
                        e.downcast_ref(),
                        Some(CoreError::Play { code, .. }) if code == "not_in_channel"
                    ) =>
            {
                bail!(
                    "can't compare release {v}: it is private, and ldx can read a private release only while it is on a \
                     private channel, or was recently. Set it on a private channel, then run ldx diff again",
                    v = r.version
                )
            }
            m => m.with_context(|| format!("could not read release {}", r.version))?,
        };
        sides.push(Side::from_manifest(&m));
    }
    let diff = compare(&sides[0], &sides[1]);
    out.done(Some(&format!("{} and {}", o.version, n.version)));
    Ok(Report {
        old: Label::Release {
            version: o.version.clone(),
            release_id: o.release_id.clone(),
        },
        new: Label::Release {
            version: n.version.clone(),
            release_id: n.release_id.clone(),
        },
        diff,
        upload: None,
    })
}

/// A release's manifest, with its signature checked and its ids matched.
pub async fn release_manifest(
    fetcher: &dyn Fetcher,
    project: &str,
    release_id: &str,
    key: &PublicKey,
) -> Result<Manifest> {
    let rel = format!("p/{project}/releases/{release_id}.json");
    let data = fetcher.get(&rel).await?;
    let sig = fetcher.get(&format!("{rel}.sig")).await?;
    let sig = std::str::from_utf8(&sig).map_err(|_| CoreError::BadSignature)?;
    verify(key, &data, sig)?;
    let m = Manifest::parse(&data)?;
    if m.project_id != project || m.release_id != release_id {
        bail!(
            "manifest is {}/{}, expected {project}/{release_id}",
            m.project_id,
            m.release_id
        );
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(path: &str, sha: &str, size: u64) -> Entry {
        Entry {
            path: path.into(),
            size,
            sha256: sha.repeat(64 / sha.len()),
            policy: Policy::Managed,
        }
    }

    #[test]
    fn one_argument_is_a_folder_two_are_versions() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_string_lossy().to_string();
        assert_eq!(
            target(std::slice::from_ref(&p)).unwrap(),
            Target::Folder(PathBuf::from(&p))
        );
        // A folder named like a version is still a folder.
        let v = dir.path().join("2.0.5");
        std::fs::create_dir(&v).unwrap();
        let vs = v.to_string_lossy().to_string();
        assert_eq!(
            target(std::slice::from_ref(&vs)).unwrap(),
            Target::Folder(v)
        );
        assert_eq!(
            target(&["2.0.5".into(), "2.0.6".into()]).unwrap(),
            Target::Releases {
                old: "2.0.5".into(),
                new: "2.0.6".into()
            }
        );
        let err = target(&["2.0.5-missing".into()]).unwrap_err().to_string();
        assert!(err.contains("no folder or zip at 2.0.5-missing"), "{err}");
        assert!(err.contains("ldx diff 2.0.5 2.0.6"), "{err}");
        assert!(target(&[]).is_err());
    }

    #[test]
    fn compare_sorts_files_into_new_changed_removed_unchanged() {
        let old = Side {
            files: vec![
                e("a", "1", 1),
                e("b", "2", 2),
                e("c", "3", 3),
                e("Case.txt", "4", 4),
            ],
            remove: vec!["logs/".into(), "old.dll".into()],
        };
        let mut pres = e("a", "1", 1);
        pres.policy = Policy::Preserve;
        let new = Side {
            files: vec![pres, e("b", "9", 20), e("d", "5", 5), e("case.txt", "4", 4)],
            remove: vec!["old.dll".into(), "cache/".into()],
        };
        let d = compare(&old, &new);
        assert_eq!(
            d.added.iter().map(|x| x.path.as_str()).collect::<Vec<_>>(),
            ["d"]
        );
        assert_eq!(
            d.changed
                .iter()
                .map(|x| x.1.path.as_str())
                .collect::<Vec<_>>(),
            ["b", "case.txt"],
            "content or spelling changed"
        );
        assert_eq!(
            d.removed
                .iter()
                .map(|x| x.path.as_str())
                .collect::<Vec<_>>(),
            ["c"]
        );
        assert_eq!(
            d.unchanged
                .iter()
                .map(|x| x.path.as_str())
                .collect::<Vec<_>>(),
            ["a"]
        );
        assert_eq!(d.policy.len(), 1);
        assert_eq!(d.policy[0].1.policy, Policy::Preserve);
        assert_eq!(d.remove_added, ["cache/"]);
        assert_eq!(d.remove_dropped, ["logs/"]);
        assert!(d.differs());
        assert!(!compare(&old, &old).differs());
    }

    #[test]
    fn upload_counts_each_new_content_once_and_not_what_the_release_has() {
        let old = Side {
            files: vec![e("a", "1", 10)],
            remove: vec![],
        };
        // "b" is new content, twice; "c" moves "a"'s content to a new path (stored already).
        let new = Side {
            files: vec![e("b", "2", 7), e("b2", "2", 7), e("c", "1", 10)],
            remove: vec![],
        };
        let d = compare(&old, &new);
        assert_eq!(upload_candidates(&old, &d), [("2".repeat(64), 7)]);
    }

    #[test]
    fn lines_show_counts_sizes_and_the_upload() {
        let old = Side {
            files: vec![e("a", "1", 1_000_000), e("gone", "3", 5)],
            remove: vec![],
        };
        let new = Side {
            files: vec![
                e("a", "2", 2_000_000),
                e("n1", "4", 34_000_000),
                e("n2", "5", 3),
            ],
            remove: vec!["logs/".into()],
        };
        let report = Report {
            old: Label::Channel {
                channel: "live".into(),
                version: "2.0.5".into(),
                release_id: "rel_x".into(),
            },
            new: Label::Folder("./Game".into()),
            diff: compare(&old, &new),
            upload: Some(ToUpload::Exact {
                files: 2,
                bytes: 36_000_000,
            }),
        };
        let l = report.lines(false);
        assert_eq!(l[0], "./Game compared with channel live (2.0.5)");
        assert_eq!(l[1], "  + 2 new files        34 MB");
        assert_eq!(l[2], "  ~ 1 changed file    2.0 MB");
        assert_eq!(l[3], "  - 1 removed file");
        assert_eq!(l[4], "  = 0 unchanged");
        assert_eq!(l[5], "  x 1 added to the remove list");
        assert_eq!(
            l[6], "+ n1  34 MB",
            "the files to push are named without --verbose"
        );
        assert_eq!(l.last().unwrap(), "To upload: 36 MB");
        let verbose = report.lines(true);
        assert!(
            verbose.contains(&"~ a  2.0 MB (was 1.0 MB)".to_string()),
            "{verbose:?}"
        );
        assert!(verbose.contains(&"- gone".to_string()), "{verbose:?}");
        assert!(
            verbose.contains(&"x remove logs/".to_string()),
            "{verbose:?}"
        );
        let at_most = Report {
            upload: Some(ToUpload::AtMost {
                files: 2,
                bytes: 36_000_000,
            }),
            ..report.clone()
        };
        assert!(at_most
            .lines(false)
            .last()
            .unwrap()
            .starts_with("To upload: up to 36 MB ("));
        let j = report.json();
        assert_eq!(j["differs"], true);
        assert_eq!(j["upload"]["exact"], true);
        assert_eq!(j["old"]["version"], "2.0.5");
        assert_eq!(j["remove_added"][0], "logs/");
    }
}
