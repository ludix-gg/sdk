//! What the terminal can do: whether stderr is one that can redraw lines (the live view), color, Unicode symbols,
//! and its size. Decided once, from `--progress`, the environment and the console itself.

use std::io::IsTerminal;

/// `--progress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum Progress {
    /// The live view on an interactive terminal, plain lines anywhere else.
    #[default]
    Auto,
    /// Plain lines, no control codes (CI logs, files).
    Plain,
    /// The live view even where ldx would not pick it (a terminal it doesn't recognise).
    Tty,
}

/// The environment variables the choice reads, so the tests can give their own.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub no_color: bool,
    pub term: Option<String>,
    pub wt_session: bool,
    pub term_program: bool,
    pub lang: Option<String>,
    pub ci: bool,
}

impl Env {
    pub fn read() -> Env {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Env {
            // https://no-color.org: set and not empty.
            no_color: var("NO_COLOR").is_some(),
            term: var("TERM"),
            wt_session: var("WT_SESSION").is_some(),
            term_program: var("TERM_PROGRAM").is_some(),
            lang: var("LC_ALL")
                .or_else(|| var("LC_CTYPE"))
                .or_else(|| var("LANG")),
            ci: var("CI").is_some(),
        }
    }
}

/// How ldx draws a long command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// Redraw the steps in place on stderr; otherwise plain lines.
    pub live: bool,
    /// Color codes (live view and the short commands' terminal output).
    pub color: bool,
    /// Unicode symbols; ASCII otherwise.
    pub unicode: bool,
}

impl Caps {
    /// Plain lines, no color, ASCII.
    pub const PLAIN: Caps = Caps {
        live: false,
        color: false,
        unicode: false,
    };
}

/// The choice, from the facts: `--progress`, whether stderr is a terminal, whether it takes ANSI codes (Windows: VT
/// processing could be switched on), and the environment.
pub fn decide(progress: Progress, is_tty: bool, ansi: bool, env: &Env) -> Caps {
    let dumb = env.term.as_deref() == Some("dumb");
    let live = match progress {
        Progress::Plain => false,
        Progress::Tty => ansi,
        Progress::Auto => is_tty && ansi && !dumb && !env.ci,
    };
    if !live {
        return Caps::PLAIN;
    }
    Caps {
        live,
        color: !env.no_color,
        unicode: unicode(env),
    }
}

/// Unicode symbols where the terminal surely shows them: Windows Terminal or another terminal program on Windows (the
/// classic console host's fonts may not), and a UTF-8 locale elsewhere.
fn unicode(env: &Env) -> bool {
    if cfg!(windows) {
        return env.wt_session || env.term_program;
    }
    env.lang
        .as_deref()
        .map(|l| {
            let l = l.to_ascii_lowercase();
            l.contains("utf-8") || l.contains("utf8")
        })
        .unwrap_or(false)
}

/// Whether stderr is an interactive terminal.
pub fn stderr_is_tty() -> bool {
    std::io::stderr().is_terminal()
}

/// Whether stdout is an interactive terminal (color for the short commands' lines there).
pub fn stdout_is_tty() -> bool {
    std::io::stdout().is_terminal()
}

/// Switches on ANSI processing for the console behind stderr (and stdout); false where that fails, as on consoles
/// older than Windows 10. Elsewhere a terminal takes ANSI codes.
#[cfg(windows)]
pub fn enable_ansi() -> bool {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };
    let enable = |which| {
        // SAFETY: GetStdHandle and the console mode calls take and write only plain values.
        unsafe {
            let h = GetStdHandle(which);
            let mut mode = 0u32;
            if h.is_null() || GetConsoleMode(h, &mut mode) == 0 {
                return false;
            }
            mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0
                || SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    };
    let err = enable(STD_ERROR_HANDLE);
    let _ = enable(STD_OUTPUT_HANDLE);
    // Git Bash (mintty) and other pipes-as-terminals are not consoles: is_terminal() says false there unless an msys
    // pty is recognised, in which case the terminal itself takes ANSI codes.
    err || std::env::var_os("MSYSTEM").is_some()
}

#[cfg(not(windows))]
pub fn enable_ansi() -> bool {
    true
}

/// The terminal's size behind stderr (columns, rows); 80×24 when it can't be read.
pub fn size() -> (usize, usize) {
    imp_size().unwrap_or((80, 24))
}

#[cfg(unix)]
fn imp_size() -> Option<(usize, usize)> {
    // SAFETY: TIOCGWINSZ fills a winsize; nothing else is touched.
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 {
            Some((ws.ws_col as usize, ws.ws_row.max(1) as usize))
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn imp_size() -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Console::{
        GetConsoleScreenBufferInfo, GetStdHandle, CONSOLE_SCREEN_BUFFER_INFO, STD_ERROR_HANDLE,
    };
    // SAFETY: fills a CONSOLE_SCREEN_BUFFER_INFO for the stderr console, if it is one.
    unsafe {
        let h = GetStdHandle(STD_ERROR_HANDLE);
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if h.is_null() || GetConsoleScreenBufferInfo(h, &mut info) == 0 {
            return None;
        }
        let w = info.srWindow;
        let cols = (w.Right - w.Left + 1).max(1) as usize;
        let rows = (w.Bottom - w.Top + 1).max(1) as usize;
        Some((cols, rows))
    }
}

#[cfg(not(any(unix, windows)))]
fn imp_size() -> Option<(usize, usize)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            lang: Some("en_US.UTF-8".into()),
            wt_session: true,
            ..Env::default()
        }
    }

    #[test]
    fn auto_draws_live_only_on_an_ansi_terminal() {
        let live = decide(Progress::Auto, true, true, &env());
        assert!(live.live && live.color && live.unicode);
        assert_eq!(
            decide(Progress::Auto, false, true, &env()),
            Caps::PLAIN,
            "redirected"
        );
        assert_eq!(
            decide(Progress::Auto, true, false, &env()),
            Caps::PLAIN,
            "no ANSI (old console)"
        );
        let dumb = Env {
            term: Some("dumb".into()),
            ..env()
        };
        assert_eq!(
            decide(Progress::Auto, true, true, &dumb),
            Caps::PLAIN,
            "TERM=dumb"
        );
        let ci = Env { ci: true, ..env() };
        assert_eq!(decide(Progress::Auto, true, true, &ci), Caps::PLAIN, "CI");
    }

    #[test]
    fn plain_and_tty_override_the_guess() {
        assert_eq!(decide(Progress::Plain, true, true, &env()), Caps::PLAIN);
        assert!(decide(Progress::Tty, false, true, &env()).live);
        assert!(
            !decide(Progress::Tty, true, false, &env()).live,
            "never codes a console can't take"
        );
    }

    #[test]
    fn no_color_keeps_the_live_view_without_color() {
        let nc = Env {
            no_color: true,
            ..env()
        };
        let caps = decide(Progress::Auto, true, true, &nc);
        assert!(caps.live && !caps.color);
    }

    #[test]
    fn unicode_needs_a_terminal_known_to_show_it() {
        let bare = Env::default();
        assert!(!decide(Progress::Tty, true, true, &bare).unicode);
    }
}
