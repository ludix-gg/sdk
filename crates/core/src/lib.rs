//! Core library for the launcher update platform.

pub mod blob;
pub mod cancel;
mod case;
pub mod fetch;
mod fsio;
pub mod hash;
pub mod links;
pub mod model;
pub mod paths;
pub mod plan;
pub mod play;
pub mod sign;
pub mod state;
pub mod sync;
pub mod system;
#[cfg(feature = "testkit")]
pub mod testkit;
mod tmp;
pub mod uninstall;

use paths::PathError;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    InvalidPath(#[from] PathError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid: {0}")]
    Invalid(String),
    /// A channel pointer or manifest in a format this build doesn't read (`model::SCHEMA`,
    /// `model::SYSTEMS_SCHEMA`). Checked before anything of the game is downloaded or written.
    #[error("this update uses format version {0}, which this client doesn't read; update the launcher (or ldx)")]
    UnsupportedSchema(u64),
    /// The channel has no build this computer can run (or not the one asked for). Nothing was changed.
    #[error("this game has no build for this computer")]
    NoBuild(crate::system::NoBuild),
    /// The install folder holds another system's copy of the game, which syncing would delete.
    #[error("this folder holds the {installed} build of the game, not the {wanted} one; use another folder")]
    WrongSystem { installed: String, wanted: String },
    #[error("hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("bad signature")]
    BadSignature,
    #[error("io error: {0}")]
    Io(std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("file is in use by another process (close the game and retry): {0}")]
    FileLocked(String),
    /// The server refused this device's credential: `revoked`, `ended`, `removed` or `invalid`.
    #[error("access denied: {0}")]
    AccessDenied(String),
    /// The server refused a `/play/v1` request with a 4xx and a reason (`not_in_channel`, `rate_limited`,
    /// ...). `message` is plain text meant for the player.
    #[error("{code}: {message}")]
    Play {
        status: u16,
        code: String,
        message: String,
    },
    #[error("http error: {0}")]
    Http(String),
    #[error("cancelled")]
    Cancelled,
    #[error("this install is in use by another process (the launcher or another ldx run): {0}; wait for it to finish and retry")]
    Busy(String),
    #[error("not enough free disk space ({0}); free up disk space and retry")]
    DiskFull(String),
}

/// True for "no space left on device" in any of its OS spellings.
fn is_disk_full(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::StorageFull {
        return true;
    }
    let code = e.raw_os_error();
    // Windows ERROR_HANDLE_DISK_FULL (39) / ERROR_DISK_FULL (112); Unix ENOSPC (28).
    (cfg!(windows) && matches!(code, Some(39 | 112))) || (cfg!(unix) && code == Some(28))
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> CoreError {
        if is_disk_full(&e) {
            CoreError::DiskFull(e.to_string())
        } else {
            CoreError::Io(e)
        }
    }
}
