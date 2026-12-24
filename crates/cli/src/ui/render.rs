//! The live view of a long command, as lines: a header, then one title line per step, the running step's last lines
//! under it, a failed step's error, and every step's warnings. Pure: the same board, time, size and style always give
//! the same lines, so the tests can compare them at fixed widths.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// How a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Running,
    Done,
    Failed,
}

/// Colors and symbols. Without color the symbols still tell the statuses apart; without Unicode they are ASCII.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub color: bool,
    pub unicode: bool,
}

impl Style {
    /// No color, ASCII symbols.
    pub const PLAIN: Style = Style {
        color: false,
        unicode: false,
    };

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color && !s.is_empty() {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn green(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.paint("36", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.paint("31", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.paint("33", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }

    /// The status symbol, one column wide.
    pub fn symbol(&self, status: Status) -> &'static str {
        match (status, self.unicode) {
            (Status::Pending, true) => "○",
            (Status::Running, true) => "●",
            (Status::Done, true) => "✓",
            (Status::Failed, true) => "✗",
            (Status::Pending, false) => "-",
            (Status::Running, false) => ">",
            (Status::Done, false) => "+",
            (Status::Failed, false) => "x",
        }
    }

    /// The symbol in its status color.
    pub fn status_symbol(&self, status: Status) -> String {
        let s = self.symbol(status);
        match status {
            Status::Pending => self.dim(s),
            Status::Running => self.cyan(s),
            Status::Done => self.green(s),
            Status::Failed => self.red(s),
        }
    }

    /// Marks a warning line.
    pub fn warn_mark(&self) -> &'static str {
        "!"
    }

    /// The ellipsis for shortened text.
    pub fn ellipsis(&self) -> &'static str {
        if self.unicode {
            "…"
        } else {
            "..."
        }
    }
}

/// One step of a command.
#[derive(Debug, Clone)]
pub struct Step {
    pub title: String,
    pub status: Status,
    /// Counts and sizes beside the title ("3,944 files, 247 MB"; "1,322 / 3,944   90 / 247 MB").
    pub totals: String,
    pub started: Option<Instant>,
    /// Set when the step ends.
    pub elapsed: Option<Duration>,
    /// The running step's last lines (file names, a tool's output).
    pub tail: VecDeque<String>,
    /// Shown under the step whatever its status.
    pub warnings: Vec<String>,
    /// A failed step's error.
    pub error: Option<String>,
}

impl Step {
    pub fn new(title: &str) -> Step {
        Step {
            title: title.to_string(),
            status: Status::Pending,
            totals: String::new(),
            started: None,
            elapsed: None,
            tail: VecDeque::new(),
            warnings: Vec::new(),
            error: None,
        }
    }

    /// How long the step has run (so far, or in all once it ended).
    pub fn took(&self, now: Instant) -> Option<Duration> {
        self.elapsed
            .or_else(|| self.started.map(|s| now.saturating_duration_since(s)))
    }
}

/// A command's steps.
#[derive(Debug, Clone)]
pub struct Board {
    /// "ldx push 2.0.6".
    pub header: String,
    pub started: Instant,
    /// Set when the command ends.
    pub finished: Option<Duration>,
    pub steps: Vec<Step>,
    /// How many last lines a running step shows.
    pub tail_lines: usize,
}

impl Board {
    pub fn new(header: &str, started: Instant, tail_lines: usize) -> Board {
        Board {
            header: header.to_string(),
            started,
            finished: None,
            steps: Vec::new(),
            tail_lines,
        }
    }
}

/// "0.4s", "18s", "1m 42s", "2h 05m".
pub fn elapsed(d: Duration) -> String {
    let s = d.as_secs();
    if d < Duration::from_secs(10) {
        format!("{:.1}s", d.as_secs_f64())
    } else if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    }
}

/// "3,944".
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "247 MB", "1.5 GB", "812 KB", "12 B" (decimal units, as file managers show sizes).
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64 / 1000.0;
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", UNITS[unit])
    } else {
        format!("{} {}", v.round() as u64, UNITS[unit])
    }
}

/// Columns `s` takes on a terminal.
pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// `s` cut to at most `max` columns, keeping the start ("Data/Object2/st…").
pub fn fit_right(s: &str, max: usize, style: &Style) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let ell = style.ellipsis();
    let room = max.saturating_sub(width(ell));
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw > room {
            break;
        }
        out.push(c);
        w += cw;
    }
    if max >= width(ell) {
        out.push_str(ell);
    }
    out
}

/// `s` cut to at most `max` columns, keeping the end ("…ect2/steel_01.OZT"): for paths, where the file name matters.
pub fn fit_left(s: &str, max: usize, style: &Style) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let ell = style.ellipsis();
    let room = max.saturating_sub(width(ell));
    let mut tail: Vec<char> = Vec::new();
    let mut w = 0;
    for c in s.chars().rev() {
        let cw = c.width().unwrap_or(0);
        if w + cw > room {
            break;
        }
        tail.push(c);
        w += cw;
    }
    let mut out = if max >= width(ell) {
        ell.to_string()
    } else {
        String::new()
    };
    out.extend(tail.into_iter().rev());
    out
}

/// `s` broken into lines of at most `max` columns, at spaces where it can.
pub fn wrap(s: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut lines = Vec::new();
    for para in s.lines() {
        let mut line = String::new();
        let mut w = 0;
        for word in para.split(' ') {
            let ww = width(word);
            if w > 0 && w + 1 + ww > max {
                lines.push(std::mem::take(&mut line));
                w = 0;
            }
            if w > 0 {
                line.push(' ');
                w += 1;
            }
            // A word longer than a whole line is split where it has to be.
            for c in word.chars() {
                let cw = c.width().unwrap_or(0);
                if w + cw > max && w > 0 {
                    lines.push(std::mem::take(&mut line));
                    w = 0;
                }
                line.push(c);
                w += cw;
            }
        }
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// A line with `left` and `right` (both unstyled) `cols` columns apart at most: `right` flush right, `left`
/// shortened when they don't fit, `right` dropped when even that doesn't help. Returns the two parts and the padding.
fn spread(left: &str, right: &str, cols: usize, style: &Style) -> (String, String, String) {
    let (lw, rw) = (width(left), width(right));
    if right.is_empty() {
        return (
            fit_right(left.trim_end(), cols, style),
            String::new(),
            String::new(),
        );
    }
    if lw + 2 + rw <= cols {
        return (
            left.to_string(),
            " ".repeat(cols - lw - rw),
            right.to_string(),
        );
    }
    if rw + 2 + 8 <= cols {
        let l = fit_right(left, cols - rw - 2, style);
        let pad = cols - width(&l) - rw;
        return (l, " ".repeat(pad), right.to_string());
    }
    (fit_right(left, cols, style), String::new(), String::new())
}

/// The lines of `board` at `now` for a terminal `cols` wide and `rows` high. Every line is at most `cols - 1`
/// columns, so none wraps (the last column is left free: some terminals wrap on it).
pub fn render(board: &Board, now: Instant, cols: usize, rows: usize, style: &Style) -> Vec<String> {
    let cols = cols.max(20) - 1;
    let total = board
        .finished
        .unwrap_or_else(|| now.saturating_duration_since(board.started));
    let mut out = Vec::new();
    let (l, pad, r) = spread(&board.header, &elapsed(total), cols, style);
    out.push(format!("{}{pad}{}", style.bold(&l), style.dim(&r)));

    let title_w = board
        .steps
        .iter()
        .map(|s| width(&s.title))
        .max()
        .unwrap_or(0)
        .min(cols / 3);
    // Detail lines of the running step come last when the screen is short: count what must stay first.
    let mut fixed = 1;
    for s in &board.steps {
        fixed += 1 + s.warnings.len();
        if let Some(e) = &s.error {
            fixed += wrap(e, cols.saturating_sub(5)).len();
        }
    }
    let mut tail_room = rows.saturating_sub(1).saturating_sub(fixed);

    for s in &board.steps {
        let sym = style.symbol(s.status);
        let title = fit_right(&s.title, title_w, style);
        let title_pad = " ".repeat(title_w - width(&title));
        // Unstyled, to measure: " ✓ Title    totals"
        let left = if s.totals.is_empty() {
            format!(" {sym} {title}{title_pad}")
        } else {
            format!(" {sym} {title}{title_pad}  {}", s.totals)
        };
        let right = match s.status {
            Status::Pending => String::new(),
            _ => s.took(now).map(elapsed).unwrap_or_default(),
        };
        let (l, pad, r) = spread(&left, &right, cols, style);
        // Style the parts of the (possibly shortened) left side: the symbol, the title, the totals.
        let prefix_w = 3; // " ✓ "
        let body: String = l.chars().skip(prefix_w).collect();
        let (t, rest) = split_at_width(&body, title_w);
        let title_styled = match s.status {
            Status::Pending => style.dim(&t),
            Status::Failed => style.red(&t),
            _ => t,
        };
        out.push(format!(
            " {} {title_styled}{rest}{pad}{}",
            style.status_symbol(s.status),
            style.dim(&r)
        ));

        for w in &s.warnings {
            let mark = style.warn_mark();
            for (i, line) in wrap(w, cols.saturating_sub(5)).into_iter().enumerate() {
                let lead = if i == 0 { mark } else { " " };
                out.push(format!("   {} {}", style.yellow(lead), style.yellow(&line)));
            }
        }
        let show_tail = matches!(s.status, Status::Running | Status::Failed);
        if show_tail {
            let n = s.tail.len().min(board.tail_lines).min(tail_room);
            tail_room -= n;
            for line in s.tail.iter().skip(s.tail.len() - n) {
                out.push(format!(
                    "     {}",
                    style.dim(&fit_left(line, cols.saturating_sub(5), style))
                ));
            }
        }
        if let (Status::Failed, Some(e)) = (s.status, &s.error) {
            for line in wrap(e, cols.saturating_sub(5)) {
                out.push(format!("     {}", style.red(&line)));
            }
        }
    }
    out
}

/// `s` split after `cols` columns.
fn split_at_width(s: &str, cols: usize) -> (String, String) {
    let mut w = 0;
    let mut idx = s.len();
    for (i, c) in s.char_indices() {
        let cw = c.width().unwrap_or(0);
        if w + cw > cols {
            idx = i;
            break;
        }
        w += cw;
    }
    (s[..idx].to_string(), s[idx..].to_string())
}

/// `s` without ANSI color codes (what the tests and width checks look at).
pub fn strip(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNI: Style = Style {
        color: false,
        unicode: true,
    };
    const COLOR: Style = Style {
        color: true,
        unicode: true,
    };

    /// `l` and `r` on a 70-column terminal's line (69 columns used).
    fn lr(l: &str, r: &str) -> String {
        format!("{l}{}{r}", " ".repeat(69 - width(l) - width(r)))
    }

    fn board(at: Instant) -> Board {
        let mut b = Board::new("ldx push 2.0.6", at, 3);
        let mut scan = Step::new("Scan files");
        scan.status = Status::Done;
        scan.totals = "3,944 files, 247 MB".into();
        scan.elapsed = Some(Duration::from_millis(2100));
        let mut create = Step::new("Create release");
        create.status = Status::Done;
        create.elapsed = Some(Duration::from_millis(400));
        create.warnings =
            vec!["This release is public. Use --private to keep it for testers.".into()];
        let mut upload = Step::new("Upload files");
        upload.status = Status::Running;
        upload.totals = "1,322 / 3,944   90 / 247 MB".into();
        upload.started = Some(at + Duration::from_millis(2500));
        upload.tail = [
            "Data/Object2/steel_01.OZT",
            "Data/Object2/steel_02.OZT",
            "Data/World1/terrain.map",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        b.steps = vec![scan, create, upload, Step::new("Publish")];
        b
    }

    #[test]
    fn a_running_push_at_70_columns() {
        let at = Instant::now();
        let lines = render(&board(at), at + Duration::from_secs(102), 70, 40, &UNI);
        let expect = [
            lr("ldx push 2.0.6", "1m 42s"),
            lr(" ✓ Scan files      3,944 files, 247 MB", "2.1s"),
            lr(" ✓ Create release", "0.4s"),
            "   ! This release is public. Use --private to keep it for testers.".into(),
            lr(" ● Upload files    1,322 / 3,944   90 / 247 MB", "1m 39s"),
            "     Data/Object2/steel_01.OZT".into(),
            "     Data/Object2/steel_02.OZT".into(),
            "     Data/World1/terrain.map".into(),
            " ○ Publish".into(),
        ];
        assert_eq!(lines, expect);
    }

    /// The examples for review: a finished push and a failed one, as they look on a 70-column terminal.
    #[test]
    fn a_finished_push_and_a_failed_one_at_70_columns() {
        let at = Instant::now();
        let mut b = board(at);
        b.steps[1].totals = "3,944 files to upload".into();
        b.steps[2].status = Status::Done;
        b.steps[2].totals = "3,944 files, 247 MB".into();
        b.steps[2].elapsed = Some(Duration::from_secs(81));
        b.steps[2].tail.clear();
        b.steps[3].status = Status::Done;
        b.steps[3].totals = "live on channel \"live\"".into();
        b.steps[3].elapsed = Some(Duration::from_secs(18));
        b.finished = Some(Duration::from_secs(102));
        let lines = render(&b, at + Duration::from_secs(500), 70, 40, &UNI);
        assert_eq!(
            lines,
            [
                lr("ldx push 2.0.6", "1m 42s"),
                lr(" ✓ Scan files      3,944 files, 247 MB", "2.1s"),
                lr(" ✓ Create release  3,944 files to upload", "0.4s"),
                "   ! This release is public. Use --private to keep it for testers.".into(),
                lr(" ✓ Upload files    3,944 files, 247 MB", "1m 21s"),
                lr(" ✓ Publish         live on channel \"live\"", "18s"),
            ]
        );

        let mut b = board(at);
        b.steps[1].totals = "3,944 files to upload".into();
        b.steps[2].status = Status::Failed;
        b.steps[2].totals = "0 / 3,944 files, 0 B / 247 MB".into();
        b.steps[2].elapsed = Some(Duration::from_millis(3200));
        b.steps[2].tail.clear();
        b.steps[2].error = Some(
            "could not upload Data/World1/terrain.map: the storage refused the upload (HTTP 403, AccessDenied)"
                .into(),
        );
        b.finished = Some(Duration::from_millis(5700));
        let lines = render(&b, at + Duration::from_secs(500), 70, 40, &UNI);
        assert_eq!(
            lines,
            [
                lr("ldx push 2.0.6", "5.7s"),
                lr(" ✓ Scan files      3,944 files, 247 MB", "2.1s"),
                lr(" ✓ Create release  3,944 files to upload", "0.4s"),
                "   ! This release is public. Use --private to keep it for testers.".into(),
                lr(" ✗ Upload files    0 / 3,944 files, 0 B / 247 MB", "3.2s"),
                "     could not upload Data/World1/terrain.map: the storage refused".into(),
                "     the upload (HTTP 403, AccessDenied)".into(),
                " ○ Publish".into(),
            ]
        );
    }

    #[test]
    fn no_line_is_wider_than_the_terminal_less_one_column() {
        let at = Instant::now();
        for cols in [20, 33, 40, 57, 80, 120] {
            for style in [UNI, COLOR, Style::PLAIN] {
                for line in render(&board(at), at + Duration::from_secs(5), cols, 40, &style) {
                    let w = width(&strip(&line));
                    assert!(w < cols, "{cols} cols: {w} for {line:?}");
                }
            }
        }
    }

    #[test]
    fn a_narrow_terminal_shortens_totals_and_paths() {
        let at = Instant::now();
        let lines = render(&board(at), at + Duration::from_secs(102), 40, 40, &UNI);
        // 39 columns: the public warning wraps, the totals are cut, the time stays; "Create release" is cut to the title column (13).
        assert!(
            lines[5].starts_with(" ● Upload files   1,322"),
            "{:?}",
            lines[5]
        );
        assert!(lines[5].ends_with("…  1m 39s"), "{:?}", lines[5]);
        assert_eq!(width(&lines[5]), 39);
        assert_eq!(lines[2], lr39(" ✓ Create relea…", "0.4s"));
        assert_eq!(lines[3], "   ! This release is public. Use");
        assert_eq!(lines[4], "     --private to keep it for testers.");
        let mut b = board(at);
        b.steps[2].tail = ["Data/Object2/a/much/longer/path/steel_01.OZT".to_string()].into();
        let lines = render(&b, at, 40, 40, &UNI);
        assert_eq!(lines[6], "     …2/a/much/longer/path/steel_01.OZT");
    }

    fn lr39(l: &str, r: &str) -> String {
        format!("{l}{}{r}", " ".repeat(39 - width(l) - width(r)))
    }

    #[test]
    fn colors_mark_statuses_and_plain_has_ascii_symbols() {
        let at = Instant::now();
        let lines = render(&board(at), at + Duration::from_secs(102), 70, 40, &COLOR);
        assert!(lines[1].starts_with(" \x1b[32m✓\x1b[0m "), "{:?}", lines[1]);
        assert!(lines[4].starts_with(" \x1b[36m●\x1b[0m "), "{:?}", lines[4]);
        assert!(
            lines[3].contains("\x1b[33m"),
            "warnings in yellow: {:?}",
            lines[3]
        );
        assert!(lines[5].contains("\x1b[2m"), "details dim: {:?}", lines[5]);
        let plain = render(
            &board(at),
            at + Duration::from_secs(102),
            70,
            40,
            &Style::PLAIN,
        );
        assert!(plain.iter().all(|l| !l.contains('\x1b')));
        assert_eq!(&plain[1][..3], " + ");
        assert_eq!(&plain[4][..3], " > ");
        assert_eq!(&plain[8][..3], " - ");
    }

    #[test]
    fn a_failed_step_keeps_its_last_lines_and_its_error() {
        let at = Instant::now();
        let mut b = board(at);
        b.steps[2].status = Status::Failed;
        b.steps[2].elapsed = Some(Duration::from_secs(3));
        b.steps[2].error = Some(
            "could not upload Data/World1/terrain.map: the storage refused the upload (HTTP 403, AccessDenied)"
                .into(),
        );
        b.finished = Some(Duration::from_secs(6));
        let lines = render(&b, at + Duration::from_secs(60), 70, 40, &UNI);
        assert_eq!(lines[0], format!("ldx push 2.0.6{}6.0s", " ".repeat(51)));
        assert!(
            lines[4].starts_with(" ✗ Upload files    1,322"),
            "{:?}",
            lines[4]
        );
        assert_eq!(lines[7], "     Data/World1/terrain.map");
        assert_eq!(
            lines[8..10],
            [
                "     could not upload Data/World1/terrain.map: the storage refused",
                "     the upload (HTTP 403, AccessDenied)",
            ]
        );
    }

    #[test]
    fn finished_steps_collapse_to_their_title_line() {
        let at = Instant::now();
        let mut b = board(at);
        b.steps[2].status = Status::Done;
        b.steps[2].elapsed = Some(Duration::from_secs(99));
        b.steps[2].totals = "3,944 files, 247 MB".into();
        let lines = render(&b, at + Duration::from_secs(102), 70, 40, &UNI);
        assert_eq!(lines.len(), 6);
        assert!(lines.iter().all(|l| !l.contains("steel")));
    }

    #[test]
    fn a_short_terminal_drops_detail_lines_first() {
        let at = Instant::now();
        let lines = render(&board(at), at + Duration::from_secs(102), 70, 8, &UNI);
        // header, 4 steps and a warning = 6 lines; 7 fit (8 rows less one): one detail line.
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[5], "     Data/World1/terrain.map");
    }

    #[test]
    fn wide_characters_count_two_columns() {
        let at = Instant::now();
        let mut b = board(at);
        b.steps[2].tail = ["データ/オブジェクト/鋼鉄_01.OZT".to_string()].into();
        for line in render(&b, at, 30, 40, &UNI) {
            assert!(width(&line) < 30, "{line:?}");
        }
    }

    #[test]
    fn numbers_sizes_and_times() {
        assert_eq!(count(3944), "3,944");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000_000), "1,000,000");
        assert_eq!(size(12), "12 B");
        assert_eq!(size(247_000_000), "247 MB");
        assert_eq!(size(1_500_000_000), "1.5 GB");
        assert_eq!(elapsed(Duration::from_millis(400)), "0.4s");
        assert_eq!(elapsed(Duration::from_secs(18)), "18s");
        assert_eq!(elapsed(Duration::from_secs(102)), "1m 42s");
        assert_eq!(elapsed(Duration::from_secs(7500)), "2h 05m");
    }

    #[test]
    fn wrap_and_fit() {
        assert_eq!(wrap("aaa bbb ccc", 7), ["aaa bbb", "ccc"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(
            fit_left("Data/Object2/steel_01.OZT", 12, &UNI),
            "…teel_01.OZT"
        );
        assert_eq!(fit_right("Create release", 8, &Style::PLAIN), "Creat...");
    }
}
