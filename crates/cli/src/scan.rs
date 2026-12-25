//! Turns a directory or zip into the list of files a release contains.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use ludix_core::hash::{sha256_file, sha256_reader};
use ludix_core::model::Policy;
use ludix_core::paths::validate_file_path;
use ludix_core::state::STATE_DIR;
use std::cell::RefCell;
use std::collections::BTreeSet;
use walkdir::WalkDir;

use crate::config::{Config, IgnoreMatcher};

pub const CONFIG_FILE: &str = "ludix.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Dir(PathBuf),
    /// Index of the entry in the zip archive.
    Zip(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub policy: Policy,
    pub source: Source,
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

fn is_skipped(rel: &str) -> bool {
    rel == CONFIG_FILE || rel == STATE_DIR || rel.starts_with(&format!("{STATE_DIR}/"))
}

/// What a release would contain, and what [`SKIPPED_BY_DEFAULT`] left out of it (files, or folders with a trailing `/`).
#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<ScannedFile>,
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
    let filter = Filter::new(cfg)?;
    let mut files = if input.is_dir() {
        scan_dir(input, cfg, &filter)?
    } else if input.is_file() {
        scan_zip(input, cfg, &filter)?
    } else {
        bail!("{} is not a directory or zip file", input.display());
    };
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Scan {
        files,
        skipped: filter.skipped.into_inner().into_iter().collect(),
    })
}

fn check_paths(out: &[ScannedFile], mut bad: Vec<String>) -> Result<()> {
    for f in out {
        if let Err(e) = validate_file_path(&f.path) {
            bad.push(format!("{}: {}", f.path, e.reason));
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        bail!("invalid file paths:\n  {}", bad.join("\n  "));
    }
}

fn scan_dir(root: &Path, cfg: &Config, filter: &Filter) -> Result<Vec<ScannedFile>> {
    let rel_of = |p: &Path| -> Option<String> {
        let rel = p.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        parts.map(|p| p.join("/"))
    };
    let mut out = Vec::new();
    let mut bad = Vec::new();
    let walker = WalkDir::new(root).sort_by_file_name().into_iter();
    let walker = walker.filter_entry(|e| {
        if e.depth() == 0 || !e.file_type().is_dir() {
            return true;
        }
        match rel_of(e.path()) {
            Some(rel) => !filter.prunes_dir(&rel),
            None => true,
        }
    });
    for ent in walker {
        let ent = ent?;
        if !ent.file_type().is_file() {
            continue;
        }
        let Some(rel) = rel_of(ent.path()) else {
            bad.push(format!("{}: not valid UTF-8", ent.path().display()));
            continue;
        };
        let read = || {
            read_key_scan(
                File::open(ent.path())
                    .with_context(|| format!("cannot read {}", ent.path().display()))?,
            )
        };
        if filter.leaves_out_file(&rel, read)? {
            continue;
        }
        let (sha256, size) = sha256_file(ent.path())
            .with_context(|| format!("cannot read {}", ent.path().display()))?;
        let policy = if cfg.is_preserved(&rel) {
            Policy::Preserve
        } else {
            Policy::Managed
        };
        out.push(ScannedFile {
            path: rel,
            size,
            sha256,
            policy,
            source: Source::Dir(ent.path().to_path_buf()),
        });
    }
    check_paths(&out, bad)?;
    Ok(out)
}

type ZipEntries = (Vec<(usize, String)>, Option<String>);

/// File entries of a zip as (index, name), plus the single shared top-level
/// folder to strip (customers zip the folder itself).
fn zip_entries(archive: &mut zip::ZipArchive<File>) -> Result<ZipEntries> {
    let mut entries: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        let e = archive.by_index_raw(i)?;
        if e.is_dir() {
            continue;
        }
        entries.push((i, e.name().to_string()));
    }
    let top = entries
        .first()
        .and_then(|(_, n)| n.split_once('/').map(|(t, _)| t.to_string()));
    let strip = top.filter(|t| {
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
    let mut archive = zip::ZipArchive::new(File::open(path)?)
        .with_context(|| format!("{} is not a valid zip file", path.display()))?;
    let (entries, strip) = zip_entries(&mut archive)?;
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

fn scan_zip(path: &Path, cfg: &Config, filter: &Filter) -> Result<Vec<ScannedFile>> {
    let mut archive = zip::ZipArchive::new(File::open(path)?)
        .with_context(|| format!("{} is not a valid zip file", path.display()))?;
    let (entries, strip) = zip_entries(&mut archive)?;
    let mut out = Vec::new();
    for (i, name) in entries {
        let rel = strip_name(name, &strip);
        if filter.leaves_out_file(&rel, || read_key_scan(archive.by_index(i)?))? {
            continue;
        }
        let (sha256, size) = sha256_reader(archive.by_index(i)?)?;
        let policy = if cfg.is_preserved(&rel) {
            Policy::Preserve
        } else {
            Policy::Managed
        };
        out.push(ScannedFile {
            path: rel,
            size,
            sha256,
            policy,
            source: Source::Zip(i),
        });
    }
    check_paths(&out, Vec::new())?;
    Ok(out)
}

/// Reads a scanned file's bytes, checking they still match the scan.
pub fn read_source(input: &Path, f: &ScannedFile) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(f.size as usize);
    match &f.source {
        Source::Dir(p) => {
            File::open(p)
                .with_context(|| format!("cannot read {}", p.display()))?
                .read_to_end(&mut data)?;
        }
        Source::Zip(i) => {
            let mut archive = zip::ZipArchive::new(File::open(input)?)?;
            archive.by_index(*i)?.read_to_end(&mut data)?;
        }
    }
    if data.len() as u64 != f.size || ludix_core::hash::sha256_bytes(&data) != f.sha256 {
        bail!("{} changed while pushing", f.path);
    }
    Ok(data)
}
