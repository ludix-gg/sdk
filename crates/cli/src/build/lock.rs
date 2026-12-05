//! One build at a time per cache folder: builds share its stage. Cargo locks its own target dir.

use super::BuildError;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

/// Held for the whole build; the lock goes with it on drop, or when the process dies.
#[derive(Debug)]
pub struct CacheLock {
    _file: File,
}

/// An exclusive, non-blocking lock on `<cache>/build.lock`: a second build on the same cache stops at once.
pub fn lock_cache(cache: &Path) -> Result<CacheLock, BuildError> {
    std::fs::create_dir_all(cache)
        .map_err(|e| BuildError::failed(format!("cannot create {}: {e}", cache.display())))?;
    let path = cache.join("build.lock");
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| BuildError::failed(format!("cannot open {}: {e}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(CacheLock { _file: file }),
        Err(TryLockError::WouldBlock) => Err(BuildError::failed(format!(
            "another build is using {}",
            cache.display()
        ))),
        Err(TryLockError::Error(e)) => Err(BuildError::failed(format!(
            "cannot lock {}: {e}",
            path.display()
        ))),
    }
}
