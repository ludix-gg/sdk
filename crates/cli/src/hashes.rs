//! Remembered file hashes, so `ldx diff` reads only the files that changed since ldx last hashed the folder. A file
//! is trusted when its size and times are the same, as `ldx sync` trusts an install; `ldx push` always reads every
//! file, and only writes what it found here.
//!
//! One small JSON file per folder, in the user's cache folder and never in the game's. It is only a shortcut: a
//! missing, broken or unwritable one means files are read again.

use std::collections::HashMap;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ludix_core::hash::sha256_bytes;
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;
/// A file changed this recently is not remembered: a second write could leave its size and time the same.
const SETTLE: Duration = Duration::from_secs(2);
/// How long an unused folder's hashes are kept.
const KEEP: Duration = Duration::from_secs(60 * 24 * 60 * 60);

/// What must be the same for a file's hash to be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    modified: u64,
    /// Changes when a tool replaces a file but keeps its modification time: the change time on Unix, the creation
    /// time on Windows.
    replaced: u64,
}

impl Stamp {
    pub fn of(m: &Metadata) -> Option<Stamp> {
        #[cfg(unix)]
        let replaced = {
            use std::os::unix::fs::MetadataExt;
            (m.ctime() as u64)
                .wrapping_mul(1_000_000_000)
                .wrapping_add(m.ctime_nsec() as u64)
        };
        #[cfg(windows)]
        let replaced = std::os::windows::fs::MetadataExt::creation_time(m);
        #[cfg(not(any(unix, windows)))]
        let replaced = 0;
        let modified = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Stamp {
            size: m.len(),
            modified: modified.as_nanos() as u64,
            replaced,
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    files: HashMap<String, (Stamp, String)>,
}

/// The hashes remembered for one folder.
pub struct Hashes {
    file: PathBuf,
    known: HashMap<String, (Stamp, String)>,
    started: SystemTime,
}

impl Hashes {
    /// The hashes of `folder`, kept under `cache`. With `trust` off none is used, only remembered.
    pub fn open(cache: &Path, folder: &Path, trust: bool) -> Option<Hashes> {
        let full = std::fs::canonicalize(folder).ok()?;
        let name = sha256_bytes(full.to_string_lossy().as_bytes());
        let file = cache.join(format!("{}.json", &name[..32]));
        let known = std::fs::read(&file)
            .ok()
            .filter(|_| trust)
            .and_then(|b| serde_json::from_slice::<Stored>(&b).ok())
            .filter(|s| s.version == VERSION)
            .map(|s| s.files)
            .unwrap_or_default();
        Some(Hashes {
            file,
            known,
            started: SystemTime::now(),
        })
    }

    pub fn get(&self, rel: &str, stamp: &Stamp) -> Option<&str> {
        self.known
            .get(rel)
            .filter(|(s, _)| s == stamp)
            .map(|(_, sha)| sha.as_str())
    }

    /// Remembers `files` (path, stamp from before it was read, hash) in place of what was known. Best effort.
    pub fn save(self, files: impl Iterator<Item = (String, Stamp, String)>) {
        let settled = self
            .started
            .checked_sub(SETTLE)
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as u64);
        let stored = Stored {
            version: VERSION,
            files: files
                .filter(|(_, s, _)| s.modified < settled)
                .map(|(p, s, sha)| (p, (s, sha)))
                .collect(),
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Its own name per process, then a rename: two runs at once never leave half a file.
            let tmp = self
                .file
                .with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, serde_json::to_vec(&stored)?)?;
            std::fs::rename(&tmp, &self.file).inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })
        };
        if write().is_ok() {
            if let Some(dir) = self.file.parent() {
                prune(dir, self.started);
            }
        }
    }
}

/// Deletes the hashes of folders not used for [`KEEP`]: a build machine that pushes from a new folder each time would
/// otherwise collect them for ever. Best effort.
fn prune(dir: &Path, now: SystemTime) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let ours = f
            .path()
            .extension()
            .is_some_and(|e| e == "json" || e == "tmp");
        let age =
            (f.metadata().and_then(|m| m.modified()).ok()).and_then(|t| now.duration_since(t).ok());
        if ours && age.is_some_and(|a| a > KEEP) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Where `ldx` keeps remembered hashes: `ludix/hashes` in the user's cache folder, or `hashes` beside the credentials
/// in `$LUDIX_CONFIG_DIR` (tests and sandboxes).
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LUDIX_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir).join("hashes"));
    }
    dirs::cache_dir().map(|d| d.join("ludix").join("hashes"))
}
