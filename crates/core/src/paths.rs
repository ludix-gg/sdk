//! Path rules shared with the server (see `spec/vectors/paths.json`).

use std::fmt;

use unicode_normalization::UnicodeNormalization;

use crate::system::{WINDOWS, WINDOWS_X86};

/// A path that violates the protocol path rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub path: String,
    pub reason: String,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid path {:?}: {}", self.path, self.reason)
    }
}

impl std::error::Error for PathError {}

const MAX_BYTES: usize = 240;
const RESERVED_PREFIX: &str = ".ludix";

/// Case-insensitive comparison key for paths.
pub fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// The comparison key for names in one system's list: two paths with the same key can't both be in it. Windows lists
/// use [`fold`], as they always have. A Mac also treats two encodings of the same accent as one name, so Mac and Linux
/// lists compare without that difference.
pub fn name_key(system: Option<&str>, path: &str) -> String {
    match system {
        None | Some(WINDOWS | WINDOWS_X86) => fold(path),
        Some(_) if path.is_ascii() => path.to_ascii_lowercase(),
        Some(_) => fold(&path.nfd().collect::<String>()).nfd().collect(),
    }
}

fn err(path: &str, reason: &str) -> PathError {
    PathError {
        path: path.to_string(),
        reason: reason.to_string(),
    }
}

fn is_reserved_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or("").to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        s => {
            s.len() == 4
                && (s.starts_with("COM") || s.starts_with("LPT"))
                && matches!(s.as_bytes()[3], b'1'..=b'9')
        }
    }
}

/// Validate a path with no trailing slash handling; `orig` is used in errors.
fn validate_core(p: &str, orig: &str) -> Result<(), PathError> {
    if p.is_empty() {
        return Err(err(orig, "empty path"));
    }
    if p.len() > MAX_BYTES {
        return Err(err(orig, "longer than 240 bytes"));
    }
    if p.starts_with('/') {
        return Err(err(orig, "leading slash"));
    }
    if p.chars()
        .any(|c| c == '\\' || c == ':' || (c as u32) < 0x20 || c as u32 == 0x7F)
    {
        return Err(err(orig, "forbidden character"));
    }
    for seg in p.split('/') {
        if seg.is_empty() {
            return Err(err(orig, "empty segment"));
        }
        if seg == "." || seg == ".." {
            return Err(err(orig, "dot segment"));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(err(orig, "segment ends in space or dot"));
        }
        if is_reserved_name(seg) {
            return Err(err(orig, "reserved Windows name"));
        }
    }
    let f = fold(p);
    if f == RESERVED_PREFIX || f.starts_with(".ludix/") {
        return Err(err(orig, "reserved prefix .ludix/"));
    }
    Ok(())
}

/// Validate a `files[].path` (no trailing slash allowed).
pub fn validate_file_path(p: &str) -> Result<(), PathError> {
    validate_core(p, p)
}

/// Validate a `remove[]` entry; a single trailing `/` denotes a directory.
pub fn validate_remove_path(p: &str) -> Result<(), PathError> {
    validate_core(p.strip_suffix('/').unwrap_or(p), p)
}
