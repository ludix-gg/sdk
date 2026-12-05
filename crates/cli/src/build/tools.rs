//! The programs a build runs, found on `PATH` before anything starts, so a missing one is named up front.

use super::BuildError;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// `name` on `PATH` (with `PATHEXT` on Windows, so `pnpm` finds `pnpm.cmd`), as a full path.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<OsString> = if cfg!(windows) {
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        pathext
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.to_ascii_lowercase().into())
            .collect()
    } else {
        vec![OsString::new()]
    };
    std::env::split_paths(&path).find_map(|dir| {
        exts.iter().find_map(|ext| {
            let mut file = OsString::from(name);
            file.push(ext);
            let candidate = dir.join(file);
            is_executable(&candidate).then_some(candidate)
        })
    })
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

/// The tools a full build needs on this OS: node, pnpm and cargo; on Linux also the Windows cross toolchain
/// (`cargo-xwin` and the LLVM tools it drives) and NSIS.
pub fn required(stage_only: bool) -> Vec<&'static str> {
    if stage_only {
        return vec!["node"];
    }
    let mut tools = vec!["node", "pnpm", "cargo"];
    if cfg!(target_os = "linux") {
        tools.extend(["cargo-xwin", "clang-cl", "lld-link", "llvm-lib", "makensis"]);
    }
    tools
}

/// The found tools, by name.
#[derive(Debug, Clone)]
pub struct Tools {
    pub pnpm: Option<PathBuf>,
}

/// Find every tool in `names`; exit 4 naming all that are missing.
pub fn check(names: &[&str]) -> Result<Tools, BuildError> {
    let missing: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| which(n).is_none())
        .collect();
    if !missing.is_empty() {
        return Err(BuildError::failed(format!(
            "not found on PATH: {} (a launcher build needs {})",
            missing.join(", "),
            names.join(", ")
        )));
    }
    Ok(Tools {
        pnpm: which("pnpm"),
    })
}
