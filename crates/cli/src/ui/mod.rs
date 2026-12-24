//! How `ldx` shows its work. The long commands (`push`, `launcher build`, `launcher push`, `sync`, `verify`) run in
//! steps: on an interactive terminal a live view on stderr redraws them in place ([`render`]); anywhere else
//! (redirected output, CI, `TERM=dumb`, `--progress plain`, `--verbose`) they print the plain lines ldx always
//! printed, with progress every few seconds instead of a line per file. Results meant for scripts stay on stdout in
//! both. The short commands keep their lines, in color on a terminal ([`paint`]).

pub mod render;
pub mod term;

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use render::{Board, Status, Step, Style};
pub use term::Progress;

use crate::out::Out;

/// Plain mode prints a step's progress at most this often.
pub const PLAIN_EVERY: Duration = Duration::from_secs(5);
/// The live view redraws at most this often.
const FRAME_EVERY: Duration = Duration::from_millis(100);

/// What `main` decided from `--progress`, `--verbose` and the terminal.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub caps: term::Caps,
    pub verbose: bool,
    /// Color for the short commands' lines on stdout and stderr (terminals that take it, no `NO_COLOR`).
    pub color_stdout: bool,
    pub color_stderr: bool,
}

impl Settings {
    /// Plain, no color: what tests and library callers get unless `main` set something else.
    pub const PLAIN: Settings = Settings {
        caps: term::Caps::PLAIN,
        verbose: false,
        color_stdout: false,
        color_stderr: false,
    };

    /// From the flags and the real terminal and environment.
    pub fn detect(progress: Progress, verbose: bool) -> Settings {
        let env = term::Env::read();
        let ansi = term::enable_ansi();
        // --verbose lists every file and the tools' whole output: plain lines.
        let progress = if verbose { Progress::Plain } else { progress };
        let caps = term::decide(progress, term::stderr_is_tty(), ansi, &env);
        let colorable = |tty: bool| {
            progress != Progress::Plain
                && tty
                && ansi
                && !env.no_color
                && env.term.as_deref() != Some("dumb")
        };
        Settings {
            caps,
            verbose,
            color_stdout: colorable(term::stdout_is_tty()),
            color_stderr: colorable(term::stderr_is_tty()),
        }
    }
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

/// Sets how ldx shows its work, once, before any command runs.
pub fn init(s: Settings) {
    let _ = SETTINGS.set(s);
}

pub fn settings() -> Settings {
    *SETTINGS.get().unwrap_or(&Settings::PLAIN)
}

/// Line kinds of the short commands, for [`paint`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Something done: green.
    Ok,
    /// Something wrong: red.
    Bad,
    /// A note or warning: yellow.
    Note,
    /// Ids, times and other secondary text: dim.
    Dim,
}

fn paint_with(color: bool, kind: Kind, s: &str) -> String {
    let style = Style {
        color,
        unicode: false,
    };
    match kind {
        Kind::Ok => style.green(s),
        Kind::Bad => style.red(s),
        Kind::Note => style.yellow(s),
        Kind::Dim => style.dim(s),
    }
}

/// `s` in the color of `kind` when stdout is a terminal that shows color; `s` unchanged otherwise.
pub fn paint(kind: Kind, s: &str) -> String {
    paint_with(settings().color_stdout, kind, s)
}

/// [`paint`] for stderr.
pub fn paint_err(kind: Kind, s: &str) -> String {
    paint_with(settings().color_stderr, kind, s)
}

/// Whether the running command's live view already showed its error (then `main` doesn't print it again).
static ERROR_SHOWN: AtomicBool = AtomicBool::new(false);

pub fn error_shown() -> bool {
    ERROR_SHOWN.load(Ordering::Relaxed)
}

/// The session of the running long command, if any: [`warn`] and [`step`] reach it from code that has no `Out`.
static CURRENT: Mutex<Option<Arc<Session>>> = Mutex::new(None);

fn current() -> Option<Arc<Session>> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Where a long command without an `Out` of its own prints: the running session, or plain lines.
pub fn out() -> Arc<dyn Out> {
    match current() {
        Some(s) => s as Arc<dyn Out>,
        None => Arc::new(crate::out::Stdio),
    }
}

/// Starts `title` in the running session (nothing without one).
pub fn step(title: &str) {
    if let Some(s) = current() {
        s.step(title);
    }
}

/// A warning: under the current step in the live view (and kept there), on stderr as it is otherwise.
pub fn warn(line: &str) {
    match current() {
        Some(s) => s.warn(line),
        None => eprintln!("{line}"),
    }
}

/// A line of the current step's work (a tool's output): the live view's last lines; nothing in plain mode, where the
/// caller lets the tool write to the terminal itself.
pub fn item(line: &str) {
    if let Some(s) = current() {
        s.detail(line);
    }
}

/// Whether a live view is drawing: a build then captures its tools' output instead of passing it through.
pub fn is_live() -> bool {
    current().is_some_and(|s| s.live)
}

/// Called on Ctrl+C before ldx exits: stops the live view and leaves the terminal on a fresh line, colors off.
pub fn interrupted() {
    if let Some(s) = current() {
        s.stop_drawing();
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(b"\x1b[0m\n");
        let _ = err.flush();
    }
}

struct Inner {
    board: Board,
    /// The index of the running step.
    current: Option<usize>,
    /// Plain mode: when the running step last printed its progress.
    last_progress: Instant,
    /// Live mode: stdout lines held until the view ends, so they don't cut into it.
    results: Vec<String>,
    /// Live mode: the last frame drawn (its lines' widths, to clear it again), and its text.
    drawn: Vec<usize>,
    last_text: String,
    /// Live mode: no more drawing (the end, or Ctrl+C).
    stopped: bool,
    /// Lines of the running step's work beyond what the view shows, for a failure's report.
    log: std::collections::VecDeque<String>,
}

/// A long command's steps. Implements [`Out`]: plain mode prints the lines as `Stdio` would.
pub struct Session {
    live: bool,
    verbose: bool,
    style: Style,
    inner: Mutex<Inner>,
    drawing: AtomicBool,
    /// Tests: plain lines collected here (`true` for stderr) instead of printed.
    captured: Option<Mutex<Vec<(bool, String)>>>,
}

/// Lines a failed step keeps for its report.
const LOG_LINES: usize = 40;

impl Session {
    /// A session for `header` ("ldx push 2.0.6") with the steps known up front (`step` adds others as they start).
    /// The running step shows its last `tail` lines. Becomes the current session until [`Session::finish`].
    pub fn start(header: &str, steps: &[&str], tail: usize) -> Arc<Session> {
        Session::start_with(settings(), header, steps, tail, true)
    }

    fn start_with(
        s: Settings,
        header: &str,
        steps: &[&str],
        tail: usize,
        draw: bool,
    ) -> Arc<Session> {
        let mut board = Board::new(header, Instant::now(), tail);
        board.steps = steps.iter().map(|t| Step::new(t)).collect();
        let session = Arc::new(Session {
            live: s.caps.live,
            verbose: s.verbose,
            style: Style {
                color: s.caps.color,
                unicode: s.caps.unicode,
            },
            inner: Mutex::new(Inner {
                board,
                current: None,
                last_progress: Instant::now(),
                results: Vec::new(),
                drawn: Vec::new(),
                last_text: String::new(),
                stopped: false,
                log: Default::default(),
            }),
            drawing: AtomicBool::new(false),
            captured: (!draw).then(|| Mutex::new(Vec::new())),
        });
        if draw {
            *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(session.clone());
            if session.live {
                crate::build::ensure_interrupt_handler();
                session.drawing.store(true, Ordering::Relaxed);
                let s = session.clone();
                std::thread::spawn(move || {
                    while s.drawing.load(Ordering::Relaxed) {
                        s.draw();
                        std::thread::sleep(FRAME_EVERY);
                    }
                });
            }
        }
        session
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stop_drawing(&self) {
        self.drawing.store(false, Ordering::Relaxed);
        self.lock().stopped = true;
    }

    /// Redraws the live view if it changed.
    fn draw(&self) {
        let mut inner = self.lock();
        if inner.stopped {
            return;
        }
        self.draw_locked(&mut inner, false);
    }

    fn draw_locked(&self, inner: &mut Inner, last: bool) {
        let (cols, rows) = term::size();
        let lines = render::render(&inner.board, Instant::now(), cols, rows, &self.style);
        let text = lines.join("\n");
        if text == inner.last_text && !last {
            return;
        }
        let mut buf = String::new();
        // Back to the top of the previous frame: each of its lines takes one row, or more if the terminal got
        // narrower since and it now wraps.
        let up: usize = inner
            .drawn
            .iter()
            .map(|&w| w.max(1).div_ceil(cols.max(1)))
            .sum();
        if up > 0 {
            buf.push_str(&format!("\x1b[{up}A\r"));
        }
        buf.push_str("\x1b[J");
        for l in &lines {
            buf.push_str(l);
            buf.push('\n');
        }
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(buf.as_bytes());
        let _ = err.flush();
        inner.drawn = lines
            .iter()
            .map(|l| render::width(&render::strip(l)))
            .collect();
        inner.last_text = text;
    }

    /// Plain mode: a line on stdout.
    fn plain_out(&self, line: &str) {
        self.emit(false, line);
    }

    /// A plain line on stdout (or stderr), or into `captured`.
    fn emit(&self, stderr: bool, line: &str) {
        match &self.captured {
            Some(c) => c
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((stderr, line.to_string())),
            None if stderr => eprintln!("{line}"),
            None => println!("{line}"),
        }
    }

    /// A plain-mode session that collects its lines instead of printing them, for tests of what ldx prints in
    /// plain mode (with `verbose`, as `--verbose`). Not the current session.
    pub fn plain_capture(header: &str, steps: &[&str], verbose: bool) -> Arc<Session> {
        Session::start_with(
            Settings {
                verbose,
                ..Settings::PLAIN
            },
            header,
            steps,
            3,
            false,
        )
    }

    /// The lines a [`Session::plain_capture`] session printed: `("out" | "err", line)`.
    pub fn captured(&self) -> Vec<(&'static str, String)> {
        self.captured
            .as_ref()
            .map(|c| {
                c.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .map(|(err, l)| (if *err { "err" } else { "out" }, l.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Ends the running step (as done), if any.
    fn end_current(inner: &mut Inner, summary: Option<&str>) {
        if let Some(i) = inner.current.take() {
            let s = &mut inner.board.steps[i];
            s.status = Status::Done;
            s.elapsed = s.started.map(|t| t.elapsed());
            if let Some(sum) = summary {
                s.totals = sum.to_string();
            }
            s.tail.clear();
        }
        inner.log.clear();
    }

    /// Starts the step titled `title` (the next pending one by that title, or a new one); the running one ends.
    pub fn step(&self, title: &str) {
        let mut inner = self.lock();
        Self::end_current(&mut inner, None);
        let i = match inner
            .board
            .steps
            .iter()
            .position(|s| s.title == title && s.status == Status::Pending)
        {
            Some(i) => i,
            None => {
                inner.board.steps.push(Step::new(title));
                inner.board.steps.len() - 1
            }
        };
        let s = &mut inner.board.steps[i];
        s.status = Status::Running;
        s.started = Some(Instant::now());
        inner.current = Some(i);
        inner.last_progress = Instant::now();
    }

    /// The running step's totals (live view only).
    pub fn totals(&self, t: &str) {
        let mut inner = self.lock();
        if let Some(i) = inner.current {
            inner.board.steps[i].totals = t.to_string();
        }
    }

    /// The running step's progress: the live view's totals; in plain mode a line "<step>: <t>" every few seconds.
    pub fn progress(&self, t: &str) {
        let mut inner = self.lock();
        let Some(i) = inner.current else { return };
        inner.board.steps[i].totals = t.to_string();
        if !self.live && inner.last_progress.elapsed() >= PLAIN_EVERY {
            inner.last_progress = Instant::now();
            let title = inner.board.steps[i].title.clone();
            drop(inner);
            self.plain_out(&format!("{title}: {t}"));
        }
    }

    /// A line of the running step's work: one of the live view's last lines; plain mode prints `plain` only with
    /// `--verbose`.
    pub fn item_line(&self, detail: &str, plain: &str) {
        if self.live {
            self.detail(detail);
        } else if self.verbose {
            self.plain_out(plain);
        }
    }

    /// One of the running step's last lines (live view); kept for a failure's report.
    pub fn detail(&self, line: &str) {
        let line = clean(line);
        if line.is_empty() {
            return;
        }
        let mut inner = self.lock();
        let Some(i) = inner.current else { return };
        let tail = inner.board.tail_lines.max(1);
        let s = &mut inner.board.steps[i];
        s.tail.push_back(line.clone());
        while s.tail.len() > tail {
            s.tail.pop_front();
        }
        inner.log.push_back(line);
        while inner.log.len() > LOG_LINES {
            inner.log.pop_front();
        }
    }

    /// Ends the running step as done; `summary` replaces its totals.
    pub fn done(&self, summary: Option<&str>) {
        Self::end_current(&mut self.lock(), summary);
    }

    /// Ends the session: on success the running step is done; on failure it stays open, marked failed, with `error`
    /// and its last lines. The live view draws its last frame and the held stdout lines follow it.
    pub fn finish(&self, error: Option<&str>) {
        self.drawing.store(false, Ordering::Relaxed);
        let mut inner = self.lock();
        match (error, inner.current) {
            (None, _) => Self::end_current(&mut inner, None),
            (Some(e), Some(i)) => {
                // The failed step shows more of its work than a running one: enough of a tool's output to see why.
                let log: std::collections::VecDeque<String> = inner.log.iter().cloned().collect();
                inner.board.tail_lines = inner.board.tail_lines.max(LOG_LINES);
                let s = &mut inner.board.steps[i];
                if log.len() > s.tail.len() {
                    s.tail = log;
                }
                s.status = Status::Failed;
                s.elapsed = s.started.map(|t| t.elapsed());
                s.error = Some(e.to_string());
                if self.live {
                    ERROR_SHOWN.store(true, Ordering::Relaxed);
                }
            }
            // Failed between steps: main prints the error.
            (Some(_), None) => {}
        }
        inner.board.finished = Some(inner.board.started.elapsed());
        if self.live && !inner.stopped && self.captured.is_none() {
            self.draw_locked(&mut inner, true);
            inner.stopped = true;
        }
        let results = std::mem::take(&mut inner.results);
        drop(inner);
        for r in results {
            self.emit(false, &r);
        }
        let mut cur = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        if cur.as_ref().is_some_and(|c| std::ptr::eq(c.as_ref(), self)) {
            *cur = None;
        }
    }

    /// The board as it stands (tests).
    pub fn board(&self) -> Board {
        self.lock().board.clone()
    }

    /// The failed step's last lines beyond its tail (a build's tool output), for the report after the view.
    pub fn log(&self) -> Vec<String> {
        self.lock().log.iter().cloned().collect()
    }
}

impl Out for Session {
    /// A progress line ldx always printed: plain mode prints it on stdout; the live view shows the steps instead.
    fn say(&self, line: &str) {
        if !self.live {
            self.plain_out(line);
        }
    }

    /// A warning: stays under the running step in the live view; stderr in plain mode.
    fn warn(&self, line: &str) {
        if self.live {
            let mut inner = self.lock();
            let i = inner.current.or_else(|| {
                inner
                    .board
                    .steps
                    .iter()
                    .rposition(|s| s.status != Status::Pending)
            });
            match i {
                Some(i) => inner.board.steps[i].warnings.push(line.to_string()),
                None => {
                    if let Some(first) = inner.board.steps.first_mut() {
                        first.warnings.push(line.to_string());
                    }
                }
            }
        } else {
            self.emit(true, line);
        }
    }

    /// A result line for scripts: stdout in both modes (after the live view ends).
    fn result(&self, line: &str) {
        if self.live {
            self.lock().results.push(line.to_string());
        } else {
            self.plain_out(line);
        }
    }

    fn step(&self, title: &str) {
        Session::step(self, title)
    }

    fn totals(&self, t: &str) {
        Session::totals(self, t)
    }

    fn progress(&self, t: &str) {
        Session::progress(self, t)
    }

    fn item(&self, detail: &str, plain: &str) {
        self.item_line(detail, plain)
    }

    fn done(&self, summary: Option<&str>) {
        Session::done(self, summary)
    }
}

/// A tool's output line for the view: color codes gone, only what a carriage return left last (progress bars), no
/// control characters, trailing space trimmed.
pub fn clean(line: &str) -> String {
    let stripped = render::strip(line);
    let last = stripped
        .rsplit('\r')
        .find(|s| !s.trim().is_empty())
        .unwrap_or("");
    last.chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[cfg(test)]
pub(crate) fn test_session(live: bool, verbose: bool, steps: &[&str]) -> Arc<Session> {
    let caps = if live {
        term::Caps {
            live: true,
            color: false,
            unicode: true,
        }
    } else {
        term::Caps::PLAIN
    };
    Session::start_with(
        Settings {
            caps,
            verbose,
            color_stdout: false,
            color_stderr: false,
        },
        "ldx test",
        steps,
        3,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_run_in_order_and_collapse() {
        let s = test_session(true, false, &["Scan files", "Upload files", "Publish"]);
        s.step("Scan files");
        s.totals("3 files, 12 B");
        s.done(None);
        s.step("Upload files");
        for p in ["a", "b", "c", "d"] {
            s.item_line(p, &format!("uploaded {p}"));
        }
        let b = s.board();
        assert_eq!(b.steps[0].status, Status::Done);
        assert_eq!(b.steps[0].totals, "3 files, 12 B");
        assert_eq!(b.steps[1].status, Status::Running);
        assert_eq!(Vec::from(b.steps[1].tail.clone()), ["b", "c", "d"]);
        s.step("Publish");
        let b = s.board();
        assert!(b.steps[1].tail.is_empty(), "a finished step keeps no lines");
        assert_eq!(b.steps[2].status, Status::Running);
    }

    #[test]
    fn a_failure_keeps_the_step_open_with_its_error() {
        let s = test_session(true, false, &["Upload files", "Publish"]);
        s.step("Upload files");
        s.detail("x.bin");
        s.finish(Some(
            "could not upload x.bin: the storage refused the upload (HTTP 403, AccessDenied)",
        ));
        let b = s.board();
        assert_eq!(b.steps[0].status, Status::Failed);
        assert_eq!(Vec::from(b.steps[0].tail.clone()), ["x.bin"]);
        assert!(b.steps[0]
            .error
            .as_deref()
            .unwrap()
            .contains("AccessDenied"));
        assert_eq!(b.steps[1].status, Status::Pending);
        assert!(b.finished.is_some());
    }

    #[test]
    fn warnings_stay_after_the_step_ends() {
        let s = test_session(true, false, &["Create release", "Publish"]);
        s.step("Create release");
        Out::warn(s.as_ref(), "This release is public.");
        s.done(None);
        s.step("Publish");
        assert_eq!(s.board().steps[0].warnings, ["This release is public."]);
    }

    #[test]
    fn steps_not_planned_are_added_as_they_start() {
        let s = test_session(true, false, &[]);
        s.step("Build frontend");
        s.step("Build launcher");
        let b = s.board();
        assert_eq!(b.steps.len(), 2);
        assert_eq!(b.steps[0].status, Status::Done);
    }

    #[test]
    fn plain_mode_prints_progress_every_few_seconds_and_items_only_when_verbose() {
        let s = test_session(false, false, &["Upload files"]);
        s.step("Upload files");
        s.progress("1 / 3 files");
        s.item_line("a", "uploaded a");
        s.lock().last_progress -= PLAIN_EVERY;
        s.progress("2 / 3 files");
        s.progress("3 / 3 files");
        s.done(None);
        s.finish(None);
        assert_eq!(
            s.captured(),
            [("out", "Upload files: 2 / 3 files".to_string())]
        );

        let v = test_session(false, true, &["Upload files"]);
        v.step("Upload files");
        v.item_line("a", "uploaded a");
        Out::warn(v.as_ref(), "careful");
        Out::result(v.as_ref(), "release rel_1 version 1.0.0");
        assert_eq!(
            v.captured(),
            [
                ("out", "uploaded a".to_string()),
                ("err", "careful".to_string()),
                ("out", "release rel_1 version 1.0.0".to_string()),
            ]
        );
    }

    #[test]
    fn the_live_view_holds_results_until_it_ends() {
        let s = test_session(true, false, &["Publish"]);
        s.step("Publish");
        Out::say(s.as_ref(), "status: published");
        Out::result(s.as_ref(), "release rel_1 version 1.0.0");
        assert!(
            s.captured().is_empty(),
            "nothing printed while the view draws"
        );
        s.finish(None);
        assert_eq!(
            s.captured(),
            [("out", "release rel_1 version 1.0.0".to_string())]
        );
    }

    #[test]
    fn tool_lines_are_cleaned_for_the_view() {
        assert_eq!(
            clean("\x1b[32m   Compiling\x1b[0m ludix v0.4.0  "),
            "   Compiling ludix v0.4.0"
        );
        assert_eq!(clean("progress 10%\rprogress 55%\r"), "progress 55%");
        assert_eq!(clean("a\tb\x07"), "a b");
    }
}
