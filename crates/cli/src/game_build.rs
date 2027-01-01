//! What one push sends: a folder or zip as the Windows build, as `ldx push` always did, or a build for each system.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use ludix_core::links::{link_errors, LinkEntry};
use ludix_core::model::Policy;
use ludix_core::paths::{name_key, validate_remove_path};
use ludix_core::system::{LINUX, MACOS, MACOS_ARM64, MACOS_X64, WINDOWS};

use crate::config::Config;
use crate::hashes::Hashes;
use crate::mac_checks;
use crate::programs::Program;
use crate::scan::{
    app_name, program_of, scan_for, zip_config_for, Scan, ScannedFile, Target, CONFIG_FILE,
};

/// The folders and zips of a push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// `ldx push ./Game`: a Windows build.
    Plain(PathBuf),
    /// `--windows`, `--mac`, ... and `--common`.
    Systems {
        /// The system's name and its folder or zip, in the order they are shown.
        builds: Vec<(&'static str, PathBuf)>,
        common: Option<PathBuf>,
    },
}

impl From<&Path> for Input {
    fn from(path: &Path) -> Input {
        Input::Plain(path.to_path_buf())
    }
}

/// One system's files.
#[derive(Debug, Clone)]
pub struct Build {
    pub system: &'static str,
    pub files: Vec<ScannedFile>,
    pub links: Vec<LinkEntry>,
    pub remove: Option<Vec<String>>,
}

/// What a draft lists.
#[derive(Debug)]
pub enum Contents {
    /// A Windows build, sent as every server knows it.
    Plain(Build),
    Systems(Vec<Build>),
}

impl Contents {
    pub fn builds(&self) -> &[Build] {
        match self {
            Contents::Plain(b) => std::slice::from_ref(b),
            Contents::Systems(b) => b,
        }
    }
}

/// [`Contents`], and what to tell the user.
#[derive(Debug)]
pub struct Scanned {
    pub contents: Contents,
    /// What the default list left out ([`crate::scan::SKIPPED_BY_DEFAULT`]).
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
}

/// A system's name for the user.
pub fn label(system: &str) -> &str {
    match system {
        WINDOWS => "Windows",
        MACOS => "Mac",
        MACOS_ARM64 => "Mac (Apple silicon)",
        MACOS_X64 => "Mac (Intel)",
        LINUX => "Linux",
        other => other,
    }
}

/// The name [`system_of_flag`] takes for `system`.
pub fn flag_of(system: &str) -> &str {
    match system {
        MACOS => "mac",
        MACOS_ARM64 => "mac-arm64",
        MACOS_X64 => "mac-intel",
        other => other,
    }
}

/// The system named as in `ldx push`'s flags, for `--system` and `--require`.
pub fn system_of_flag(name: &str) -> Result<&'static str> {
    match name.trim() {
        "windows" => Ok(WINDOWS),
        "mac" => Ok(MACOS),
        "mac-arm64" => Ok(MACOS_ARM64),
        "mac-intel" => Ok(MACOS_X64),
        "linux" => Ok(LINUX),
        _ => bail!("use windows, mac, mac-arm64, mac-intel or linux"),
    }
}

pub(crate) fn target(system: &str) -> Target {
    match system {
        WINDOWS => Target::Windows,
        LINUX => Target::Linux,
        _ => Target::Mac,
    }
}

/// The ludix.toml of one folder or zip: `explicit` (`--config`), else the one at its root. None is looked for inside
/// a Mac app.
pub(crate) fn config_of(input: &Path, explicit: Option<&Path>, target: Target) -> Result<Config> {
    if let Some(p) = explicit {
        return Config::load(p);
    }
    if !input.is_dir() {
        return Ok(match input.is_file() {
            true => zip_config_for(input, target)?.unwrap_or_default(),
            false => Config::default(), // the scan says what is wrong
        });
    }
    let default = input.join(CONFIG_FILE);
    if app_name(input, target).is_none() && default.is_file() {
        return Config::load(&default);
    }
    Ok(Config::default())
}

/// Reads every ludix.toml, so a mistake in one shows before anything slow.
pub fn check_configs(input: &Input, config: Option<&Path>) -> Result<()> {
    let (builds, common) = match input {
        Input::Plain(path) => return config_of(path, config, Target::Windows).map(|_| ()),
        Input::Systems { builds, common } => (builds, common),
    };
    for (system, path) in builds {
        config_of(path, config, target(system)).with_context(|| label(system).to_string())?;
    }
    if let Some(path) = common {
        config_of(path, config, Target::Common).context("Common files")?;
    }
    Ok(())
}

/// Reads and checks every folder and zip. `hash_cache` remembers the hashes for `ldx diff`; with `trust`, a file that
/// has the size and times it had then isn't hashed again.
pub fn scan(
    input: &Input,
    config: Option<&Path>,
    hash_cache: Option<&Path>,
    trust: bool,
) -> Result<Scanned> {
    let one = |path: &Path, target: Target| -> Result<(Scan, Config)> {
        let cfg = config_of(path, config, target)?;
        let hashes = hash_cache.and_then(|c| Hashes::open(c, path, trust));
        Ok((scan_for(path, &cfg, target, hashes)?, cfg))
    };
    let (builds, common) = match input {
        Input::Plain(path) => return plain(path, one(path, Target::Windows)?),
        Input::Systems { builds, common } => (builds, common),
    };

    let mut out = Scanned {
        contents: Contents::Systems(Vec::new()),
        skipped: Vec::new(),
        warnings: Vec::new(),
    };
    // Every folder is checked before the push stops, so one run shows everything there is to fix.
    let mut errors: Vec<String> = Vec::new();
    let failed = |errors: &mut Vec<String>, name: &str, e: String| {
        errors.push(format!("{name}: {}", e.replace('\n', "\n  ")));
    };
    let common = match common.as_deref().map(|p| one(p, Target::Common)) {
        Some(Ok((scan, cfg))) => {
            if config.is_none() && cfg.remove.is_some() {
                let e = "`remove` belongs in the ludix.toml of a system's own folder".into();
                failed(&mut errors, "Common files", e);
            }
            scan
        }
        Some(Err(e)) => {
            failed(&mut errors, "Common files", format!("{e:#}"));
            Scan::default()
        }
        None => Scan::default(),
    };
    out.skipped.extend(common.skipped.iter().cloned());
    let mut done = Vec::new();
    for (system, path) in builds {
        let (scan, cfg) = match one(path, target(system)) {
            Ok(r) => r,
            Err(e) => {
                failed(&mut errors, label(system), format!("{e:#}"));
                continue;
            }
        };
        let name = label(system);
        out.skipped.extend(scan.skipped.iter().cloned());
        out.warnings
            .extend(text_links(&scan).map(|w| format!("{name}: {w}")));
        if scan.files.is_empty() {
            let e = format!("no files found in {}", path.display());
            failed(&mut errors, name, e);
            continue;
        }
        if *system == WINDOWS && !common.links.is_empty() {
            out.warnings.push(format!(
                "{name}: the links among the common files are left out: Windows builds can't have links"
            ));
        }
        let foreign = other_system(system, &scan.files);
        let build = match merge(system, scan, &common, &cfg) {
            Ok(b) => b,
            Err(e) => {
                failed(&mut errors, name, format!("{e:#}"));
                continue;
            }
        };
        for e in name_errors(&build) {
            failed(&mut errors, name, e);
        }
        match wrong_folder(system, foreign, &build.files) {
            Some(Mistake::Sure(e)) => failed(&mut errors, name, e),
            Some(Mistake::Maybe(w)) => out.warnings.push(format!("{name}: {w}")),
            None => {}
        }
        if target(system) == Target::Mac {
            let found = mac_checks::check(system, &build.files, &build.links);
            for e in found.errors {
                failed(&mut errors, name, e);
            }
            out.warnings
                .extend(found.warnings.iter().map(|w| format!("{name}: {w}")));
        }
        done.push(build);
    }
    if !errors.is_empty() {
        bail!("{}", errors.join("\n"));
    }
    out.skipped.sort();
    out.skipped.dedup();
    out.contents = match done.pop() {
        // As `ldx push ./Game` sends it: every server knows that.
        Some(only) if done.is_empty() && only.system == WINDOWS => Contents::Plain(only),
        last => Contents::Systems(done.into_iter().chain(last).collect()),
    };
    Ok(out)
}

fn plain(path: &Path, (scan, cfg): (Scan, Config)) -> Result<Scanned> {
    if scan.files.is_empty() {
        bail!("no files found in {}", path.display());
    }
    let mut warnings: Vec<String> = text_links(&scan).into_iter().collect();
    if let Some((what, flag)) = other_system(WINDOWS, &scan.files) {
        warnings.push(format!(
            "this looks like a {what} build, but it is taken as a Windows one. For {what}, use `{flag} {}`",
            path.display()
        ));
    }
    Ok(Scanned {
        contents: Contents::Plain(Build {
            system: WINDOWS,
            files: scan.files,
            links: Vec::new(),
            remove: cfg.remove,
        }),
        skipped: scan.skipped,
        warnings,
    })
}

fn text_links(scan: &Scan) -> Option<String> {
    let what = match scan.links_as_text {
        0 => return None,
        1 => "1 link in the zip is published as a small text file".to_string(),
        n => format!("{n} links in the zip are published as small text files"),
    };
    Some(format!("{what}: Windows builds can't have links"))
}

fn is_exe(f: &ScannedFile) -> bool {
    f.path.to_ascii_lowercase().ends_with(".exe")
}

/// Whether `f` is a program the system starts. `.dll` files say nothing: Unity's Mac and Linux builds are full of them.
fn is_own_program(system: &str, f: &ScannedFile) -> bool {
    match target(system) {
        Target::Windows => is_exe(f),
        Target::Mac => matches!(f.program, Program::Mac(m) if m.starts),
        _ => matches!(f.program, Program::Linux { .. }),
    }
}

/// How many files of a Windows build are looked into.
const LOOK_INTO: usize = 500;

/// The other system the files were built for, and its flag, when none of them is a program for `system`. A Windows
/// build's files weren't looked into yet: with an `.exe` they needn't be, otherwise the ones that could be Mac or
/// Linux programs are, nearest the top first.
fn other_system(system: &str, files: &[ScannedFile]) -> Option<(&'static str, &'static str)> {
    if files.iter().any(|f| is_own_program(system, f)) {
        return None;
    }
    let programs: Vec<Program> = if system == WINDOWS {
        let mut some: Vec<&ScannedFile> = (files.iter())
            .filter(|f| {
                let name = f.path.rsplit('/').next().unwrap_or(&f.path);
                !name.contains('.')
                    || name.to_ascii_lowercase().ends_with(".x86_64")
                    || f.path.contains(".app/Contents/MacOS/")
            })
            .collect();
        some.sort_by_key(|f| f.path.matches('/').count());
        some.truncate(LOOK_INTO);
        // Only a hint: the push itself reports a file it can't read.
        some.iter().filter_map(|f| program_of(f).ok()).collect()
    } else {
        files.iter().map(|f| f.program).collect()
    };
    let (mut arm64, mut x64) = (false, false);
    for p in &programs {
        if let Program::Mac(m) = p {
            arm64 |= m.starts && m.arm64;
            x64 |= m.starts && m.x64;
        }
    }
    let linux = programs.iter().any(|p| matches!(p, Program::Linux { .. }));
    match (arm64, x64) {
        (true, false) => Some(("Mac", "--mac-arm64")),
        (_, true) => Some(("Mac", "--mac")),
        _ if linux => Some(("Linux", "--linux")),
        _ if files.iter().any(is_exe) => Some(("Windows", "--windows")),
        _ => None,
    }
}

enum Mistake {
    Sure(String),
    Maybe(String),
}

/// Two folders mixed up: `foreign` is what the system's own folder looks like, `files` the whole build with the common
/// files. A game can also start with a script (or Java): then it is only a warning.
fn wrong_folder(
    system: &str,
    foreign: Option<(&str, &str)>,
    files: &[ScannedFile],
) -> Option<Mistake> {
    let name = label(system);
    if files.iter().any(|f| is_own_program(system, f)) {
        let only_arm = target(system) == Target::Linux
            && !(files.iter()).any(|f| matches!(f.program, Program::Linux { x86: true }));
        return only_arm.then(|| {
            Mistake::Sure("this build has only programs for ARM computers. Push one for x64".into())
        });
    }
    let Some((what, flag)) = foreign else {
        return Some(Mistake::Maybe(format!(
            "no program for {name} found in this build. Check that it is the right folder"
        )));
    };
    let says =
        format!("this looks like a {what} build: it has programs for {what} and none for {name}");
    let script = (files.iter()).any(|f| match system {
        WINDOWS => [".bat", ".cmd"]
            .iter()
            .any(|e| f.path.to_ascii_lowercase().ends_with(e)),
        _ => f.program == Program::Script,
    });
    Some(match script {
        true => Mistake::Maybe(format!("{says}. If it is one, push it with {flag}")),
        false => Mistake::Sure(format!("{says}. Push it with {flag}")),
    })
}

/// The system's own files and links, then the common ones whose names it doesn't have. Its ludix.toml's `preserve` and
/// `executable` hold for the common files too.
fn merge(system: &'static str, own: Scan, common: &Scan, cfg: &Config) -> Result<Build> {
    let key = |path: &str| name_key(Some(system), path);
    let names: HashSet<String> = (own.files.iter().map(|f| &f.path))
        .chain(own.links.iter().map(|l| &l.path))
        .map(|p| key(p))
        .collect();
    let executable = cfg.executable_matcher()?;
    let windows = system == WINDOWS;
    let (mut files, mut links) = (own.files, own.links);
    for f in common
        .files
        .iter()
        .filter(|f| !names.contains(&key(&f.path)))
    {
        let mut f = f.clone();
        if cfg.is_preserved(system, &f.path) {
            f.policy = Policy::Preserve;
        }
        f.exec = !windows && (f.exec || executable.is_ignored(&f.path, false));
        files.push(f);
    }
    if !windows {
        links.extend(
            (common.links.iter())
                .filter(|l| !names.contains(&key(&l.path)))
                .cloned(),
        );
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    links.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Build {
        system,
        files,
        links,
        remove: cfg.remove.clone(),
    })
}

/// The most links a build can have (the server's limit).
const MAX_LINKS: usize = 10_000;

/// Names that can't be in one build together, links that lead nowhere or out of it, and `remove` entries that name
/// something the build has. The server checks the same.
fn name_errors(build: &Build) -> Vec<String> {
    let key = |path: &str| name_key(Some(build.system), path);
    let mut names: HashMap<String, &str> = HashMap::new();
    let mut errors: Vec<String> = Vec::new();
    let files = || build.files.iter().map(|f| f.path.as_str());
    for path in files().chain(build.links.iter().map(|l| l.path.as_str())) {
        if let Some(other) = names.insert(key(path), path) {
            errors.push(format!(
                "{other} and {path} are the same name on some computers; rename one"
            ));
        }
    }
    let links: HashSet<&str> = build.links.iter().map(|l| l.path.as_str()).collect();
    let mut folders: HashSet<String> = HashSet::new();
    for path in files().chain(build.links.iter().map(|l| l.path.as_str())) {
        let mut dir = path;
        while let Some((parent, _)) = dir.rsplit_once('/') {
            dir = parent;
            let k = key(dir);
            // What lies beneath a link is `link_errors`' to say.
            if let Some(file) = names.get(&k).filter(|f| !links.contains(*f)) {
                if !folders.contains(&k) {
                    errors.push(format!(
                        "{file} is a file, and {path} needs a folder of that name"
                    ));
                }
            }
            if !folders.insert(k) {
                break; // the folders above it were seen too
            }
        }
    }
    if build.links.len() > MAX_LINKS {
        errors.push(format!("more than {MAX_LINKS} links"));
    } else if errors.is_empty() {
        errors.extend((link_errors(files(), &build.links, key).iter()).map(|e| e.to_string()));
    }
    for r in build.remove.iter().flatten() {
        if let Err(e) = validate_remove_path(r) {
            errors.push(format!("`remove` in ludix.toml: {r}: {}", e.reason));
            continue;
        }
        let k = key(r);
        let dir = k.strip_suffix('/');
        if names.contains_key(dir.unwrap_or(&k)) || dir.is_some_and(|d| folders.contains(d)) {
            errors.push(format!(
                "`remove` in ludix.toml names {r}, which this build has"
            ));
        }
    }
    errors.sort();
    if errors.len() > 20 {
        let more = errors.len() - 20;
        errors.truncate(20);
        errors.push(format!("and {more} more problems with names and links"));
    }
    errors
}
