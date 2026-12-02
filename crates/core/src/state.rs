//! Client-side local state, stored at `<install>/.ludix/state.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::Policy;
use crate::tmp::part_path;
use crate::CoreError;

pub const STATE_DIR: &str = ".ludix";
const STATE_FILE: &str = "state.json";

/// Per-file record used for the quick check (size + mtime match => trust `sha256`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    pub size: u64,
    /// Modification time as nanoseconds since the UNIX epoch (u64, valid until year 2554).
    pub mtime_ns: u64,
    pub sha256: String,
    pub policy: Policy,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalState {
    #[serde(default)]
    pub release_id: Option<String>,
    #[serde(default)]
    pub last_seq: BTreeMap<String, u64>,
    #[serde(default)]
    pub files: BTreeMap<String, FileRecord>,
}

/// Modification time in nanoseconds since the UNIX epoch (0 if unavailable or pre-epoch).
pub fn mtime_ns(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl LocalState {
    /// A missing state file yields the default state.
    pub fn load(install: &Path) -> Result<LocalState, CoreError> {
        match fs::read(install.join(STATE_DIR).join(STATE_FILE)) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LocalState::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes `state.json.part-<hex>` in the same directory, flushes and syncs it,
    /// then renames it over the target.
    pub fn save(&self, install: &Path) -> Result<(), CoreError> {
        let dir = install.join(STATE_DIR);
        fs::create_dir_all(&dir)?;
        let target = dir.join(STATE_FILE);
        let tmp = part_path(&target);
        let data = serde_json::to_vec_pretty(self)?;
        let res = (|| -> std::io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&data)?;
            f.flush()?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &target)
        })();
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }
}

const LOCK_FILE: &str = "lock";

/// Exclusive OS file lock on `<install>/.ludix/lock`, held for the lifetime of
/// the value. Contention is reported as `Busy`, never waited on. The OS drops
/// the lock if the process dies.
#[derive(Debug)]
pub struct InstallLock {
    _file: fs::File,
}

impl InstallLock {
    pub fn acquire(install: &Path) -> Result<InstallLock, CoreError> {
        let dir = install.join(STATE_DIR);
        fs::create_dir_all(&dir)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(InstallLock { _file: file }),
            Err(fs::TryLockError::WouldBlock) => {
                Err(CoreError::Busy(install.display().to_string()))
            }
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}
