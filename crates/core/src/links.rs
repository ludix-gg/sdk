//! Symbolic links in Mac and Linux builds: the rules a release's links must follow (shared with the server and `ldx`,
//! see `spec/vectors/links.json`), and reading links on disk.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths::validate_file_path;
use crate::CoreError;

/// A symbolic link of a release. `target` is relative to the link's own folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkEntry {
    pub path: String,
    pub target: String,
}

const MAX_TARGET_BYTES: usize = 1024;
/// How many links one target may pass through. With the link itself that is 32, the most macOS follows.
const MAX_HOPS: usize = 31;

/// The folders above `path`, nearest first: `a/b/c` gives `a/b`, `a`.
pub(crate) fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(path.rsplit_once('/').map(|(p, _)| p), |p| {
        p.rsplit_once('/').map(|(p, _)| p)
    })
}

/// Checks a release's links against its files: nothing lies beneath a link, and every target, followed step by step
/// (through other links too), stays inside the release and ends at one of its files or folders. `key` is the release's
/// name comparison. Duplicate names are the caller's check.
pub fn validate_links<'a>(
    files: impl IntoIterator<Item = &'a str>,
    links: &'a [LinkEntry],
    key: impl Fn(&str) -> String,
) -> Result<(), CoreError> {
    match link_errors(files, links, key).into_iter().next() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Everything [`validate_links`] finds wrong, one error for each link.
pub fn link_errors<'a>(
    files: impl IntoIterator<Item = &'a str>,
    links: &'a [LinkEntry],
    key: impl Fn(&str) -> String,
) -> Vec<CoreError> {
    if links.is_empty() {
        return Vec::new();
    }
    let bad = |l: &LinkEntry, why: &str| {
        CoreError::Invalid(format!("link {} -> {}: {why}", l.path, l.target))
    };
    let link_keys: HashSet<String> = links.iter().map(|l| key(&l.path)).collect();
    let targets: HashMap<&str, &str> = links
        .iter()
        .map(|l| (l.path.as_str(), l.target.as_str()))
        .collect();
    let files: HashSet<&str> = files.into_iter().collect();
    let mut dirs: HashSet<&str> = HashSet::new();
    for path in files.iter().copied().chain(targets.keys().copied()) {
        for dir in ancestors(path) {
            if !dirs.insert(dir) {
                break; // its own ancestors were added with it
            }
        }
    }
    if let Some(dir) = dirs.iter().find(|d| link_keys.contains(&key(d))) {
        return vec![CoreError::Invalid(format!("files beneath a link: {dir}"))];
    }

    let file_keys: HashSet<String> = files.iter().map(|f| key(f)).collect();
    let check = |l: &LinkEntry| -> Result<(), CoreError> {
        validate_file_path(&l.path)?;
        if ancestors(&l.path).any(|d| file_keys.contains(&key(d))) {
            return Err(bad(l, "it is beneath a file"));
        }
        let t = l.target.as_str();
        if t.is_empty() || t.len() > MAX_TARGET_BYTES {
            return Err(bad(l, "empty or too long target"));
        }
        if t.starts_with('/') || t.chars().any(|c| c == '\\' || c.is_control()) {
            return Err(bad(l, "the target must be a plain relative path"));
        }
        // `at` is always a real folder of the release (links already followed), so `..` means what it does on disk.
        let mut at: Vec<&str> = match l.path.rsplit_once('/') {
            Some((parent, _)) => parent.split('/').collect(),
            None => Vec::new(),
        };
        let mut todo: VecDeque<&str> = t.split('/').collect();
        let mut hops = 0;
        while let Some(step) = todo.pop_front() {
            match step {
                "" => return Err(bad(l, "empty segment in the target")),
                "." => {}
                ".." => {
                    if at.pop().is_none() {
                        return Err(bad(l, "it leaves the game's folder"));
                    }
                }
                name => {
                    at.push(name);
                    let here = at.join("/");
                    if let Some(next) = targets.get(here.as_str()) {
                        hops += 1;
                        if hops > MAX_HOPS {
                            return Err(bad(l, "it loops"));
                        }
                        at.pop();
                        for s in next.split('/').rev() {
                            todo.push_front(s);
                        }
                    } else if files.contains(here.as_str()) {
                        if !todo.is_empty() {
                            return Err(bad(l, "it goes through a file"));
                        }
                    } else if !dirs.contains(here.as_str()) {
                        return Err(bad(l, "it points at nothing in this build"));
                    }
                }
            }
        }
        // The game's folder itself also holds `.ludix`; a folder the link is in would never end.
        let end = at.join("/");
        if end.is_empty() || ancestors(&l.path).any(|d| d == end) {
            return Err(bad(l, "it points at a folder it is in"));
        }
        Ok(())
    };
    links.iter().filter_map(|l| check(l).err()).collect()
}

/// True when `path` itself is a symbolic link.
pub(crate) fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink())
}

/// Where the link at `path` points, as written; `None` when `path` is not a link.
pub(crate) fn target_of(path: &Path) -> Option<String> {
    let t = fs::read_link(path).ok()?;
    Some(t.to_str()?.replace('\\', "/"))
}
