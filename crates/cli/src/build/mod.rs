//! `ldx launcher build`: a template staged for one customer (or a plain launcher project), built into an NSIS
//! installer.

mod icons;
mod info;
mod interrupt;
mod lock;
mod overrides;
mod run;
mod sign;
mod splash;
mod stage;
pub mod tools;

pub use icons::{make_icons, BUNDLE_ICONS, ICO_SIZES};
pub use info::{sdk_info, BuildInfo, SdkInfo};
pub use lock::{lock_cache, CacheLock};
pub use overrides::{
    identifier, launcher_endpoint, narrow_csp, overrides, plain_overrides, IPC_CONNECT,
    WINDOW_SIZES,
};
pub use run::{build, cargo_target_dir, target_dir, BuildArgs, Built, CACHE_DIR, WINDOWS_TARGET};
pub use sign::{
    public_key_of, read_tauri_key, read_tauri_key_file, same_public_key, sign_file, PASSWORD_ENV,
};
pub use stage::{remove_stage, stage, StageOptions, OVERRIDES_FILE};

use ludix_spec::template::Issue;
use std::fmt;

/// Ctrl+C and SIGTERM end ldx through its handler (exit 130), which stops a live view first.
pub fn ensure_interrupt_handler() {
    interrupt::ensure();
}

/// Why a build stopped. Each kind has its own exit code.
#[derive(Debug)]
pub enum BuildError {
    /// The template or config has issues (exit 2).
    Invalid(Vec<Issue>),
    /// The template needs another SDK (exit 3); the message says which.
    SdkOutOfRange(String),
    /// A build step failed after the checks passed (exit 4).
    Failed(String),
}

impl BuildError {
    pub fn exit_code(&self) -> u8 {
        match self {
            BuildError::Invalid(_) => 2,
            BuildError::SdkOutOfRange(_) => 3,
            BuildError::Failed(_) => 4,
        }
    }

    pub(crate) fn failed(m: impl Into<String>) -> Self {
        BuildError::Failed(m.into())
    }
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::Invalid(issues) => {
                for (n, i) in issues.iter().enumerate() {
                    if n > 0 {
                        f.write_str("\n")?;
                    }
                    write!(f, "{i}")?;
                }
                Ok(())
            }
            BuildError::SdkOutOfRange(m) | BuildError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for BuildError {}
