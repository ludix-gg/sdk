//! Writing launch-option values to their settings targets just before launch: a key in an INI or
//! JSON file inside the game's install dir, or a value under the game's `HKCU\Software\<key>`.
//!
//! Only the baked config names targets; page script can't. A file target never leaves the install
//! dir: the declared path follows the release-file rule (checked at build and again here), every
//! existing component is a plain folder (no symlink, junction or other reparse point), and the
//! file is replaced atomically (temp file in the same folder, then rename).

use crate::settings::{pointer_tokens, SettingValue, Target};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use tauri_plugin_ludix::ludix_core::paths::validate_file_path;

/// Largest target file the core reads.
pub const MAX_TARGET_FILE: u64 = 1 << 20;

/// One value to write.
#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    /// The option's label, for error messages.
    pub label: String,
    pub target: Target,
    pub value: SettingValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// The target or the file's contents can't be written as declared.
    Invalid(String),
    /// Reading or writing failed.
    Io(String),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Invalid(m) | WriteError::Io(m) => f.write_str(m),
        }
    }
}

fn invalid(m: impl Into<String>) -> WriteError {
    WriteError::Invalid(m.into())
}

fn io(e: std::io::Error) -> WriteError {
    WriteError::Io(e.to_string())
}

/// `text` with `key` in `[section]` set to `value`: [`ini_set_bytes`] on UTF-8 text.
pub fn ini_set(text: &str, section: &str, key: &str, value: &str) -> String {
    String::from_utf8(ini_set_bytes(text.as_bytes(), section, key, value))
        .expect("UTF-8 in, UTF-8 out")
}

/// `text` with `key` in `[section]` set to `value`. Works on bytes, so a file in any ASCII-based
/// code page (ANSI, UTF-8) keeps every byte it had; sections and keys match ASCII
/// case-insensitively and the first match changes. Keeps a UTF-8 BOM, each line's own CRLF or
/// LF end, comments and the key's spelling and spacing. A missing key goes after the last
/// non-blank line of its section, a missing section at the end of the file (`""`: the keys
/// before the first header); new lines end in CRLF if any line of the file does.
pub fn ini_set_bytes(text: &[u8], section: &str, key: &str, value: &str) -> Vec<u8> {
    const BOM: &[u8] = b"\xef\xbb\xbf";
    let (bom, body) = match text.strip_prefix(BOM) {
        Some(rest) => (BOM, rest),
        None => (&b""[..], text),
    };
    let nl: &[u8] = if body.windows(2).any(|w| w == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    // Each line with its own end (the last one may have none).
    let mut lines: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        match rest.iter().position(|&b| b == b'\n') {
            Some(i) => {
                let (line, cr) = match rest[..i].strip_suffix(b"\r") {
                    Some(l) => (l, true),
                    None => (&rest[..i], false),
                };
                let end: &[u8] = if cr { b"\r\n" } else { b"\n" };
                lines.push((line.to_vec(), end.to_vec()));
                rest = &rest[i + 1..];
            }
            None => {
                lines.push((rest.to_vec(), Vec::new()));
                rest = &[];
            }
        }
    }
    let header = |l: &[u8]| -> Option<Vec<u8>> {
        let t = l.trim_ascii();
        let inner = t.strip_prefix(b"[")?;
        let end = inner.iter().position(|&b| b == b']')?;
        Some(inner[..end].trim_ascii().to_vec())
    };
    let join = |lines: &[(Vec<u8>, Vec<u8>)]| -> Vec<u8> {
        let mut out = bom.to_vec();
        for (l, e) in lines {
            out.extend_from_slice(l);
            out.extend_from_slice(e);
        }
        out
    };
    let new_line = |s: String| (s.into_bytes(), nl.to_vec());
    // The section's line range: after its header (or from the start for ""), up to the next header.
    let start = if section.is_empty() {
        Some(0)
    } else {
        lines
            .iter()
            .position(|(l, _)| {
                header(l).is_some_and(|h| h.eq_ignore_ascii_case(section.as_bytes()))
            })
            .map(|i| i + 1)
    };
    if let Some(start) = start {
        let end = lines[start..]
            .iter()
            .position(|(l, _)| header(l).is_some())
            .map_or(lines.len(), |i| start + i);
        for (l, _) in &mut lines[start..end] {
            let t = l.trim_ascii_start();
            if t.starts_with(b";") || t.starts_with(b"#") {
                continue;
            }
            let Some(eq) = l.iter().position(|&b| b == b'=') else {
                continue;
            };
            if !l[..eq].trim_ascii().eq_ignore_ascii_case(key.as_bytes()) {
                continue;
            }
            let after = &l[eq + 1..];
            let pad = after.len() - after.trim_ascii_start().len();
            l.truncate(eq + 1 + pad);
            l.extend_from_slice(value.as_bytes());
            return join(&lines);
        }
        // Not there: after the section's last non-blank line.
        let at = (start..end)
            .rev()
            .find(|&i| !lines[i].0.trim_ascii().is_empty())
            .map_or(start, |i| i + 1);
        lines.insert(at, new_line(format!("{key}={value}")));
    } else {
        if lines
            .last()
            .is_some_and(|(l, _)| !l.trim_ascii().is_empty())
        {
            lines.push(new_line(String::new()));
        }
        lines.push(new_line(format!("[{section}]")));
        lines.push(new_line(format!("{key}={value}")));
    }
    // A last line without an end gets one now that lines may follow it.
    for (_, e) in &mut lines {
        if e.is_empty() {
            *e = nl.to_vec();
        }
    }
    join(&lines)
}

/// `root` with the member at `pointer` set to `value`, creating objects on the way. The root and
/// every member on the way must be objects.
pub fn json_set(mut root: Value, pointer: &str, value: Value) -> Result<Value, String> {
    let tokens = pointer_tokens(pointer).ok_or_else(|| format!("bad pointer {pointer:?}"))?;
    let (last, path) = tokens.split_last().expect("at least one token");
    let mut cur: &mut Map<String, Value> = root
        .as_object_mut()
        .ok_or("the file is not a JSON object")?;
    for t in path {
        let next = cur
            .entry(t.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        cur = next
            .as_object_mut()
            .ok_or_else(|| format!("{t:?} is not an object"))?;
    }
    cur.insert(last.clone(), value);
    Ok(root)
}

#[cfg(windows)]
fn is_link(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    m.file_type().is_symlink() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(m: &std::fs::Metadata) -> bool {
    m.file_type().is_symlink()
}

/// The absolute path of target file `rel` inside `install_dir`, creating missing folders. Refuses
/// a path that breaks the release-file rule, any symlink or reparse point on the way, a folder
/// where the file should be, and anything that resolves outside the install dir.
pub fn resolve_target_file(install_dir: &Path, rel: &str) -> Result<PathBuf, WriteError> {
    validate_file_path(rel).map_err(|e| invalid(format!("{rel:?}: {e:?}")))?;
    let root = std::fs::canonicalize(install_dir).map_err(io)?;
    let parts: Vec<&str> = rel.split('/').collect();
    let (leaf, dirs) = parts.split_last().expect("validated: not empty");
    let mut cur = root.clone();
    for d in dirs {
        cur.push(d);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if is_link(&m) => return Err(invalid(format!("{rel:?} goes through a link"))),
            Ok(m) if !m.is_dir() => return Err(invalid(format!("{rel:?}: {d:?} is not a folder"))),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&cur).map_err(io)?
            }
            Err(e) => return Err(io(e)),
        }
    }
    let parent = std::fs::canonicalize(&cur).map_err(io)?;
    if !parent.starts_with(&root) {
        return Err(invalid(format!("{rel:?} is outside the install folder")));
    }
    let file = parent.join(leaf);
    match std::fs::symlink_metadata(&file) {
        Ok(m) if is_link(&m) => Err(invalid(format!("{rel:?} is a link"))),
        Ok(m) if !m.is_file() => Err(invalid(format!("{rel:?} is not a file"))),
        Ok(m) if m.len() > MAX_TARGET_FILE => Err(invalid(format!(
            "{rel:?} is larger than {MAX_TARGET_FILE} bytes"
        ))),
        Ok(_) => Ok(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(file),
        Err(e) => Err(io(e)),
    }
}

/// Write `bytes` to `file` atomically: a new temp file in the same folder (created exclusively
/// under a fresh name, so nothing planted at that name, such as a link, is written through),
/// flushed, then renamed over `file`. The temp file is removed on any failure.
fn replace_file(file: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    use std::io::Write as _;
    let name = file.file_name().expect("a file").to_string_lossy();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let (tmp, mut f) = (0..16u32)
        .find_map(|n| {
            let tmp = file.with_file_name(format!(
                ".{name}.{}-{nanos}-{n}.ludix-tmp",
                std::process::id()
            ));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
            {
                Ok(f) => Some(Ok((tmp, f))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(io(e))),
            }
        })
        .unwrap_or_else(|| Err(invalid("could not create a temp file")))?;
    let written = f.write_all(bytes).and_then(|()| f.sync_all());
    drop(f);
    written
        .and_then(|()| std::fs::rename(&tmp, file))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
}

fn read_bytes(file: &Path) -> Result<Option<Vec<u8>>, WriteError> {
    match std::fs::read(file) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

/// Apply the writes of one file (all of the same kind as declared per write).
fn write_file(
    install_dir: &Path,
    rel: &str,
    writes: &[&Write],
) -> Result<(), (String, WriteError)> {
    let first = writes[0].label.clone();
    let file = resolve_target_file(install_dir, rel).map_err(|e| (first.clone(), e))?;
    let old = read_bytes(&file).map_err(|e| (first.clone(), e))?;
    let mut ini: Option<Vec<u8>> = None;
    let mut json: Option<Value> = None;
    for w in writes {
        let fail = |e: WriteError| (w.label.clone(), e);
        match &w.target {
            Target::Ini { section, key, .. } => {
                let text = w.value.text();
                if text.contains(['\r', '\n']) {
                    return Err(fail(invalid("an INI value can't contain a line break")));
                }
                let cur = ini
                    .take()
                    .unwrap_or_else(|| old.clone().unwrap_or_default());
                ini = Some(ini_set_bytes(&cur, section, key, &text));
            }
            Target::Json { pointer, .. } => {
                let cur = match json.take() {
                    Some(v) => v,
                    None => match &old {
                        Some(b) => {
                            let t = std::str::from_utf8(b)
                                .map_err(|_| fail(invalid(format!("{rel:?} is not UTF-8 text"))))?;
                            let t = t.trim_start_matches('\u{feff}');
                            if t.trim().is_empty() {
                                Value::Object(Map::new())
                            } else {
                                serde_json::from_str(t).map_err(|e| {
                                    fail(invalid(format!("{rel:?} is not JSON: {e}")))
                                })?
                            }
                        }
                        None => Value::Object(Map::new()),
                    },
                };
                let v = match &w.value {
                    SettingValue::Bool(b) => Value::Bool(*b),
                    SettingValue::Text(s) => Value::String(s.clone()),
                };
                json = Some(
                    json_set(cur, pointer, v)
                        .map_err(|e| fail(invalid(format!("{rel:?}: {e}"))))?,
                );
            }
            Target::Registry { .. } => unreachable!("grouped by file"),
        }
    }
    let text = match (ini, json) {
        (Some(t), None) => t,
        (None, Some(v)) => {
            let mut s = serde_json::to_string_pretty(&v).expect("a JSON value");
            s.push('\n');
            s.into_bytes()
        }
        _ => return Err((first, invalid("one file can't be both INI and JSON"))),
    };
    replace_file(&file, &text).map_err(|e| (first, e))
}

/// Write every value: files grouped by path (case-insensitive) in declaration order, then the
/// registry. Stops at the first failure and names the option.
pub fn write_targets(
    install_dir: &Path,
    registry_key: Option<&str>,
    writes: &[Write],
) -> Result<(), (String, WriteError)> {
    let mut files: Vec<(String, Vec<&Write>)> = Vec::new();
    for w in writes {
        if let Some(f) = w.target.file() {
            match files.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(f)) {
                Some((_, v)) => v.push(w),
                None => files.push((f.to_string(), vec![w])),
            }
        }
    }
    for (rel, ws) in &files {
        write_file(install_dir, rel, ws)?;
    }
    for w in writes {
        if let Target::Registry { name } = &w.target {
            let key = registry_key
                .ok_or_else(|| (w.label.clone(), invalid("the game has no registry key")))?;
            registry::set(key, name, &w.value).map_err(|e| (w.label.clone(), e))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
pub mod registry {
    //! `HKCU\Software\<key>` values, through the Win32 registry API. Opens only that key.
    use super::{invalid, WriteError};
    use crate::settings::{registry_key_issue, SettingValue};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn sub_key(key: &str) -> Result<Vec<u16>, WriteError> {
        if let Some(m) = registry_key_issue(key) {
            return Err(invalid(format!("registry key {key:?}: {m}")));
        }
        Ok(wide(&format!("Software\\{key}")))
    }

    /// Set value `name` under `HKCU\Software\<key>`, creating the key.
    pub fn set(key: &str, name: &str, value: &SettingValue) -> Result<(), WriteError> {
        let sub = sub_key(key)?;
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: valid NUL-terminated wide strings and out-pointer; the handle is closed below.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut h,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return Err(WriteError::Io(format!(
                "can't open the registry key (error {rc})"
            )));
        }
        let n = wide(name);
        let rc = match value {
            SettingValue::Bool(b) => {
                let d: u32 = u32::from(*b);
                // SAFETY: 4 bytes of a live u32.
                unsafe { RegSetValueExW(h, n.as_ptr(), 0, REG_DWORD, (&d as *const u32).cast(), 4) }
            }
            SettingValue::Text(s) => {
                let w = wide(s);
                // SAFETY: the buffer and its byte length, including the NUL.
                unsafe {
                    RegSetValueExW(
                        h,
                        n.as_ptr(),
                        0,
                        REG_SZ,
                        w.as_ptr().cast(),
                        (w.len() * 2) as u32,
                    )
                }
            }
        };
        // SAFETY: h was opened above.
        unsafe { RegCloseKey(h) };
        if rc != 0 {
            return Err(WriteError::Io(format!(
                "can't set the registry value (error {rc})"
            )));
        }
        Ok(())
    }

    /// Remove `HKCU\Software\<key>` and everything under it (tests).
    pub fn delete_tree(key: &str) -> Result<(), WriteError> {
        let sub = sub_key(key)?;
        // SAFETY: a valid NUL-terminated wide string.
        let rc = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, sub.as_ptr()) };
        if rc != 0 {
            return Err(WriteError::Io(format!(
                "can't delete the registry key (error {rc})"
            )));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
pub mod registry {
    //! Registry targets exist only on Windows.
    use super::WriteError;
    use crate::settings::SettingValue;

    pub fn set(_key: &str, _name: &str, _value: &SettingValue) -> Result<(), WriteError> {
        Err(WriteError::Invalid(
            "registry settings work on Windows only".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ini_replaces_first_key_keeps_crlf_bom_comments() {
        let old = "\u{feff}; top\r\n[Video]\r\nWindowed = 0\r\n# windowed=2\r\nwindowed=3\r\n[Audio]\r\nWindowed=9\r\n";
        let new = ini_set(old, "video", "WINDOWED", "1");
        assert_eq!(
            new,
            "\u{feff}; top\r\n[Video]\r\nWindowed = 1\r\n# windowed=2\r\nwindowed=3\r\n[Audio]\r\nWindowed=9\r\n"
        );
    }

    #[test]
    fn ini_appends_key_and_section() {
        let old = "[Video]\nA=1\n\n[Audio]\nB=2";
        assert_eq!(
            ini_set(old, "Video", "W", "x"),
            "[Video]\nA=1\nW=x\n\n[Audio]\nB=2\n"
        );
        assert_eq!(
            ini_set(old, "Net", "Host", "h"),
            "[Video]\nA=1\n\n[Audio]\nB=2\n\n[Net]\nHost=h\n"
        );
        assert_eq!(ini_set("x=1\n[S]\n", "", "y", "2"), "x=1\ny=2\n[S]\n");
        assert_eq!(ini_set("", "S", "k", "v"), "[S]\nk=v\n");
        assert_eq!(ini_set("", "", "k", "v"), "k=v\n");
    }

    #[test]
    fn json_creates_objects() {
        let v = json_set(json!({"keep": 1}), "/video/a~1b", json!(true)).unwrap();
        assert_eq!(v, json!({"keep": 1, "video": {"a/b": true}}));
    }

    #[test]
    fn json_refuses_array_root() {
        assert!(json_set(json!([1]), "/a", json!(1)).is_err());
    }

    #[test]
    fn json_refuses_string_on_path() {
        assert!(json_set(json!({"video": "x"}), "/video/w", json!(1)).is_err());
    }

    fn w(label: &str, target: Value, value: SettingValue) -> Write {
        Write {
            label: label.into(),
            target: serde_json::from_value(target).unwrap(),
            value,
        }
    }

    #[test]
    fn writes_files_and_creates_folders() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("s.json"), "[]").unwrap();
        let writes = [
            w(
                "A",
                json!({"kind":"ini","file":"cfg/game.ini","section":"S","key":"A"}),
                SettingValue::Text("HE".into()),
            ),
            w(
                "B",
                json!({"kind":"ini","file":"CFG/GAME.INI","section":"S","key":"B"}),
                SettingValue::Bool(true),
            ),
        ];
        write_targets(t.path(), None, &writes).unwrap();
        let text = std::fs::read_to_string(t.path().join("cfg/game.ini")).unwrap();
        assert_eq!(text, "[S]\nA=HE\nB=1\n");
        // A JSON file whose root isn't an object is left alone.
        let bad = [w(
            "J",
            json!({"kind":"json","file":"s.json","pointer":"/a"}),
            SettingValue::Bool(true),
        )];
        let (label, _) = write_targets(t.path(), None, &bad).unwrap_err();
        assert_eq!(label, "J");
        assert_eq!(
            std::fs::read_to_string(t.path().join("s.json")).unwrap(),
            "[]"
        );
        let good = [w(
            "J",
            json!({"kind":"json","file":"n.json","pointer":"/v/w"}),
            SettingValue::Bool(false),
        )];
        write_targets(t.path(), None, &good).unwrap();
        assert_eq!(
            std::fs::read_to_string(t.path().join("n.json")).unwrap(),
            "{\n  \"v\": {\n    \"w\": false\n  }\n}\n"
        );
    }

    #[test]
    fn ini_value_with_line_break_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let bad = [w(
            "N",
            json!({"kind":"ini","file":"a.ini","section":"","key":"k"}),
            SettingValue::Text("a\nb".into()),
        )];
        assert!(write_targets(t.path(), None, &bad).is_err());
        assert!(!t.path().join("a.ini").exists());
    }

    #[test]
    fn planted_temp_file_is_not_written_through() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim.txt");
        std::fs::write(&victim, "keep").unwrap();
        // A hard link at the old fixed temp name points outside the install dir.
        std::fs::hard_link(&victim, t.path().join(".game.ini.ludix-tmp")).unwrap();
        let writes = [w(
            "A",
            json!({"kind":"ini","file":"game.ini","section":"S","key":"A"}),
            SettingValue::Text("x".into()),
        )];
        write_targets(t.path(), None, &writes).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert_eq!(
            std::fs::read_to_string(t.path().join("game.ini")).unwrap(),
            "[S]\nA=x\n"
        );
        // No temp file of ours is left behind.
        let left: Vec<_> = std::fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("ludix-tmp") && n != ".game.ini.ludix-tmp")
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn ini_keeps_non_utf8_bytes_and_each_line_end() {
        let t = tempfile::tempdir().unwrap();
        // CP1255 bytes in a comment and a value, LF and CRLF lines mixed.
        let old: &[u8] = b"; \xf9\xec\xe5\xed\r\n[Game]\nName=\xe0\xe1\r\nLang=EN\n";
        std::fs::write(t.path().join("game.ini"), old).unwrap();
        let writes = [w(
            "L",
            json!({"kind":"ini","file":"game.ini","section":"game","key":"LANG"}),
            SettingValue::Text("HE".into()),
        )];
        write_targets(t.path(), None, &writes).unwrap();
        assert_eq!(
            std::fs::read(t.path().join("game.ini")).unwrap(),
            b"; \xf9\xec\xe5\xed\r\n[Game]\nName=\xe0\xe1\r\nLang=HE\n"
        );
    }

    #[test]
    fn json_error_names_the_file() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("s.json"), b"{\"a\": \"\xff\"}").unwrap();
        let bad = [w(
            "J",
            json!({"kind":"json","file":"s.json","pointer":"/a"}),
            SettingValue::Bool(true),
        )];
        let (_, e) = write_targets(t.path(), None, &bad).unwrap_err();
        assert!(e.to_string().contains("s.json"), "{e}");
    }

    #[test]
    fn target_refuses_reparse_point() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = t.path().join("cfg");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(outside.path(), &link).is_ok()
            || std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(outside.path())
                .output()
                .is_ok_and(|o| o.status.success());
        #[cfg(not(windows))]
        let made = std::os::unix::fs::symlink(outside.path(), &link).is_ok();
        assert!(made, "could not create a link for the test");
        let e = resolve_target_file(t.path(), "cfg/game.ini").unwrap_err();
        assert!(matches!(e, WriteError::Invalid(_)), "{e:?}");
        assert!(resolve_target_file(t.path(), "../x.ini").is_err());
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn registry_target_writes_under_declared_key() {
        let key = format!("LudixTest{}\\Game", std::process::id());
        let writes = [
            w(
                "A",
                json!({"kind":"registry","name":"Lang"}),
                SettingValue::Text("HE".into()),
            ),
            w(
                "B",
                json!({"kind":"registry","name":"Windowed"}),
                SettingValue::Bool(true),
            ),
        ];
        let r = write_targets(Path::new("."), Some(&key), &writes);
        let out = std::process::Command::new("reg")
            .args(["query", &format!("HKCU\\Software\\{key}")])
            .output()
            .unwrap();
        let _ = registry::delete_tree(key.split('\\').next().unwrap());
        r.unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("Lang") && text.contains("REG_SZ") && text.contains("HE"),
            "{text}"
        );
        assert!(
            text.contains("Windowed") && text.contains("REG_DWORD") && text.contains("0x1"),
            "{text}"
        );
    }
}
