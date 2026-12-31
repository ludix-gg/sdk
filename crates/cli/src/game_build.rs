//! What one push sends: a folder or zip as the Windows build, as `ldx push` always did, or a build for each system.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use ludix_core::links::{link_errors, LinkEntry};
use ludix_core::model::Policy;
use ludix_core::paths::name_key;
use ludix_core::system::{LINUX, MACOS, MACOS_ARM64, MACOS_X64, WINDOWS};

use crate::config::Config;
use crate::hashes::Hashes;
use crate::mac_checks;
use crate::programs::Program;
use crate::scan::{
    app_name, program_of, scan_for, zip_config_for, Scan, ScannedFile, Target, CONFIG_FILE,
};

/// The folders and zips of a push.
#[derive(Debug, Clone)]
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

fn target(system: &str) -> Target {
    match system {
        WINDOWS => Target::Windows,
        LINUX => Target::Linux,
        _ => Target::Mac,
    }
}

/// The ludix.toml of one folder or zip: `explicit` (`--config`), else the one at its root. None is looked for inside
/// a Mac app.
fn config_of(input: &Path, explicit: Option<&Path>, target: Target) -> Result<Config> {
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

/// Reads and checks every folder and zip. `hash_cache` remembers the hashes for `ldx diff`.
pub fn scan(input: &Input, config: Option<&Path>, hash_cache: Option<&Path>) -> Result<Scanned> {
    let one = |path: &Path, target: Target| -> Result<(Scan, Config)> {
        let cfg = config_of(path, config, target)?;
        let hashes = hash_cache.and_then(|c| Hashes::open(c, path, false));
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
            let e = format!("nothing to push: no files found in {}", path.display());
            failed(&mut errors, name, e);
            continue;
        }
        if *system == WINDOWS && !common.links.is_empty() {
            out.warnings.push(format!(
                "{name}: the links among the common files are left out: Windows builds can't have links"
            ));
        }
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
    out.contents = Contents::Systems(done);
    Ok(out)
}

fn plain(path: &Path, (scan, cfg): (Scan, Config)) -> Result<Scanned> {
    if scan.files.is_empty() {
        bail!("nothing to push: no files found in {}", path.display());
    }
    let mut warnings: Vec<String> = text_links(&scan).into_iter().collect();
    if let Some((what, flag)) = other_system(&scan.files) {
        warnings.push(format!(
            "this looks like a {what} build, but it is published for Windows. For {what}, use `ldx push {flag} {}`",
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

/// The system a folder pushed as Windows was clearly built for instead, and its flag. A folder with an `.exe` never
/// is; otherwise the few files that could be Mac or Linux programs are looked into.
fn other_system(files: &[ScannedFile]) -> Option<(&'static str, &'static str)> {
    let ends = |f: &ScannedFile, end: &str| f.path.to_ascii_lowercase().ends_with(end);
    if files.iter().any(|f| ends(f, ".exe")) {
        return None;
    }
    let (mut linux, mut arm64, mut x64) = (false, false, false);
    for f in files {
        let name = f.path.rsplit('/').next().unwrap_or(&f.path);
        if name.contains('.') && !f.path.contains(".app/Contents/MacOS/") && !ends(f, ".x86_64") {
            continue;
        }
        match program_of(f) {
            Ok(Program::Linux) => linux = true,
            Ok(Program::Mac(m)) if m.starts => {
                arm64 |= m.arm64;
                x64 |= m.x64;
            }
            _ => {}
        }
    }
    match (arm64, x64, linux) {
        (true, false, _) => Some(("Mac", "--mac-arm64")),
        (_, true, _) => Some(("Mac", "--mac")),
        (_, _, true) => Some(("Linux", "--linux")),
        _ => None,
    }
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
        if cfg.is_preserved(&f.path) {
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

/// Names that can't be in one build together, and links that lead nowhere or out of it. The server checks the same.
fn name_errors(build: &Build) -> Vec<String> {
    let key = |path: &str| name_key(Some(build.system), path);
    let mut names = std::collections::HashMap::new();
    let mut errors: Vec<String> = Vec::new();
    for path in (build.files.iter().map(|f| &f.path)).chain(build.links.iter().map(|l| &l.path)) {
        if let Some(other) = names.insert(key(path), path) {
            errors.push(format!(
                "{other} and {path} are the same name on some computers; rename one"
            ));
        }
    }
    if errors.is_empty() {
        let files = build.files.iter().map(|f| f.path.as_str());
        errors.extend(
            link_errors(files, &build.links, key)
                .iter()
                .map(|e| e.to_string()),
        );
    }
    if errors.len() > 20 {
        let more = errors.len() - 20;
        errors.truncate(20);
        errors.push(format!("and {more} more problems with names and links"));
    }
    errors
}
