//! The minimal filesystem surface the sync engine writes through, so tests can
//! inject failures (e.g. a locked file) on any OS. Public only via `testkit`.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub trait Fs: Send + Sync {
    /// Creates (or truncates) `path`, writes `data`, flushes and syncs it.
    fn write(&self, path: &Path, data: &[u8]) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
    /// Removes `path` when it is an empty folder.
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }
    /// Lets everyone who may read `path` run it. Does nothing on Windows.
    fn set_exec(&self, path: &Path) -> io::Result<()> {
        set_exec(path)
    }
    /// Creates a symbolic link at `link`. Not supported on Windows.
    fn symlink(&self, target: &str, link: &Path) -> io::Result<()> {
        symlink(target, link)
    }
}

#[cfg(unix)]
fn set_exec(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path)?.permissions().mode();
    let wanted = mode | (mode & 0o444) >> 2 | 0o100;
    if wanted == mode {
        return Ok(()); // some disks have fixed permissions and refuse any change
    }
    fs::set_permissions(path, fs::Permissions::from_mode(wanted))
}

#[cfg(not(unix))]
fn set_exec(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn symlink(target: &str, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn symlink(_target: &str, _link: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Whether the user may run a file. Always true on Windows, which has no such permission.
#[cfg(unix)]
pub(crate) fn can_run(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o100 != 0
}

#[cfg(not(unix))]
pub(crate) fn can_run(_meta: &fs::Metadata) -> bool {
    true
}

/// The real filesystem.
pub struct RealFs;

impl Fs for RealFs {
    fn write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        let mut f = fs::File::create(path)?;
        f.write_all(data)?;
        f.flush()?;
        f.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }
}
