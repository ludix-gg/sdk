//! Where the long commands (`ldx push`, `ldx channels set`, ...) print: the terminal through a [`crate::ui::Session`]
//! (steps), plain lines through [`Stdio`], a list in tests.
//!
//! The step methods have plain defaults, so an `Out` that only collects `say` and `warn` lines sees exactly the
//! lines ldx prints in plain mode with `--verbose`.

/// Lines for the user: `say` goes to stdout, `warn` to stderr.
pub trait Out: Send + Sync {
    /// A progress line (plain mode prints it; the live view shows the steps instead).
    fn say(&self, line: &str);
    /// A warning, on stderr (the live view keeps it under its step).
    fn warn(&self, line: &str);
    /// A result for scripts, on stdout in every mode.
    fn result(&self, line: &str) {
        self.say(line)
    }
    /// Step `title` starts; the running one ends.
    fn step(&self, _title: &str) {}
    /// The running step's counts and sizes, shown beside its title.
    fn totals(&self, _t: &str) {}
    /// The running step's progress: beside its title, and every few seconds as a plain line.
    fn progress(&self, _t: &str) {}
    /// One item of the running step's work: `detail` among the live view's last lines, `plain` as a line (in plain
    /// mode only with `--verbose`).
    fn item(&self, _detail: &str, plain: &str) {
        self.say(plain)
    }
    /// The running step is done; `summary` replaces its totals.
    fn done(&self, _summary: Option<&str>) {}
}

/// The terminal, line by line.
pub struct Stdio;

impl Out for Stdio {
    fn say(&self, line: &str) {
        println!("{line}");
    }

    fn warn(&self, line: &str) {
        eprintln!("{line}");
    }
}
