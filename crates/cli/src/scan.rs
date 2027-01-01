//! Turns a directory or zip into the list of files a release contains.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use ludix_core::hash::{sha256_file, sha256_reader};
use ludix_core::links::LinkEntry;
use ludix_core::model::Policy;
use ludix_core::paths::validate_file_path;
use ludix_core::state::STATE_DIR;
use ludix_core::system::{LINUX, WINDOWS};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use walkdir::WalkDir;

use crate::config::{Config, IgnoreMatcher};
use crate::hashes::{Hashes, Stamp};
use crate::programs::{self, Program};

pub const CONFIG_FILE: &str = "ludix.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Dir(PathBuf),
    /// An entry of a zip.
    Zip {
        archive: Arc<Zip>,
        index: usize,
    },
}

/// How many times one zip is open at once. Each holds the zip's whole list in memory.
const ZIP_HANDLES: usize = 8;

/// A zip that is read from several threads. Opening one reads its whole list, which takes a while for a zip of many
/// files, so the open ones are kept and shared.
pub struct Zip {
    path: PathBuf,
    open: [Mutex<Option<zip::ZipArchive<File>>>; ZIP_HANDLES],
    next: AtomicUsize,
}

impl Zip {
    fn new(path: &Path) -> Arc<Zip> {
        Arc::new(Zip {
            path: path.to_path_buf(),
            open: Default::default(),
            next: AtomicUsize::new(0),
        })
    }

    /// Reads an entry with `read`; waits while every open archive is in use.
    fn entry<T>(&self, index: usize, read: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        let free = self.open.iter().find_map(|o| o.try_lock().ok());
        let mut open = free.unwrap_or_else(|| {
            let i = self.next.fetch_add(1, Ordering::Relaxed) % ZIP_HANDLES;
            self.open[i].lock().unwrap_or_else(|e| e.into_inner())
        });
        if open.is_none() {
            let file = File::open(&self.path)
                .with_context(|| format!("cannot read {}", self.path.display()))?;
            *open = Some(zip::ZipArchive::new(file)?);
        }
        let archive = open.as_mut().expect("opened above");
        let mut entry = archive.by_index(index)?;
        read(&mut entry)
    }
}

impl std::fmt::Debug for Zip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Zip").field(&self.path).finish()
    }
}

impl PartialEq for Zip {
    fn eq(&self, other: &Zip) -> bool {
        self.path == other.path
    }
}

impl Eq for Zip {}

/// Whose files are scanned. A Windows build is read as it always was; the others keep links, note what may be run, and
/// leave out what a Mac adds to folders and zips ([`is_mac_clutter`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Windows,
    Mac,
    Linux,
    /// Files for several systems (`--common`).
    Common,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub policy: Policy,
    pub source: Source,
    /// May be run as a program (never set for Windows).
    pub exec: bool,
    /// What its first bytes say (not read for Windows).
    pub program: Program,
}

/// Files and folders that `ldx push` leaves out by name unless `include` in ludix.toml names them: version control
/// (a `.git` file too, as in worktrees and submodules) and environment files, which usually hold secrets. They rarely
/// belong in a game, and a release is public.
pub const SKIPPED_BY_DEFAULT: &[&str] = &[".git", ".svn/", ".hg/", ".env", ".env.*"];

/// Files left out only when they hold a private key ([`holds_private_key`]): a CA bundle (`cacert.pem`) or game data
/// named `.key` ships.
pub const KEY_FILES: &[&str] = &["*.pem", "*.key"];

/// How much of a [`KEY_FILES`] file is read to look for a private key (all of it, up to this).
pub const KEY_SCAN_LIMIT: u64 = 1024 * 1024;

/// Whether `data` holds a private key: a PEM block `-----BEGIN ... PRIVATE KEY-----` (PKCS#8, RSA, EC, DSA,
/// OPENSSH, ENCRYPTED) or a PuTTY key file, anywhere in it (a bundle can put a certificate first).
pub fn holds_private_key(data: &[u8]) -> bool {
    static RE: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| {
        regex::bytes::Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|PuTTY-User-Key-File-")
            .unwrap()
    });
    RE.is_match(data)
}

fn read_key_scan(r: impl Read) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    r.take(KEY_SCAN_LIMIT).read_to_end(&mut v)?;
    Ok(v)
}

impl Target {
    /// The system whose rule says which names are the same.
    fn names_as(self) -> &'static str {
        match self {
            Target::Windows => WINDOWS,
            _ => LINUX,
        }
    }
}

/// The Finder's own files: `.DS_Store`, a folder's icon, and the `__MACOSX` folder in zips made by it. None of them
/// counts in an app's signature.
fn is_mac_clutter(rel: &str) -> bool {
    rel.split('/').next() == Some("__MACOSX")
        || matches!(rel.rsplit('/').next(), Some(".DS_Store" | "Icon\r"))
}

/// Whether `rel` holds another file's extra attributes: `._name`, which `ditto` puts in zips and a Mac on disks of
/// other systems. One inside an app would break its signature. `open` reads the file, only when the name fits.
fn is_apple_double<R: Read>(rel: &str, open: impl FnOnce() -> Result<R>) -> Result<bool> {
    if !rel.rsplit('/').next().unwrap_or(rel).starts_with("._") {
        return Ok(false);
    }
    let mut head = Vec::new();
    open()?.take(4).read_to_end(&mut head)?;
    Ok(head == [0, 5, 22, 7])
}

/// `Game.app` when `input` is a Mac app's folder: its files are stored under that name.
pub fn app_name(input: &Path, target: Target) -> Option<String> {
    if target != Target::Mac || !input.is_dir() {
        return None;
    }
    let full = match input.file_name() {
        Some(_) => input.to_path_buf(),
        None => std::fs::canonicalize(input).ok()?, // `.`
    };
    let name = full.file_name()?.to_str()?;
    is_app(name).then(|| name.to_string())
}

pub fn is_app(name: &str) -> bool {
    name.len() > 4 && name.to_ascii_lowercase().ends_with(".app")
}

fn is_skipped(rel: &str) -> bool {
    rel == CONFIG_FILE || rel == STATE_DIR || rel.starts_with(&format!("{STATE_DIR}/"))
}

/// What a release would contain, and what [`SKIPPED_BY_DEFAULT`] left out of it (files, or folders with a trailing `/`).
#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<ScannedFile>,
    pub links: Vec<LinkEntry>,
    /// Links of a zip that a Windows build keeps as small text files, as it always did.
    pub links_as_text: usize,
    pub skipped: Vec<String>,
}

/// Which paths are left out: the customer's `ignore` (not reported), then, unless `include` names the file or a folder
/// above it, the default list by name and key files that hold a private key (reported).
struct Filter {
    ignore: IgnoreMatcher,
    defaults: IgnoreMatcher,
    keys: IgnoreMatcher,
    include: IgnoreMatcher,
    has_include: bool,
    skipped: RefCell<BTreeSet<String>>,
}

impl Filter {
    fn new(cfg: &Config) -> Result<Filter> {
        let defaults: Vec<String> = SKIPPED_BY_DEFAULT.iter().map(|s| s.to_string()).collect();
        Ok(Filter {
            ignore: cfg.ignore_matcher()?,
            defaults: IgnoreMatcher::new(&defaults)?,
            keys: IgnoreMatcher::new(&KEY_FILES.iter().map(|s| s.to_string()).collect::<Vec<_>>())?,
            include: cfg.include_matcher()?,
            has_include: !cfg.include.is_empty(),
            skipped: RefCell::default(),
        })
    }

    /// Whether a folder's walk stops here. A default-skipped folder is walked into when there is an `include`, so a
    /// pattern for one file inside it (`.git/HEAD`) works as in a zip; its other files are then left out one by one.
    fn prunes_dir(&self, rel: &str) -> bool {
        if is_skipped(rel) || self.ignore.is_ignored(rel, true) {
            return true;
        }
        if self.has_include {
            return false;
        }
        match self.defaults.matched(rel, true) {
            Some(m) => {
                self.skipped.borrow_mut().insert(m);
                true
            }
            None => false,
        }
    }

    /// Whether a file is left out; `content` reads (the start of) it, only for a key file.
    fn leaves_out_file(
        &self,
        rel: &str,
        content: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<bool> {
        if is_skipped(rel) || self.ignore.is_ignored(rel, false) {
            return Ok(true);
        }
        if self.include.is_ignored(rel, false) {
            return Ok(false);
        }
        if let Some(m) = self.defaults.matched(rel, false) {
            self.skipped.borrow_mut().insert(m);
            return Ok(true);
        }
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if self.keys.is_ignored(name, false) && holds_private_key(&content()?) {
            self.skipped.borrow_mut().insert(rel.to_string());
            return Ok(true);
        }
        Ok(false)
    }
}

pub fn scan(input: &Path, cfg: &Config) -> Result<Vec<ScannedFile>> {
    Ok(scan_all(input, cfg)?.files)
}

/// [`scan`], with what the default list left out.
pub fn scan_all(input: &Path, cfg: &Config) -> Result<Scan> {
    scan_with(input, cfg, None)
}

/// [`scan_all`], taking a folder's hashes from `hashes` where a file is the same, and remembering them there. A zip is
/// always read.
pub fn scan_with(input: &Path, cfg: &Config, hashes: Option<Hashes>) -> Result<Scan> {
    scan_for(input, cfg, Target::Windows, hashes)
}

/// [`scan_with`] for a system's build.
pub fn scan_for(
    input: &Path,
    cfg: &Config,
    target: Target,
    hashes: Option<Hashes>,
) -> Result<Scan> {
    let filter = Filter::new(cfg)?;
    let mut scan = if input.is_dir() {
        scan_dir(input, cfg, target, &filter, hashes)?
    } else if input.is_file() {
        scan_zip(input, cfg, target, &filter)?
    } else {
        bail!("{} is not a directory or zip file", input.display());
    };
    scan.files.sort_by(|a, b| a.path.cmp(&b.path));
    scan.links.sort_by(|a, b| a.path.cmp(&b.path));
    scan.skipped = filter.skipped.into_inner().into_iter().collect();
    Ok(scan)
}

/// The file at `path` as `rel` of a build, read as a scan reads it. `None`: it is one that is left out by default and
/// that `include` doesn't name. `ignore` doesn't matter: the file was asked for by name.
pub fn read_one(
    path: &Path,
    rel: &str,
    cfg: &Config,
    target: Target,
) -> Result<Option<ScannedFile>> {
    let cfg = Config {
        ignore: Vec::new(),
        ..cfg.clone()
    };
    let cannot = || format!("cannot read {}", path.display());
    let open = || File::open(path).with_context(cannot);
    if Filter::new(&cfg)?.leaves_out_file(rel, || read_key_scan(open()?))? {
        return Ok(None);
    }
    let found = Found {
        path: rel.to_string(),
        size: 0,
        source: Source::Dir(path.to_path_buf()),
        known: None,
        may_run: has_run_permission(&std::fs::metadata(path).with_context(cannot)?),
    };
    let files = hash_all(vec![found], &cfg, target, || {
        Ok(|_: &Found| {
            let program = match target {
                Target::Windows => Program::None,
                _ => programs::read(open()?).with_context(cannot)?,
            };
            let (sha256, size) = sha256_file(path).with_context(cannot)?;
            Ok((sha256, size, program))
        })
    })?;
    Ok(files.into_iter().next())
}

/// Most files hashed at once: past this a disk, not the processor, is the limit.
const MAX_HASHERS: usize = 8;

/// A file the walk kept, not hashed yet.
struct Found {
    path: String,
    size: u64,
    source: Source,
    /// Its hash, when it is already known.
    known: Option<String>,
    /// It has the permission to run where it was pushed from.
    may_run: bool,
}

/// What reading a file gave: its hash and size, and what it is.
type Contents = (String, u64, Program);

/// A file's place in the list, and what reading it gave.
type Hashed = (usize, Result<Contents>);

/// Hashes `found` (the ones not known) on several threads and returns the files in the same order. The largest go
/// first, so one big file doesn't start last and run alone. `open` makes each thread's own hasher (a zip is opened
/// once per thread). After an error no other file starts. Known files are read again only for `target`s that need to
/// know what a file is.
fn hash_all<H>(
    found: Vec<Found>,
    cfg: &Config,
    target: Target,
    open: impl Fn() -> Result<H> + Sync,
) -> Result<Vec<ScannedFile>>
where
    H: FnMut(&Found) -> Result<Contents>,
{
    let all_read = target != Target::Windows;
    let executable = cfg.executable_matcher()?;
    let mut order: Vec<usize> = (0..found.len())
        .filter(|&i| all_read || found[i].known.is_none())
        .collect();
    order.sort_by_key(|&i| std::cmp::Reverse(found[i].size));
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(MAX_HASHERS)
        .min(order.len());
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<Hashed>> {
        let mut hash = open()?;
        let mut done = Vec::new();
        while let Some(&i) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            let r = hash(&found[i]);
            if r.is_err() {
                next.store(order.len(), Ordering::Relaxed); // nothing else starts
            }
            done.push((i, r));
        }
        Ok(done)
    };
    let mut hashed = std::thread::scope(|s| -> Result<Vec<Hashed>> {
        let handles: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        let mut all: Vec<Hashed> = (found.iter().enumerate())
            .filter(|_| !all_read)
            .filter_map(|(i, f)| Some((i, Ok((f.known.clone()?, f.size, Program::None)))))
            .collect();
        for h in handles {
            all.extend(h.join().expect("a hashing thread panicked")?);
        }
        Ok(all)
    })?;
    hashed.sort_by_key(|(i, _)| *i);
    if let Some(at) = hashed.iter().position(|(_, r)| r.is_err()) {
        return Err(hashed.swap_remove(at).1.unwrap_err());
    }
    Ok(found
        .into_iter()
        .zip(hashed)
        .map(|(f, (_, r))| {
            let (sha256, size, program) = r.expect("errors returned above");
            let exec = target != Target::Windows
                && (f.may_run || program.may_run() || executable.is_ignored(&f.path, false));
            let policy = if cfg.is_preserved(target.names_as(), &f.path) {
                Policy::Preserve
            } else {
                Policy::Managed
            };
            ScannedFile {
                path: f.path,
                size,
                sha256,
                policy,
                source: f.source,
                exec,
                program,
            }
        })
        .collect())
}

fn check_paths(out: &[Found], mut bad: Vec<String>) -> Result<()> {
    for f in out {
        if let Err(e) = validate_file_path(&f.path) {
            // A control character would garble the line.
            let path = f.path.replace(char::is_control, "?");
            bad.push(format!("{path}: {}", e.reason));
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        bail!("invalid file paths:\n  {}", bad.join("\n  "));
    }
}

fn scan_dir(
    root: &Path,
    cfg: &Config,
    target: Target,
    filter: &Filter,
    hashes: Option<Hashes>,
) -> Result<Scan> {
    let app = app_name(root, target);
    let rel_of = |p: &Path| -> Option<String> {
        let rel = p.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        parts.map(|p| p.join("/")).map(|p| match &app {
            Some(app) => format!("{app}/{p}"),
            None => p,
        })
    };
    let mut links = Vec::new();
    let mut out = Vec::new();
    let mut bad = Vec::new();
    let mut stamps = Vec::new();
    let walker = WalkDir::new(root).sort_by_file_name().into_iter();
    let walker = walker.filter_entry(|e| {
        if e.depth() == 0 || !e.file_type().is_dir() {
            return true;
        }
        match rel_of(e.path()) {
            Some(rel) => {
                !filter.prunes_dir(&rel) && (target == Target::Windows || !is_mac_clutter(&rel))
            }
            None => true,
        }
    });
    for ent in walker {
        let ent = ent?;
        // Not the pushed folder itself: that may be a link to where the build is.
        let is_link = target != Target::Windows && ent.depth() > 0 && ent.file_type().is_symlink();
        if !ent.file_type().is_file() && !is_link {
            continue;
        }
        let Some(rel) = rel_of(ent.path()) else {
            bad.push(format!("{}: not valid UTF-8", ent.path().display()));
            continue;
        };
        if target != Target::Windows
            && (is_mac_clutter(&rel)
                || !is_link && is_apple_double(&rel, || Ok(File::open(ent.path())?))?)
        {
            continue;
        }
        if is_link {
            if !filter.leaves_out_file(&rel, || Ok(Vec::new()))? {
                match read_link(ent.path())? {
                    Some(target) => links.push(LinkEntry { path: rel, target }),
                    None => bad.push(format!("{rel}: the link's target is not valid UTF-8")),
                }
            }
            continue;
        }
        let read = || {
            read_key_scan(
                File::open(ent.path())
                    .with_context(|| format!("cannot read {}", ent.path().display()))?,
            )
        };
        if filter.leaves_out_file(&rel, read)? {
            continue;
        }
        // Not the folder listing's metadata: Windows can keep an old size and time there.
        let meta = std::fs::metadata(ent.path())
            .with_context(|| format!("cannot read {}", ent.path().display()))?;
        let stamp = hashes.as_ref().and_then(|_| Stamp::of(&meta));
        let known = (hashes.as_ref().zip(stamp.as_ref()))
            .and_then(|(h, s)| h.get(&rel, s))
            .map(str::to_string);
        stamps.push(stamp);
        out.push(Found {
            path: rel,
            size: meta.len(),
            source: Source::Dir(ent.path().to_path_buf()),
            known,
            may_run: has_run_permission(&meta),
        });
    }
    check_paths(&out, bad)?;
    let files = hash_all(out, cfg, target, || {
        Ok(|f: &Found| {
            let Source::Dir(p) = &f.source else {
                unreachable!("a folder's file")
            };
            let read = || -> std::io::Result<Contents> {
                let program = match target {
                    Target::Windows => Program::None,
                    _ => programs::read(File::open(p)?)?,
                };
                let (sha256, size) = match &f.known {
                    Some(sha256) => (sha256.clone(), f.size),
                    None => sha256_file(p)?,
                };
                Ok((sha256, size, program))
            };
            read().with_context(|| format!("cannot read {}", p.display()))
        })
    })?;
    if let Some(h) = hashes {
        h.save((files.iter().zip(stamps)).filter_map(|(f, s)| {
            // A size that isn't the stamp's: the file changed while it was read.
            let s = s.filter(|s| s.size == f.size)?;
            Some((f.path.clone(), s, f.sha256.clone()))
        }));
    }
    Ok(Scan {
        files,
        links,
        ..Scan::default()
    })
}

/// Where the link at `path` points, as written; `None` when that isn't UTF-8.
fn read_link(path: &Path) -> Result<Option<String>> {
    let to = std::fs::read_link(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(to.to_str().map(|t| match cfg!(windows) {
        true => t.replace('\\', "/"),
        false => t.to_string(),
    }))
}

fn has_run_permission(_meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::PermissionsExt::mode(&_meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    false
}

type ZipEntries = (Vec<(usize, String)>, Option<String>);

/// File entries of a zip as (index, name), plus the single shared top-level
/// folder to strip (customers zip the folder itself). A Mac build keeps a top folder that is the app.
fn zip_entries(archive: &mut zip::ZipArchive<File>, target: Target) -> Result<ZipEntries> {
    let mut entries: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        let e = archive.by_index_raw(i)?;
        if e.is_dir() {
            continue;
        }
        // Zips made by a Mac hold UTF-8 names without saying so; `name()` would then garble accents.
        let name = match (target, std::str::from_utf8(e.name_raw())) {
            (Target::Windows, _) | (_, Err(_)) => e.name().to_string(),
            (_, Ok(raw)) => raw.to_string(),
        };
        drop(e);
        if target != Target::Windows
            && (is_mac_clutter(&name) || is_apple_double(&name, || Ok(archive.by_index(i)?))?)
        {
            continue;
        }
        entries.push((i, name));
    }
    let top = entries
        .first()
        .and_then(|(_, n)| n.split_once('/').map(|(t, _)| t.to_string()));
    let strip = top.filter(|t| {
        if target != Target::Windows && is_app(t) {
            return false;
        }
        entries
            .iter()
            .all(|(_, n)| n.split_once('/').is_some_and(|(x, _)| x == t))
    });
    Ok((entries, strip))
}

fn strip_name(name: String, strip: &Option<String>) -> String {
    match strip {
        Some(t) => name[t.len() + 1..].to_string(),
        None => name,
    }
}

/// The `ludix.toml` at the root of a zip (after stripping the single top folder), if any.
pub fn zip_config(path: &Path) -> Result<Option<Config>> {
    zip_config_for(path, Target::Windows)
}

pub fn zip_config_for(path: &Path, target: Target) -> Result<Option<Config>> {
    let mut archive = zip::ZipArchive::new(File::open(path)?)
        .with_context(|| format!("{} is not a valid zip file", path.display()))?;
    let (entries, strip) = zip_entries(&mut archive, target)?;
    for (i, name) in entries {
        if strip_name(name, &strip) == CONFIG_FILE {
            let mut text = String::new();
            archive.by_index(i)?.read_to_string(&mut text)?;
            return Ok(Some(
                Config::parse(&text).context("in ludix.toml inside the zip")?,
            ));
        }
    }
    Ok(None)
}

fn scan_zip(path: &Path, cfg: &Config, target: Target, filter: &Filter) -> Result<Scan> {
    let shared = Zip::new(path);
    let (mut links, mut links_as_text, mut bad) = (Vec::new(), 0, Vec::new());
    let mut archive = zip::ZipArchive::new(File::open(path)?)
        .with_context(|| format!("{} is not a valid zip file", path.display()))?;
    let (entries, strip) = zip_entries(&mut archive, target)?;
    let mut out = Vec::new();
    for (i, name) in entries {
        let rel = strip_name(name, &strip);
        if filter.leaves_out_file(&rel, || read_key_scan(archive.by_index(i)?))? {
            continue;
        }
        let (size, mode, is_link) = {
            let e = archive.by_index_raw(i)?;
            (e.size(), e.unix_mode().unwrap_or(0), e.is_symlink())
        };
        if is_link && target != Target::Windows {
            let mut to = Vec::new();
            archive.by_index(i)?.take(64 * 1024).read_to_end(&mut to)?;
            match String::from_utf8(to) {
                Ok(target) => links.push(LinkEntry { path: rel, target }),
                Err(_) => bad.push(format!("{rel}: the link's target is not valid UTF-8")),
            }
            continue;
        }
        links_as_text += usize::from(is_link);
        out.push(Found {
            path: rel,
            size,
            source: Source::Zip {
                archive: shared.clone(),
                index: i,
            },
            known: None,
            may_run: mode & 0o111 != 0,
        });
    }
    check_paths(&out, bad)?;
    let files = hash_all(out, cfg, target, || {
        Ok(|f: &Found| {
            let Source::Zip { archive, index } = &f.source else {
                unreachable!("a zip's file")
            };
            let program = match target {
                Target::Windows => Program::None,
                _ => archive.entry(*index, |r| Ok(programs::read(r)?))?,
            };
            let (sha256, size) = archive.entry(*index, |r| Ok(sha256_reader(r)?))?;
            Ok((sha256, size, program))
        })
    })?;
    Ok(Scan {
        files,
        links,
        links_as_text,
        ..Scan::default()
    })
}

/// What `f` is, for a file scanned without looking (a Windows build).
pub fn program_of(f: &ScannedFile) -> Result<Program> {
    match &f.source {
        Source::Dir(p) => Ok(programs::read(File::open(p)?)?),
        Source::Zip { archive, index } => archive.entry(*index, |r| Ok(programs::read(r)?)),
    }
}

/// Reads a scanned file's bytes, checking they still match the scan.
pub fn read_source(f: &ScannedFile) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(f.size as usize);
    match &f.source {
        Source::Dir(p) => {
            File::open(p)
                .with_context(|| format!("cannot read {}", p.display()))?
                .read_to_end(&mut data)?;
        }
        Source::Zip { archive, index } => {
            archive.entry(*index, |r| Ok(r.read_to_end(&mut data)?))?;
        }
    }
    if data.len() as u64 != f.size || ludix_core::hash::sha256_bytes(&data) != f.sha256 {
        bail!("{} changed while pushing", f.path);
    }
    Ok(data)
}

#[cfg(test)]
mod zip_tests {
    use std::io::Write;

    use super::*;

    /// More readers at once than open archives, some of which fail half way or panic: the others read what they should.
    #[test]
    fn a_zip_is_read_by_many_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let content = |i: usize| format!("file {i} ").repeat(20_000);
        for i in 0..64 {
            zip.start_file(format!("f{i}"), zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content(i).as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let shared = Zip::new(&path);
        std::thread::scope(|s| {
            for thread in 0..ZIP_HANDLES * 3 {
                let shared = &shared;
                s.spawn(move || {
                    for i in (0..64).map(|i| (i + thread) % 64) {
                        let half = shared.entry(i, |r| {
                            r.read_exact(&mut [0; 100])?;
                            Err::<(), _>(anyhow::anyhow!("stopped half way"))
                        });
                        assert!(half.is_err());
                        let mut text = String::new();
                        shared
                            .entry(i, |r| Ok(r.read_to_string(&mut text)?))
                            .unwrap();
                        assert!(text == content(i), "file {i}");
                    }
                });
            }
        });
        for _ in 0..ZIP_HANDLES {
            let shared = shared.clone();
            let end = std::thread::spawn(move || {
                shared.entry(0, |_| -> Result<()> { panic!("on purpose") })
            });
            assert!(end.join().is_err());
        }
        let mut text = String::new();
        shared
            .entry(5, |r| Ok(r.read_to_string(&mut text)?))
            .unwrap();
        assert!(text == content(5));
    }
}
