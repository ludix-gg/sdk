//! Where `ldx push` and `ldx channels set` print their lines: the terminal in `ldx`, a list in tests.

/// Lines for the user: `say` goes to stdout, `warn` to stderr.
pub trait Out: Send + Sync {
    fn say(&self, line: &str);
    fn warn(&self, line: &str);
}

/// The terminal.
pub struct Stdio;

impl Out for Stdio {
    fn say(&self, line: &str) {
        println!("{line}");
    }

    fn warn(&self, line: &str) {
        eprintln!("{line}");
    }
}
