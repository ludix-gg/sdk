//! The launcher's own log file. A release launcher has no console (`windows_subsystem = "windows"`), so what it
//! prints goes nowhere; these lines go to `<app_log_dir>/launcher.log` instead (on Windows
//! `%LOCALAPPDATA%\<identifier>\logs\launcher.log`), so a player can send it to the server's team.
//!
//! - One line each: `<UTC time> <launcher version> [<area>] <message>`; the plugin writes a start line with the
//!   identifier, the launcher channel and the API and CDN hosts.
//! - At 1 MB the file becomes `launcher.1.log` (replacing the one before) and a new one starts.
//! - Never written: URL query strings, and the value of anything that looks like a ticket, code, credential, token,
//!   password or device hash ([`redact`]).
//! - Never in the way: a line that can't be written is dropped, without an error anywhere.
//! - Release builds only: a debug build (`tauri dev`, and the tests) prints each line on stderr instead and writes no
//!   file.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// The log's file name in the log folder.
pub const FILE_NAME: &str = "launcher.log";
/// The previous log, once [`FILE_NAME`] reached [`MAX_BYTES`].
pub const OLD_FILE_NAME: &str = "launcher.1.log";
/// The size at which the log starts over (the old one is kept as [`OLD_FILE_NAME`]).
pub const MAX_BYTES: u64 = 1024 * 1024;

struct Sink {
    path: PathBuf,
    version: String,
    max: u64,
    lock: Mutex<()>,
}

static SINK: OnceLock<Sink> = OnceLock::new();
static API_HOST: OnceLock<String> = OnceLock::new();
/// Lines logged before [`init`] (the launcher core logs before the plugin's setup), written when it runs.
static PENDING: Mutex<Vec<(SystemTime, String, String)>> = Mutex::new(Vec::new());
/// At most this many lines wait for [`init`]; later ones are dropped.
const MAX_PENDING: usize = 100;

/// Start logging to `dir/launcher.log` (the plugin does this at setup with the app's log folder). Only the first call
/// counts. A folder that can't be made is not an error: the lines are dropped. Lines logged before it are written
/// now, with their own times.
pub fn init(dir: &Path, version: &str) {
    let _ = std::fs::create_dir_all(dir);
    // under the pending lock, so a line logged meanwhile is either in `pending` or sees the sink
    let pending = {
        let mut pending = PENDING.lock().unwrap_or_else(|p| p.into_inner());
        let fresh = SINK
            .set(Sink {
                path: dir.join(FILE_NAME),
                version: version.to_string(),
                max: MAX_BYTES,
                lock: Mutex::new(()),
            })
            .is_ok();
        if fresh {
            std::mem::take(&mut *pending)
        } else {
            Vec::new()
        }
    };
    if let Some(sink) = SINK.get() {
        for (at, area, message) in pending {
            sink.write(at, &area, &message);
        }
    }
}

/// Whether this build writes the log file: release builds only (debug builds print on stderr).
pub fn file_enabled() -> bool {
    !cfg!(debug_assertions)
}

/// Start the log in the app's log folder before Tauri runs (so a start-up failure is written too), when
/// [`file_enabled`]. The same folder as Tauri's `app_log_dir`.
pub fn init_early(identifier: &str, version: &str) {
    if file_enabled() {
        if let Some(dir) = default_dir(identifier) {
            init(&dir, version);
        }
    }
}

/// Tauri's `app_log_dir` for `identifier`: `%LOCALAPPDATA%\\<id>\\logs` on Windows, `~/Library/Logs/<id>` on macOS,
/// `$XDG_DATA_HOME/<id>/logs` (or `~/.local/share/<id>/logs`) elsewhere.
pub fn default_dir(identifier: &str) -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        Some(env("LOCALAPPDATA")?.join(identifier).join("logs"))
    } else if cfg!(target_os = "macos") {
        Some(env("HOME")?.join("Library/Logs").join(identifier))
    } else {
        let data = env("XDG_DATA_HOME").or_else(|| Some(env("HOME")?.join(".local/share")))?;
        Some(data.join(identifier).join("logs"))
    }
}

impl Sink {
    fn write(&self, at: SystemTime, area: &str, message: &str) {
        let line = line(at, &self.version, area, message);
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let _ = append(&self.path, self.max, &line);
    }
}

/// The API's host, for the start line (the launcher core knows it; the plugin doesn't). Call before the app starts.
pub fn set_api_host(url: &str) {
    if let Some(host) = host_of(url) {
        let _ = API_HOST.set(host);
    }
}

/// The start line's message: identifier, launcher channel, API and CDN hosts (`none` when unknown).
pub fn start_message(identifier: &str, channel: &str, cdn: &str) -> String {
    format!(
        "start: identifier {identifier}, channel {channel}, api {}, cdn {}",
        API_HOST.get().map(String::as_str).unwrap_or("none"),
        host_of(cdn).as_deref().unwrap_or("none")
    )
}

/// Log one line under `area`, a short lowercase word for the part of the launcher it is about (`start`, `update`,
/// `channels`, `play`, ...; any word works). Redacted; never fails.
pub fn log(area: &str, message: &str) {
    let message = redact(message);
    if cfg!(debug_assertions) {
        eprintln!("ludix [{area}] {message}");
    }
    if let Some(sink) = SINK.get() {
        return sink.write(SystemTime::now(), area, &message);
    }
    if !file_enabled() {
        return;
    }
    let mut pending = PENDING.lock().unwrap_or_else(|p| p.into_inner());
    match SINK.get() {
        // `init` ran meanwhile
        Some(sink) => {
            drop(pending);
            sink.write(SystemTime::now(), area, &message);
        }
        None if pending.len() < MAX_PENDING => {
            pending.push((SystemTime::now(), area.to_string(), message))
        }
        None => {}
    }
}

/// `<time> <version> [<area>] <message>\n`, the message on one line.
fn line(now: SystemTime, version: &str, area: &str, message: &str) -> String {
    let one_line = message.replace(['\r', '\n'], " ");
    format!("{} {version} [{area}] {one_line}\n", utc(now))
}

/// Append `line` to `path`; first, when it would pass `max`, move the file to [`OLD_FILE_NAME`] next to it (replacing
/// it). A file that can't be moved (open elsewhere) just grows: logging goes on.
fn append(path: &Path, max: u64, line: &str) -> std::io::Result<()> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > 0 && size + line.len() as u64 > max {
        let old = path.with_file_name(OLD_FILE_NAME);
        let _ = std::fs::rename(path, &old);
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// RFC 3339 UTC to the second, `2026-12-20T09:41:05Z`.
fn utc(t: SystemTime) -> String {
    let secs = t
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 → (year, month, day) (Howard Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The host of an http(s) URL, without user info or port.
fn host_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    u.host_str().map(str::to_string)
}

/// Names whose values are never logged (matched case-insensitively, `_`/`-` ignored, as a whole word).
const SECRET_NAMES: [&str; 11] = [
    "ticket",
    "code",
    "invite",
    "credential",
    "credentials",
    "token",
    "secret",
    "password",
    "devicehash",
    "deviceid",
    "authorization",
];

/// A run of these this long is taken as a secret (a hash, key or token), whatever it is called.
const LONG_RUN: usize = 32;

/// What [`log`] writes instead of `message`:
/// - a URL's query string and fragment are dropped (`https://api/x?ticket=…` → `https://api/x?…`);
/// - the value after a secret name and `=`, `:` or `": "` is replaced by `…` (`code=AB12`, `"ticket": "…"`);
/// - `Bearer <token>` loses the token;
/// - any run of 32 or more letters, digits, `+=_-` (a hash, key or token) becomes `…` (`/` ends a run, so a
///   URL path keeps its project id).
pub fn redact(message: &str) -> String {
    let s = drop_queries(message);
    let s = mask_named(&s);
    mask_long_runs(&s)
}

fn drop_queries(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("://") {
        // the URL runs from "://" to the next whitespace, quote or closing bracket
        let end = rest[i..]
            .find(|c: char| c.is_whitespace() || "\"'<>)]}".contains(c))
            .map_or(rest.len(), |e| i + e);
        // a query or fragment inside this URL only (a '?' before it is ordinary text)
        match rest[i..end].find(['?', '#']).map(|q| i + q) {
            Some(q) => {
                out.push_str(&rest[..q]);
                out.push_str("?…");
            }
            None => out.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

fn mask_named(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        // a whole word starting here
        if is_word(chars[i]) && (i == 0 || !is_word(chars[i - 1])) {
            let mut j = i;
            while j < chars.len() && is_word(chars[j]) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            out.push_str(&word);
            let key: String = word
                .chars()
                .filter(|c| *c != '_' && *c != '-')
                .collect::<String>()
                .to_lowercase();
            if key == "bearer" {
                // "Bearer <token>"
                let mut k = j;
                while k < chars.len() && chars[k] == ' ' {
                    k += 1;
                }
                if k > j && k < chars.len() && !chars[k].is_whitespace() {
                    out.push(' ');
                    out.push('…');
                    while k < chars.len() && !chars[k].is_whitespace() {
                        k += 1;
                    }
                    j = k;
                }
            } else if SECRET_NAMES.contains(&key.as_str()) {
                // name, optional closing quote, spaces, '=' or ':', spaces, optional opening quote, value
                let mut k = j;
                if k < chars.len() && (chars[k] == '"' || chars[k] == '\'') {
                    k += 1;
                }
                while k < chars.len() && chars[k] == ' ' {
                    k += 1;
                }
                if k < chars.len() && (chars[k] == '=' || chars[k] == ':') {
                    k += 1;
                    while k < chars.len() && chars[k] == ' ' {
                        k += 1;
                    }
                    let quote = (k < chars.len() && (chars[k] == '"' || chars[k] == '\''))
                        .then(|| chars[k]);
                    let start = k + usize::from(quote.is_some());
                    let mut e = start;
                    while e < chars.len()
                        && match quote {
                            Some(q) => chars[e] != q,
                            None => !chars[e].is_whitespace() && !",;&)]}".contains(chars[e]),
                        }
                    {
                        e += 1;
                    }
                    // "Authorization: Bearer <token>": the scheme word and the token both go
                    let value: String = chars[start..e].iter().collect();
                    if quote.is_none()
                        && ["bearer", "basic"].contains(&value.to_lowercase().as_str())
                    {
                        while e < chars.len() && chars[e] == ' ' {
                            e += 1;
                        }
                        while e < chars.len() && !chars[e].is_whitespace() {
                            e += 1;
                        }
                    }
                    if e > start {
                        out.extend(&chars[j..start]);
                        out.push('…');
                        j = e;
                    }
                }
            }
            i = j;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn mask_long_runs(s: &str) -> String {
    // '/' is not part of a run, so each URL path segment is judged alone
    let run = |c: char| c.is_ascii_alphanumeric() || "+=_-".contains(c);
    let mut out = String::with_capacity(s.len());
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut String| {
        if cur.chars().count() >= LONG_RUN {
            out.push('…');
        } else {
            out.push_str(cur);
        }
        cur.clear();
    };
    for c in s.chars() {
        if run(c) {
            cur.push(c);
        } else {
            flush(&mut cur, &mut out);
            out.push(c);
        }
    }
    flush(&mut cur, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_line_has_time_version_area_and_one_line_message() {
        let t = UNIX_EPOCH + Duration::from_secs(1_797_759_665); // 2026-12-20T09:41:05Z
        assert_eq!(
            line(t, "1.4.2", "channels", "redeem: offline\nsecond"),
            "2026-12-20T09:41:05Z 1.4.2 [channels] redeem: offline second\n"
        );
        assert_eq!(utc(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            utc(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00Z"
        );
    }

    #[test]
    fn the_log_rotates_at_the_limit_keeping_one_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let old = dir.path().join(OLD_FILE_NAME);
        let line = "x".repeat(39) + "\n"; // 40 bytes
        for _ in 0..2 {
            append(&path, 100, &line).unwrap();
        }
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 80);
        assert!(!old.exists());
        append(&path, 100, &line).unwrap(); // 120 > 100: starts over
        assert_eq!(std::fs::read_to_string(&old).unwrap(), line.repeat(2));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), line);
        // the next rotation replaces the old file
        append(&path, 100, &"y".repeat(99)).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), line);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "y".repeat(99));
        // a single line over the limit still goes into an empty file
        let big = "z".repeat(150);
        std::fs::remove_file(&path).unwrap();
        append(&path, 100, &big).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), big);
    }

    #[test]
    fn a_log_that_cant_be_moved_aside_keeps_growing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // launcher.1.log is a folder with something in it: the rename fails
        std::fs::create_dir(dir.path().join(OLD_FILE_NAME)).unwrap();
        std::fs::write(dir.path().join(OLD_FILE_NAME).join("x"), "x").unwrap();
        append(&path, 10, "12345678\n").unwrap();
        append(&path, 10, "abcdefgh\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "12345678\nabcdefgh\n"
        );
    }

    #[test]
    fn the_log_folder_matches_tauris() {
        let dir = default_dir("gg.ludix.l.prj-1").unwrap();
        assert!(dir.ends_with(if cfg!(windows) {
            "gg.ludix.l.prj-1/logs"
        } else if cfg!(target_os = "macos") {
            "Library/Logs/gg.ludix.l.prj-1"
        } else {
            "gg.ludix.l.prj-1/logs"
        }));
        assert_eq!(file_enabled(), !cfg!(debug_assertions));
    }

    #[test]
    fn a_line_that_cant_be_written_is_dropped_without_an_error() {
        let dir = tempfile::tempdir().unwrap();
        // the "folder" is a file: nothing can be created inside it
        let blocker = dir.path().join("logs");
        std::fs::write(&blocker, "not a folder").unwrap();
        assert!(append(&blocker.join(FILE_NAME), MAX_BYTES, "a\n").is_err());
        // the public entry points never panic or return anything
        init(&blocker, "1.0.0");
        log("channels", "redeem: offline");
        log("channels", &"x".repeat(10_000));
        assert_eq!(std::fs::read_to_string(&blocker).unwrap(), "not a folder");
    }

    #[test]
    fn query_strings_never_reach_the_log() {
        assert_eq!(
            redact("error sending request for url (https://api.ludix.gg/play/v1/redeem?ticket=abc&x=1): timed out"),
            "error sending request for url (https://api.ludix.gg/play/v1/redeem?…): timed out"
        );
        assert_eq!(
            redact("what? see https://api/x?t=SECRET and https://b/y?t=2"),
            "what? see https://api/x?… and https://b/y?…"
        );
        assert_eq!(
            redact("ludix-prj-01://unlock?code=AB12#frag and https://cdn.x/p/a.json"),
            "ludix-prj-01://unlock?… and https://cdn.x/p/a.json"
        );
    }

    #[test]
    fn named_secrets_lose_their_values() {
        for (raw, want) in [
            ("redeem code=AB12-CD34 refused", "redeem code=… refused"),
            ("code: AB12CD", "code: …"),
            (
                r#"{"ticket": "t-123", "game": "main"}"#,
                r#"{"ticket": "…", "game": "main"}"#,
            ),
            (r#"{"deviceHash":"9f86d0"}"#, r#"{"deviceHash":"…"}"#),
            ("device_id=abc, next", "device_id=…, next"),
            ("credential = 'xyz'", "credential = '…'"),
            ("Authorization: Bearer eyJhbGciOi", "Authorization: …"),
            ("got Bearer eyJhbGciOi back", "got Bearer … back"),
            ("password=hunter2&user=a", "password=…&user=a"),
            ("Invite: ZX-99", "Invite: …"),
        ] {
            assert_eq!(redact(raw), want, "{raw}");
        }
    }

    #[test]
    fn hashes_and_tokens_are_masked_whatever_they_are_called() {
        let hash = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
        assert_eq!(
            redact(&format!("stored access for {hash} refused")),
            "stored access for … refused"
        );
        assert_eq!(redact("key c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2Vj"), "key …");
        // a CDN path keeps its project, channel and file
        let path = "p/prj-01j0abcdefghjkmnpqrstvwxyz/channels/live.json: 404 Not Found";
        assert_eq!(redact(path), path);
    }

    #[test]
    fn ordinary_lines_stay_readable() {
        for keep in [
            r#"game "main" channel "beta": Io: The folder D:\Games\Aurora is not writable"#,
            "start: identifier gg.ludix.l.prj-01j0abcdefghjkmnpqrstvwxyz, channel live, api api.ludix.gg, cdn cdn.ludix.gg",
            "registering the ludix-prj-01j0abc: link scheme: access denied",
            "game \"main\": public key: invalid length",
            "decode error at offset 42",
            "unlock link: not a code link",
        ] {
            assert_eq!(redact(keep), keep);
        }
    }

    #[test]
    fn the_start_line_names_hosts_only() {
        set_api_host("https://user:pw@api.ludix.gg:8443/play/v1?x=1");
        assert_eq!(
            start_message("gg.ludix.l.prj-1", "live", "https://cdn.ludix.gg/base"),
            "start: identifier gg.ludix.l.prj-1, channel live, api api.ludix.gg, cdn cdn.ludix.gg"
        );
        assert!(start_message("i", "live", "not a url").ends_with("cdn none"));
    }
}
