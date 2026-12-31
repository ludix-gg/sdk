//! Pure sync planning: compares manifest, local state and disk. Performs no writes.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::fsio::can_run;
use crate::hash::sha256_file;
use crate::links::{ancestors, is_link, target_of, LinkEntry};
use crate::model::{FileEntry, Manifest, Policy};
use crate::paths::{fold, name_key, validate_file_path};
use crate::state::{mtime_ns, LocalState, STATE_DIR};
use crate::CoreError;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncPlan {
    pub download: Vec<FileEntry>,
    /// Files, and directories with a trailing `/` (to be removed recursively).
    pub delete: Vec<String>,
    pub keep: Vec<String>,
    /// Files kept as they are except for a missing run permission.
    pub set_exec: Vec<String>,
    /// Links to create or replace.
    pub links: Vec<LinkEntry>,
    /// Links of ours that this release doesn't have: to be removed before anything is written.
    pub unlink: Vec<String>,
}

impl SyncPlan {
    /// Takes out of `delete` what is in the way of `manifest`: a file where it has a folder, and what is in a folder
    /// where it has a file. To be deleted before anything is written.
    pub(crate) fn take_in_the_way(&mut self, manifest: &Manifest) -> Vec<String> {
        let key = |p: &str| name_key(manifest.system.as_deref(), p);
        let names: Vec<String> = manifest.names().map(key).collect();
        let folders: BTreeSet<&str> = names.iter().flat_map(|n| ancestors(n)).collect();
        let files: BTreeSet<String> = manifest.files.iter().map(|f| key(&f.path)).collect();
        let (first, later) = std::mem::take(&mut self.delete).into_iter().partition(|d| {
            let k = key(d.trim_end_matches('/'));
            (!d.ends_with('/') && folders.contains(k.as_str()))
                || ancestors(&k).any(|a| files.contains(a))
        });
        self.delete = later;
        first
    }

    /// Nothing to change.
    pub fn is_empty(&self) -> bool {
        self.download.is_empty()
            && self.delete.is_empty()
            && self.set_exec.is_empty()
            && self.links.is_empty()
            && self.unlink.is_empty()
    }
}

fn is_reserved(path: &str) -> bool {
    let f = fold(path);
    f == STATE_DIR || f.starts_with(".ludix/")
}

fn managed_is_current(
    install: &Path,
    e: &FileEntry,
    state: &LocalState,
    full_repair: bool,
) -> Result<bool, CoreError> {
    let full = install.join(&e.path);
    let meta = match fs::metadata(&full) {
        Ok(m) if m.is_file() => m,
        Ok(_) => return Ok(false),
        // `NotADirectory`: a file is where this release has a folder.
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(false)
        }
        Err(err) => return Err(err.into()),
    };
    if !full_repair {
        if let Some(r) = state.files.get(&e.path) {
            if r.size == meta.len() && r.mtime_ns == mtime_ns(&meta) {
                return Ok(r.sha256 == e.sha256);
            }
        }
    }
    let (sha, _) = sha256_file(&full)?;
    Ok(sha == e.sha256)
}

/// Finds on-disk entries whose names match `comps` case-insensitively (by `fold`).
/// Returns actual relative paths using `/`. When `want_dir`, only directories match.
fn resolve(
    install: &Path,
    prefix: &str,
    comps: &[&str],
    want_dir: bool,
    out: &mut Vec<String>,
) -> Result<(), CoreError> {
    let dir = if prefix.is_empty() {
        install.to_path_buf()
    } else {
        install.join(prefix)
    };
    let rd = match fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for ent in rd {
        let ent = ent?;
        let name = ent.file_name().to_string_lossy().into_owned();
        if fold(&name) != fold(comps[0]) {
            continue;
        }
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let is_dir = ent.file_type()?.is_dir();
        if comps.len() == 1 {
            if is_dir == want_dir {
                out.push(rel);
            }
        } else if is_dir {
            resolve(install, &rel, &comps[1..], want_dir, out)?;
        }
    }
    Ok(())
}

pub fn build_plan(
    install: &Path,
    manifest: &Manifest,
    state: &LocalState,
    full_repair: bool,
) -> Result<SyncPlan, CoreError> {
    let mut plan = SyncPlan::default();
    let system = manifest.system.as_deref();
    let key = |p: &str| name_key(system, p);
    let manifest_keys: BTreeSet<String> = manifest.files.iter().map(|f| key(&f.path)).collect();
    let link_keys: BTreeSet<String> = manifest.links.iter().map(|l| key(&l.path)).collect();

    // Links. `gone` are ours but not this release's; `ours` are all of ours that are links on disk now.
    let wanted: BTreeSet<&str> = manifest.links.iter().map(|l| l.path.as_str()).collect();
    let mut gone: BTreeSet<String> = BTreeSet::new();
    let mut ours: BTreeSet<String> = BTreeSet::new();
    let made: BTreeSet<&str> = state
        .links
        .keys()
        .map(String::as_str)
        .chain(wanted.iter().copied())
        .collect();
    for path in state.links.keys() {
        if validate_file_path(path).is_err() || !is_link(&install.join(path)) {
            continue;
        }
        // Found through another link of ours, it is a different link: maybe one this release needs.
        if ancestors(path).any(|d| made.contains(d) && is_link(&install.join(d))) {
            continue;
        }
        ours.insert(key(path));
        if !wanted.contains(path.as_str()) {
            gone.insert(key(path));
            plan.unlink.push(path.clone());
        }
    }
    // A link where this release has a folder. In a Mac app it can only be an earlier release's, even when the state that
    // named it is lost: the player's own links lead out of the app, by a full path.
    if system.is_some() {
        let folders: BTreeSet<&str> = manifest.names().flat_map(ancestors).collect();
        for path in folders {
            let in_app = || ancestors(path).any(|d| fold(d).ends_with(".app"));
            let k = key(path);
            if wanted.contains(path) || gone.contains(&k) || !in_app() {
                continue;
            }
            // Sorted, so a folder comes before what is in it.
            if ancestors(&k).any(|d| gone.contains(d)) {
                continue;
            }
            if target_of(&install.join(path)).is_some_and(|t| !t.starts_with('/')) {
                ours.insert(k.clone());
                gone.insert(k);
                plan.unlink.push(path.to_string());
            }
        }
    }
    let at_or_under = |links: &BTreeSet<String>, k: &str| {
        !links.is_empty() && (links.contains(k) || ancestors(k).any(|d| links.contains(d)))
    };
    for l in &manifest.links {
        let full = install.join(&l.path);
        if is_link(&full) {
            ours.insert(key(&l.path));
        }
        // A link to be removed can answer for this one: where case doesn't matter, or by leading to one like it.
        if at_or_under(&gone, &key(&l.path)) || target_of(&full).as_deref() != Some(&l.target) {
            plan.links.push(l.clone());
        }
    }

    for e in &manifest.files {
        let full = install.join(&e.path);
        // What is found through a link that is about to go is not this file. A link where a Mac or Linux build has a
        // file is replaced: a Mac app's signature needs the file itself.
        let hidden = at_or_under(&gone, &key(&e.path))
            || (system.is_some() && e.policy == Policy::Managed && is_link(&full));
        let keep = !hidden
            && match e.policy {
                Policy::Preserve => full.is_file(),
                Policy::Managed => managed_is_current(install, e, state, full_repair)?,
            };
        if keep {
            if e.exec && !can_run(&fs::metadata(&full)?) {
                plan.set_exec.push(e.path.clone());
            }
            plan.keep.push(e.path.clone());
        } else {
            plan.download.push(e.clone());
        }
    }

    let mut delete: BTreeSet<String> = BTreeSet::new();

    // Managed files that earlier releases shipped and this one dropped.
    // State keys are untrusted (state.json may be tampered with): only valid
    // relative paths may ever be deleted.
    for (path, rec) in &state.files {
        if rec.policy != Policy::Managed || validate_file_path(path).is_err() || is_reserved(path) {
            continue;
        }
        // A file where a link goes is replaced by it. Under a link of ours, the path leads to another file.
        let k = key(path);
        if manifest_keys.contains(&k) || link_keys.contains(&k) || at_or_under(&ours, &k) {
            continue;
        }
        if install.join(path).is_file() {
            delete.insert(path.clone());
        }
    }

    // Explicit remove entries (matched case-insensitively against what exists).
    for r in &manifest.remove {
        let is_dir = r.ends_with('/');
        let trimmed = r.trim_end_matches('/');
        let comps: Vec<&str> = trimmed.split('/').collect();
        let mut found = Vec::new();
        resolve(install, "", &comps, is_dir, &mut found)?;
        for rel in found {
            let k = key(&rel);
            let dir_prefix = format!("{k}/");
            let shipped = || manifest_keys.iter().chain(&link_keys);
            if is_reserved(&rel)
                || manifest_keys.contains(&k)
                || link_keys.contains(&k)
                || gone.contains(&k)
                || (is_dir && shipped().any(|k| k.starts_with(&dir_prefix)))
            {
                continue;
            }
            delete.insert(if is_dir { format!("{rel}/") } else { rel });
        }
    }

    // Drop entries already covered by a directory entry being removed.
    let dirs: Vec<String> = delete
        .iter()
        .filter(|d| d.ends_with('/'))
        .map(|d| fold(d))
        .collect();
    plan.delete = delete
        .into_iter()
        .filter(|p| {
            let key = fold(p);
            !dirs
                .iter()
                .any(|d| key != *d && key.starts_with(d.as_str()))
        })
        .collect();
    Ok(plan)
}
