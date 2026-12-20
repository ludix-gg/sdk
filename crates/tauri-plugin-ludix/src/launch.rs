//! Launching a game: the path checks repeated at launch time, the spawn, and the background
//! wait for the exit.
//!
//! Registration already checked that `launch.exe` and `launch.cwd` resolve inside the install
//! dir, but the filesystem may have changed since (a folder swapped for a junction or symlink),
//! so [`plan`] repeats every check against the filesystem as it is now, after canonicalisation:
//! - the install dir must still canonicalise to the registered (canonical) dir;
//! - the exe must resolve inside it and be an existing regular file (not the dir itself);
//! - the cwd, if configured, must resolve inside it and be an existing directory; by default
//!   it is the exe's folder.
//!
//! The process is started directly (`std::process::Command` with the canonical exe path and
//! an argument vector), never through a shell. On Windows the exe must end in `.exe`
//! (case-insensitive): for any other path std's `Command` would run `<path>.exe` if it exists,
//! which is not the file checked here, and `.bat`/`.cmd` would run through `cmd.exe`, a shell.
//! The remaining window between these checks and the spawn is inherent to path-based process
//! creation.
//!
//! The child is waited on by a dedicated thread that does not depend on the webview or on the
//! command's future, so reloading or closing the page does not lose the exit.

use crate::config::{canonical_lenient, cmp_key, resolve_inside};
use crate::error::{Error, ErrorKind};
use crate::game::{Ops, Slot};
use crate::registry::Game;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::Arc;

/// A validated launch: what to run, with which arguments, where.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

/// Check `game`'s launch spec against the filesystem as it is now and build the command.
/// Fails with `Invalid` for anything JS or the config got wrong.
pub(crate) fn plan(game: &Game, extra_args: Vec<String>) -> Result<Plan, Error> {
    let id = &game.config.id;
    let spec = game
        .config
        .launch
        .as_ref()
        .ok_or_else(|| Error::invalid(format!("game {id:?} has no launch configuration")))?;
    if !extra_args.is_empty() && !spec.allow_extra_args {
        return Err(Error::invalid(format!(
            "game {id:?} does not accept extra launch arguments (launch.allowExtraArgs)"
        )));
    }

    let root = canonical_lenient(&game.install_dir)?;
    if cmp_key(&root) != cmp_key(&game.install_dir) {
        return Err(Error::invalid(format!(
            "the install dir of game {id:?} now resolves to {} instead of {}",
            root.display(),
            game.install_dir.display()
        )));
    }

    let exe = resolve_inside(&root, &spec.exe).map_err(|e| invalid_path("launch.exe", e))?;
    if cmp_key(&exe) == cmp_key(&root) {
        return Err(Error::invalid(format!(
            "launch.exe {:?} of game {id:?} is the install dir itself",
            spec.exe
        )));
    }
    if !kind_is(&exe, |m| m.is_file())? {
        return Err(Error::invalid(format!(
            "launch.exe {:?} of game {id:?} is not an existing file",
            spec.exe
        )));
    }
    if cfg!(windows) && !has_exe_extension(&exe) {
        return Err(Error::invalid(format!(
            "launch.exe {:?} of game {id:?} must be a .exe file on Windows",
            spec.exe
        )));
    }

    ensure_user_exec(&exe)?;

    let cwd = match &spec.cwd {
        Some(c) => {
            let d = resolve_inside(&root, c).map_err(|e| invalid_path("launch.cwd", e))?;
            if !kind_is(&d, |m| m.is_dir())? {
                return Err(Error::invalid(format!(
                    "launch.cwd {c:?} of game {id:?} is not an existing folder"
                )));
            }
            d
        }
        None => exe
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.clone()),
    };

    let mut args = spec.args.clone();
    args.extend(extra_args);
    Ok(Plan { exe, args, cwd })
}

/// Synced files carry no permission bits, so add the user execute bit (and group/other
/// execute where they can read) on Unix; a no-op elsewhere.
#[cfg(unix)]
fn ensure_user_exec(exe: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(exe)?.permissions().mode();
    let want = mode | 0o100 | ((mode & 0o044) >> 2);
    if want != mode {
        std::fs::set_permissions(exe, std::fs::Permissions::from_mode(want))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_user_exec(_exe: &Path) -> Result<(), Error> {
    Ok(())
}

/// A path that fails to resolve (e.g. `..` past a missing folder) is a config problem.
fn invalid_path(what: &str, e: Error) -> Error {
    match e.kind {
        ErrorKind::Invalid => e,
        _ => Error::invalid(format!("{what}: {}", e.message)),
    }
}

/// Whether `p` exists and its metadata (links followed) satisfies `f`. A missing path is
/// `false`; other I/O failures are errors.
fn kind_is(p: &Path, f: impl Fn(&std::fs::Metadata) -> bool) -> Result<bool, Error> {
    match std::fs::metadata(p) {
        Ok(m) => Ok(f(&m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Windows only runs what it is given unchanged when the path ends in `.exe`: for any other
/// path, std's `Command` tries `<path>.exe` first, a file these checks never saw.
fn has_exe_extension(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// Start the process. stdin is closed; stdout/stderr are inherited. Paths are passed in their
/// plain form (no `\\?\` prefix on Windows) where that is lossless, as games expect.
///
/// On Unix a file just written can be "busy" (ETXTBSY) for a moment: another thread forked while
/// it was open for writing (an update of another game, or a test), and the child holds it until
/// its own exec. That clears by itself, so it is retried for up to about half a second.
pub(crate) fn spawn(plan: &Plan) -> Result<Child, Error> {
    let start = || {
        Command::new(dunce::simplified(&plan.exe))
            .args(&plan.args)
            .current_dir(dunce::simplified(&plan.cwd))
            .stdin(Stdio::null())
            .spawn()
    };
    let mut result = start();
    for attempt in 1..=10u64 {
        match &result {
            Err(e) if text_file_busy(e) => {
                std::thread::sleep(std::time::Duration::from_millis(10 * attempt));
                result = start();
            }
            _ => break,
        }
    }
    result.map_err(|e| {
        Error::new(
            ErrorKind::Io,
            format!("could not start {}: {e}", plan.exe.display()),
        )
    })
}

/// ETXTBSY: the executable is open for writing somewhere (26 on Linux and macOS).
fn text_file_busy(e: &std::io::Error) -> bool {
    cfg!(unix) && e.raw_os_error() == Some(26)
}

/// Start the thread that will wait for the game's process, before the process exists, so a
/// failure to create the thread cannot leave an unwatched game behind. Send it the child once
/// spawned; dropping the sender instead ends the thread.
///
/// When the process ends the thread records the exit with [`Ops::exited`], which queues
/// `ludix://game-exited` and then the state change, in order.
pub(crate) fn watcher(ops: Arc<Ops>, slot: Slot) -> std::io::Result<mpsc::Sender<Child>> {
    let (tx, rx) = mpsc::channel::<Child>();
    std::thread::Builder::new()
        .name(match &slot.channel {
            None => format!("ludix-game-{}", slot.game),
            Some(c) => format!("ludix-game-{}-{c}", slot.game),
        })
        .spawn(move || {
            let Ok(mut child) = rx.recv() else { return };
            // `code()` is None when a signal ended the process (Unix); a failed wait is reported
            // the same way, as the process is gone or unobservable either way. On Windows the code
            // may be negative: an NTSTATUS such as -1073741819 (0xC0000005) when the game crashes.
            let code = child.wait().ok().and_then(|s| s.code());
            ops.exited(slot, code);
        })?;
    Ok(tx)
}

/// An admitted launch. Dropped without [`Reservation::started`] (validation or spawn failed,
/// or a panic), it releases the game with no visible state change.
pub(crate) struct Reservation {
    ops: Arc<Ops>,
    slot: Slot,
    pending: bool,
}

impl Reservation {
    pub fn new(ops: Arc<Ops>, slot: Slot, install_dir: PathBuf) -> Result<Reservation, Error> {
        ops.reserve_launch(&slot, install_dir)?;
        Ok(Reservation {
            ops,
            slot,
            pending: true,
        })
    }

    pub fn started(mut self, pid: u32) {
        self.pending = false;
        self.ops.launch_started(&self.slot, pid);
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.pending {
            self.ops.launch_failed(&self.slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BaseDirs, GameConfig};
    use crate::registry::Registry;

    fn registry(t: &tempfile::TempDir) -> Registry {
        let base = std::fs::canonicalize(t.path()).unwrap();
        Registry::new(BaseDirs {
            exe_dir: base.clone(),
            app_data: base.join("ad"),
            local_data: base.join("ld"),
        })
    }

    fn cfg(launch: serde_json::Value) -> GameConfig {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let mut k = [0x66u8; 32];
        k[0] = 0x58;
        serde_json::from_value(serde_json::json!({
            "id": "g", "project": "p", "publicKey": STANDARD.encode(k), "installDir": "game", "launch": launch
        }))
        .unwrap()
    }

    fn planned(
        launch: serde_json::Value,
        extra: &[&str],
    ) -> (tempfile::TempDir, Result<Plan, Error>) {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        std::fs::create_dir_all(game.join("bin")).unwrap();
        std::fs::create_dir_all(game.join("data")).unwrap();
        std::fs::write(game.join("bin").join("main.exe"), b"x").unwrap();
        std::fs::write(game.join("run.bat"), b"x").unwrap();
        std::fs::write(game.join("bin").join("main"), b"x").unwrap();
        let mut r = registry(&t);
        r.register(cfg(launch)).unwrap();
        let res = plan(
            r.get("g").unwrap(),
            extra.iter().map(|s| s.to_string()).collect(),
        );
        (t, res)
    }

    #[test]
    fn only_a_busy_executable_is_retried() {
        let busy = std::io::Error::from_raw_os_error(26);
        assert_eq!(text_file_busy(&busy), cfg!(unix));
        assert!(!text_file_busy(&std::io::Error::from(
            std::io::ErrorKind::NotFound
        )));
        assert!(!text_file_busy(&std::io::Error::from_raw_os_error(2)));
    }

    #[test]
    fn args_and_default_cwd() {
        let (_t, p) = planned(
            serde_json::json!({ "exe": "bin/main.exe", "args": ["-a", "b c"], "allowExtraArgs": true }),
            &["x"],
        );
        let p = p.unwrap();
        assert_eq!(p.args, ["-a", "b c", "x"]);
        assert!(p.exe.ends_with("main.exe"));
        assert_eq!(p.cwd, p.exe.parent().unwrap());
    }

    #[test]
    fn configured_cwd() {
        let (_t, p) = planned(
            serde_json::json!({ "exe": "bin/main.exe", "cwd": "data" }),
            &[],
        );
        assert!(p.unwrap().cwd.ends_with("data"));
    }

    #[test]
    fn refusals_are_invalid() {
        for (launch, extra) in [
            (serde_json::json!({ "exe": "bin/main.exe" }), &["x"][..]),
            (serde_json::json!({ "exe": "." }), &[]),
            (serde_json::json!({ "exe": "bin" }), &[]),
            (serde_json::json!({ "exe": "bin/missing.exe" }), &[]),
            (
                serde_json::json!({ "exe": "bin/main.exe", "cwd": "nope" }),
                &[],
            ),
            (
                serde_json::json!({ "exe": "bin/main.exe", "cwd": "bin/main.exe" }),
                &[],
            ),
        ] {
            let (_t, p) = planned(launch.clone(), extra);
            assert_eq!(p.unwrap_err().kind, ErrorKind::Invalid, "{launch}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_exe_files_on_windows() {
        // `bin/main` exists next to `bin/main.exe`, which is what std would run for it.
        for exe in ["run.bat", "bin/main"] {
            let (_t, p) = planned(serde_json::json!({ "exe": exe }), &[]);
            assert_eq!(p.unwrap_err().kind, ErrorKind::Invalid, "{exe}");
        }
        let (_t, p) = planned(serde_json::json!({ "exe": "bin/MAIN.EXE" }), &[]);
        assert!(p.is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn plan_adds_the_execute_bit() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let exe = game.join("run");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut r = registry(&t);
        r.register(cfg(serde_json::json!({ "exe": "run" })))
            .unwrap();
        plan(r.get("g").unwrap(), vec![]).unwrap();
        let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}
