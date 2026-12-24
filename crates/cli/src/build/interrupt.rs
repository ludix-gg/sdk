//! Ctrl+C, Ctrl+Break, a closed console or SIGTERM during a build: the stage is removed before `ldx` exits (130),
//! so no copy, with its link into the template's `node_modules`, is left behind. While a live view draws (any long
//! command), the same handler stops it first, so the terminal is left on a fresh line.

use super::stage::remove_stage;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, Once};

/// The stage the running build works in.
static STAGE_IN_USE: Mutex<Option<PathBuf>> = Mutex::new(None);
static HANDLER: Once = Once::new();

fn stage_in_use() -> MutexGuard<'static, Option<PathBuf>> {
    STAGE_IN_USE.lock().unwrap_or_else(|e| e.into_inner())
}

/// While alive, an interrupt removes `dir`.
pub(crate) struct StageInUse;

impl StageInUse {
    pub(crate) fn new(dir: &Path) -> StageInUse {
        HANDLER.call_once(install);
        *stage_in_use() = Some(dir.to_path_buf());
        StageInUse
    }
}

impl Drop for StageInUse {
    fn drop(&mut self) {
        *stage_in_use() = None;
    }
}

/// Installs the handler (once) without a stage: the live view uses it to leave the terminal clean on Ctrl+C.
pub(crate) fn ensure() {
    HANDLER.call_once(install);
}

/// Remove the stage in use, if any; the one removed.
pub(crate) fn cleanup_interrupted() -> Option<PathBuf> {
    let dir = stage_in_use().take()?;
    if let Err(e) = remove_stage(&dir) {
        eprintln!("ldx: cannot remove the stage {}: {e}", dir.display());
    }
    Some(dir)
}

fn on_interrupt() -> ! {
    crate::ui::interrupted();
    if let Some(dir) = cleanup_interrupted() {
        eprintln!("ldx: interrupted; removed the stage {}", dir.display());
    } else {
        eprintln!("ldx: interrupted");
    }
    std::process::exit(130)
}

/// Windows runs a console control handler on a thread of its own, so it may do the work itself.
#[cfg(windows)]
fn install() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    unsafe extern "system" fn handler(_ctrl_type: u32) -> i32 {
        on_interrupt()
    }
    // SAFETY: registers a plain function pointer; nothing is borrowed.
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}

/// A signal handler may only do async-signal-safe things: it writes a byte to a pipe, and a thread waiting on the
/// other end does the work.
#[cfg(unix)]
fn install() {
    use std::sync::atomic::{AtomicI32, Ordering};
    static WRITE_END: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn handler(_signal: libc::c_int) {
        let byte = 1u8;
        // SAFETY: write(2) is async-signal-safe; the fd stays open for the life of the process.
        unsafe {
            libc::write(
                WRITE_END.load(Ordering::Relaxed),
                (&byte as *const u8).cast(),
                1,
            );
        }
    }
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: pipe(2) fills the two-element array.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return; // no handler: an interrupt then ends ldx as before
    }
    WRITE_END.store(fds[1], Ordering::Relaxed);
    let read_end = fds[0];
    std::thread::spawn(move || {
        let mut byte = 0u8;
        // SAFETY: blocks reading one byte from our own pipe.
        let n = unsafe { libc::read(read_end, (&mut byte as *mut u8).cast(), 1) };
        if n == 1 {
            on_interrupt();
        }
    });
    let handler_ptr = handler as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: installs a handler that only calls write(2).
    unsafe {
        libc::signal(libc::SIGINT, handler_ptr);
        libc::signal(libc::SIGTERM, handler_ptr);
    }
}

#[cfg(not(any(windows, unix)))]
fn install() {}
