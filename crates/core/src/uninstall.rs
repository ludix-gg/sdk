//! Removing an install: the files its `.ludix/state.json` lists, then `.ludix/`, then the folder
//! if nothing else is left. Files the state does not list (the player's own) are never touched.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::paths::validate_file_path;
use crate::state::{InstallLock, LocalState, STATE_DIR};
use crate::CoreError;

/// What [`remove_install`] left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removed {
    /// Files (and links) still in the folder: the player's own files, or listed files that could
    /// not be removed safely. 0 means the folder itself is gone too.
    pub left_files: usize,
}

/// Remove the install at `install`: every file its state lists (whatever its policy), the
/// folders that become empty, then `.ludix/`, then `install` itself if it is empty.
///
/// - Holds the install lock while deleting files, so it fails with `Busy` (deleting nothing)
///   while a sync or verify, here or in another process, holds it.
/// - Removes the links we made first, never what they lead to.
/// - Never follows links: a listed path must be a valid file path, and its parent folder must
///   resolve (links followed) inside the install; otherwise it is skipped. A link at a listed
///   path is removed as a link, never its target.
/// - A missing folder, a folder without state, or listed files already gone are not errors.
pub fn remove_install(install: &Path) -> Result<Removed, CoreError> {
    let root = match fs::canonicalize(install) {
        Ok(r) => r,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Removed { left_files: 0 }),
        Err(e) => return Err(e.into()),
    };
    if !root.join(STATE_DIR).is_dir() {
        return Ok(Removed {
            left_files: count_entries(&root)?,
        });
    }
    {
        let _lock = InstallLock::acquire(&root)?;
        let mut state = LocalState::load(&root)?;
        state.settle(&root)?;
        let mut parents: Vec<PathBuf> = Vec::new();
        let links = state.links.keys().map(|rel| (rel, true));
        for (rel, link) in links.chain(state.files.keys().map(|rel| (rel, false))) {
            if validate_file_path(rel).is_err() {
                continue;
            }
            let path = root.join(rel);
            if link && !crate::links::is_link(&path) {
                continue;
            }
            let Some(parent) = path.parent() else {
                continue;
            };
            let inside = match fs::canonicalize(parent) {
                Ok(p) => p.starts_with(&root),
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            if !inside {
                continue;
            }
            match fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => continue,
                Ok(_) => remove_file(&path)?,
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            // Every folder between the file and the root, deepest first after sorting.
            let mut d = parent.to_path_buf();
            while d != root && d.starts_with(&root) {
                parents.push(d.clone());
                if !d.pop() {
                    break;
                }
            }
        }
        parents.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        parents.dedup();
        for d in parents {
            // Fails when not empty (the player's files) or already gone: both are fine.
            let _ = fs::remove_dir(&d);
        }
    }
    // The lock file is inside `.ludix/`: it can only go once the lock is released.
    match fs::remove_dir_all(root.join(STATE_DIR)) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let left_files = count_entries(&root)?;
    if left_files == 0 {
        let _ = fs::remove_dir_all(&root);
    }
    Ok(Removed { left_files })
}

fn remove_file(path: &Path) -> Result<(), CoreError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        // A read-only file: clear the flag and retry once.
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            let mut perm = fs::symlink_metadata(path)?.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(path, perm)?;
            fs::remove_file(path).map_err(|_| e.into())
        }
        Err(e) => Err(e.into()),
    }
}

/// Files and links under `dir`, not following links. Empty folders count for nothing.
fn count_entries(dir: &Path) -> Result<usize, CoreError> {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = match fs::read_dir(&d) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let entry = entry?;
            let ft = entry.file_type()?;
            if ft.is_dir() && !ft.is_symlink() && !is_junction(&entry.path()) {
                stack.push(entry.path());
            } else {
                n += 1;
            }
        }
    }
    Ok(n)
}

/// A Windows junction reports as a directory, not a symlink: never descend into one.
#[cfg(windows)]
fn is_junction(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

#[cfg(not(windows))]
fn is_junction(_p: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Policy;
    use crate::state::{FileRecord, InstallLock, LocalState, STATE_DIR};
    use std::path::Path;

    fn rec(policy: Policy) -> FileRecord {
        FileRecord {
            size: 1,
            mtime_ns: 0,
            sha256: "00".into(),
            policy,
            exec: false,
        }
    }

    /// An install at `dir` whose state lists `listed`; every listed file and `extra` exist.
    fn install(dir: &Path, listed: &[&str], extra: &[&str]) {
        let mut st = LocalState::default();
        for p in listed {
            st.files.insert(p.to_string(), rec(Policy::Managed));
        }
        for p in listed.iter().chain(extra) {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, b"x").unwrap();
        }
        st.save(dir).unwrap();
    }

    #[test]
    fn removes_listed_files_and_state_keeps_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("Aurora (beta)");
        install(
            &dir,
            &["game.exe", "data/a.pak", "data/deep/b.pak"],
            &["saves/slot1.sav", "data/mod.pak"],
        );
        let r = remove_install(&dir).unwrap();
        assert_eq!(r.left_files, 2);
        assert!(!dir.join(STATE_DIR).exists());
        assert!(!dir.join("game.exe").exists());
        assert!(!dir.join("data/a.pak").exists());
        assert!(!dir.join("data/deep").exists(), "emptied folders go");
        assert!(dir.join("saves/slot1.sav").exists());
        assert!(dir.join("data/mod.pak").exists());
    }

    #[test]
    fn empty_folder_is_removed_and_missing_one_is_fine() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("b");
        install(&dir, &["a.txt", "x/y.txt"], &[]);
        let mut st = LocalState::load(&dir).unwrap();
        // A listed file the player already deleted is not an error.
        st.files.insert("gone.txt".into(), rec(Policy::Preserve));
        st.save(&dir).unwrap();
        assert_eq!(remove_install(&dir).unwrap().left_files, 0);
        assert!(!dir.exists());
        assert_eq!(remove_install(&dir).unwrap().left_files, 0);
        // A folder without state: nothing is ours, nothing is deleted.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mine.txt"), b"x").unwrap();
        assert_eq!(remove_install(&dir).unwrap().left_files, 1);
        assert!(dir.join("mine.txt").exists());
    }

    #[test]
    fn busy_install_is_refused_untouched() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("b");
        install(&dir, &["a.txt"], &[]);
        let lock = InstallLock::acquire(&dir).unwrap();
        assert!(matches!(remove_install(&dir), Err(CoreError::Busy(_))));
        assert!(dir.join("a.txt").exists());
        drop(lock);
        remove_install(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn listed_paths_outside_the_install_are_never_deleted() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("b");
        let outside = t.path().join("live");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), b"x").unwrap();
        install(&dir, &["a.txt"], &[]);
        let mut st = LocalState::load(&dir).unwrap();
        for p in ["../live/keep.txt", "link/keep.txt"] {
            st.files.insert(p.into(), rec(Policy::Managed));
        }
        st.save(&dir).unwrap();
        let linked = link_dir(&outside, &dir.join("link"));
        let r = remove_install(&dir).unwrap();
        assert!(outside.join("keep.txt").exists());
        if linked {
            // The link itself is left (it is not a listed file) and counts as one item; it is
            // never followed.
            assert_eq!(r.left_files, 1);
            assert!(dir.join("link").exists());
            assert!(dir.exists());
        }
    }

    /// A junction (Windows) or symlink (elsewhere) at `link` to `target`; false if not permitted.
    fn link_dir(target: &Path, link: &Path) -> bool {
        #[cfg(windows)]
        {
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|o| o.status.success())
        }
        #[cfg(not(windows))]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
    }
}
