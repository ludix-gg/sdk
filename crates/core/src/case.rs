//! Files whose name changes only in upper/lower case or in how an accent is encoded. Most Mac and Windows disks treat
//! the old and the new name as one file and keep the old name when it is overwritten, which breaks a Mac app's
//! signature. On other disks they are two files, and the old one would stay behind.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::fsio::Fs;
use crate::links::{ancestors, is_link};
use crate::model::{Manifest, Policy};
use crate::paths::{name_key, validate_file_path};
use crate::state::{LocalState, STATE_DIR};
use crate::sync::{io_error, prune_empty_parents};
use crate::system::MACOS;
use crate::CoreError;

/// The files `state` knows by another spelling than `manifest`: (old, new).
pub(crate) fn changed_names(manifest: &Manifest, state: &LocalState) -> Vec<(String, String)> {
    let system = manifest.system.as_deref();
    let exact: HashSet<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    let mut gone = state
        .files
        .keys()
        .filter(|p| !exact.contains(p.as_str()) && validate_file_path(p).is_ok())
        .peekable();
    if gone.peek().is_none() {
        return Vec::new();
    }
    let new_names: HashMap<String, &str> =
        exact.iter().map(|p| (name_key(system, p), *p)).collect();
    gone.filter_map(|old| {
        let new = new_names.get(&name_key(system, old))?;
        Some((old.clone(), new.to_string()))
    })
    .collect()
}

/// Gives the files their new spelling. Changes names only.
pub(crate) fn rename_all(
    fs: &dyn Fs,
    install: &Path,
    names: &[(String, String)],
    state: &LocalState,
    prune: bool,
) -> Result<(), CoreError> {
    let one_file_per_name = one_file_per_name(install);
    let mut listed = Listings::default();
    for (old, new) in names {
        // Never through a link of ours: it would rename the file the link leads to.
        let ours = |d: &str| state.links.contains_key(d) && is_link(&install.join(d));
        if ancestors(old).any(ours) {
            continue;
        }
        if one_file_per_name {
            rename_steps(fs, install, new, &mut listed)?;
        } else {
            rename_file(fs, install, old, new, state)?;
            if prune {
                prune_empty_parents(fs, install, old);
            }
        }
    }
    Ok(())
}

/// Whether this disk treats two spellings of a name as one file. The state folder must exist.
fn one_file_per_name(install: &Path) -> bool {
    same_file(&install.join(STATE_DIR), &install.join(".LUDIX"))
}

/// On a disk where spellings don't matter, gives everything on the way to `paths` the spelling it has there: folders
/// left empty by an interrupted update, for example. New files would otherwise land under the old spelling.
pub(crate) fn respell(fs: &dyn Fs, install: &Path, paths: &[String]) -> Result<(), CoreError> {
    if one_file_per_name(install) {
        let mut listed = Listings::default();
        for path in paths {
            rename_steps(fs, install, path, &mut listed)?;
        }
    }
    Ok(())
}

/// The names in the folders looked at so far, by their comparison key, kept up to date with our own renames.
#[derive(Default)]
struct Listings(HashMap<PathBuf, HashMap<String, String>>);

impl Listings {
    fn of(&mut self, dir: &Path) -> &mut HashMap<String, String> {
        self.0.entry(dir.to_path_buf()).or_insert_with(|| {
            let names = fs::read_dir(dir).into_iter().flatten().flatten();
            names
                .filter_map(|e| e.file_name().into_string().ok())
                .map(|n| (loose(&n), n))
                .collect()
        })
    }
}

/// The key a Mac disk compares by; on Windows only the case differs, which this ignores too.
fn loose(name: &str) -> String {
    name_key(Some(MACOS), name)
}

/// On a disk where all spellings are one file: gives every folder and the file itself, from the top down, the spelling
/// of `path`.
fn rename_steps(
    fs: &dyn Fs,
    install: &Path,
    path: &str,
    listed: &mut Listings,
) -> Result<(), CoreError> {
    let mut dir = install.to_path_buf();
    for name in path.split('/') {
        let to = dir.join(name);
        let Some(on_disk) = listed.of(&dir).get_mut(&loose(name)) else {
            return Ok(()); // not there, so nothing beneath it either
        };
        if on_disk != name {
            let from = dir.join(&on_disk);
            match fs.rename(&from, &to) {
                Ok(()) => *on_disk = name.to_string(),
                // The spelling doesn't matter to Windows, so a file in use must not stop the update.
                Err(_) if cfg!(windows) => return Ok(()),
                Err(e) => return Err(io_error(e, &from, path)),
            }
        }
        dir = to;
    }
    Ok(())
}

/// On a disk where the spellings are two files.
fn rename_file(
    fs: &dyn Fs,
    install: &Path,
    old: &str,
    new: &str,
    state: &LocalState,
) -> Result<(), CoreError> {
    let (from, to) = (install.join(old), install.join(new));
    if !fs::symlink_metadata(&from).is_ok_and(|m| !m.is_dir()) {
        return Ok(());
    }
    if fs::symlink_metadata(&to).is_err() || same_file(&from, &to) {
        if let Some(parent) = to.parent() {
            fs.create_dir_all(parent)?;
        }
        return fs.rename(&from, &to).map_err(|e| io_error(e, &from, old));
    }
    // Both are there: the new one is this version's.
    if state.files[old].policy == Policy::Managed {
        fs.remove_file(&from).map_err(|e| io_error(e, &from, old))?;
    }
    Ok(())
}

/// Whether two names lead to one file or folder.
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    id(a).is_some() && id(a) == id(b)
}

/// Only used for two spellings of one name: on Windows they lead to one file.
#[cfg(not(unix))]
fn same_file(a: &Path, b: &Path) -> bool {
    a.exists() && b.exists()
}
