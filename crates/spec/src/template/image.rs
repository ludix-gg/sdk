//! Image and icon values: a file next to the config, judged by its bytes. Its name must still end in a picture or
//! video extension (any of them: a JPEG named .png is fine), because the build names its copy after that ending.

use super::issue::{Issue, Source};
use image::{ImageFormat, ImageReader};
use serde_json::Value;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

/// Largest image, in pixels (width × height), a value may be.
pub const MAX_PIXELS: u64 = 25_000_000;
/// Smallest icon edge.
pub const ICON_MIN_SIZE: u32 = 256;
/// Largest icon file.
pub const ICON_MAX_BYTES: u64 = 5 * 1024 * 1024;

fn sniff(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some("jpeg")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// The major brands (bytes 8..12 after `ftyp`) of an mp4. AVIF, HEIC, QuickTime and 3GP share `ftyp` but not these.
const MP4_BRANDS: [&[u8; 4]; 12] = [
    b"isom", b"iso2", b"iso3", b"iso4", b"iso5", b"iso6", b"mp41", b"mp42", b"avc1", b"M4V ",
    b"dash", b"mmp4",
];

/// [`sniff`], plus the videos a `media` value may be: mp4 (`ftyp` at byte 4 with an mp4 major brand) and webm (the
/// EBML header).
fn sniff_media(head: &[u8]) -> Option<&'static str> {
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        let brand = head.get(8..12)?;
        MP4_BRANDS.iter().any(|b| &b[..] == brand).then_some("mp4")
    } else if head.starts_with(b"\x1a\x45\xdf\xa3") {
        Some("webm")
    } else {
        sniff(head)
    }
}

/// The name endings a picture or video value may have. The build names its copy of a file after the file's own
/// ending, so a file whose name ends in something else (`.js`, `.css`) would be read as code by the launcher's build,
/// whatever its first bytes say.
const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "mp4", "m4v", "webm"];

fn format_of(name: &str) -> ImageFormat {
    match name {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        _ => ImageFormat::WebP,
    }
}

/// `rel` joined onto `root` with `.` and `..` applied, or `None` when it climbs above `root`.
fn join_inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    let mut depth = 0usize;
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => {
                out.push(p);
                depth += 1;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if depth == 0 {
                    return None;
                }
                out.pop();
                depth -= 1;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// Check one `image`/`icon`/`media` value at `path`; the file's absolute path when it is usable. A `media` video is
/// judged by its signature and size only; a `media` picture by every picture rule.
pub(crate) fn check_image(
    out: &mut Vec<Issue>,
    path: &str,
    opt: &Value,
    rel: &Value,
    dir: &Path,
) -> Option<PathBuf> {
    let mut issue = |m: String| out.push(Issue::new(Source::Config, path, m));
    let is_icon = opt["type"] == "icon";
    let is_media = opt["type"] == "media";
    let Some(rel) = rel.as_str().filter(|r| !r.is_empty()) else {
        issue("must be a file path relative to the config file".into());
        return None;
    };
    let b = rel.as_bytes();
    if Path::new(rel).is_absolute()
        || rel.starts_with(['/', '\\'])
        || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
    {
        issue("path must be relative to the config file".into());
        return None;
    }
    if rel.contains('\0') {
        issue("not a usable file path (NUL character)".into());
        return None;
    }
    let root = match dunce_canonical(dir) {
        Ok(r) => r,
        Err(e) => {
            issue(format!("not a usable file path ({})", e.kind()));
            return None;
        }
    };
    // Lexically first (a missing file still gets "outside"), then again after symlinks resolve.
    let Some(joined) = join_inside(&root, rel) else {
        issue("path must stay inside the config file's folder".into());
        return None;
    };
    if !joined.is_file() {
        issue(format!("file not found: {rel}"));
        return None;
    }
    let full = match dunce_canonical(&joined) {
        Ok(f) if f.starts_with(&root) => f,
        Ok(_) => {
            issue("path must stay inside the config file's folder".into());
            return None;
        }
        Err(e) => {
            issue(format!("not a usable file path ({})", e.kind()));
            return None;
        }
    };
    let size = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
    let max_bytes = if is_icon {
        ICON_MAX_BYTES
    } else {
        opt["maxBytes"].as_u64().unwrap_or(0)
    };
    if size > max_bytes {
        issue(format!(
            "file is {size} bytes, over the limit of {max_bytes} bytes"
        ));
        return None;
    }
    let mut head = [0u8; 16];
    let n = std::fs::File::open(&full)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let allowed: Vec<&str> = if is_icon {
        vec!["png"]
    } else {
        opt["formats"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    };
    let sniffed = if is_media {
        sniff_media(&head[..n])
    } else {
        sniff(&head[..n])
    };
    let Some(fmt) = sniffed else {
        let what = if is_media {
            "not a supported picture or video"
        } else {
            "not a PNG, JPEG or WebP image"
        };
        issue(format!("{what} (accepted: {})", allowed.join(", ")));
        return None;
    };
    let video = matches!(fmt, "mp4" | "webm");
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !EXTENSIONS.contains(&ext.as_str()) {
        issue(format!(
            "the file name must end in .{} (it ends in {})",
            EXTENSIONS.join(", ."),
            if ext.is_empty() {
                "nothing".to_string()
            } else {
                format!(".{ext}")
            }
        ));
        return None;
    }
    if !allowed.contains(&fmt) {
        let kind = if video { "video" } else { "image" };
        issue(format!(
            "is a {fmt} {kind}; accepted: {}",
            allowed.join(", ")
        ));
        return None;
    }
    if video {
        return Some(full);
    }
    let reader = || {
        std::fs::File::open(&full)
            .map(|f| ImageReader::with_format(BufReader::new(f), format_of(fmt)))
    };
    // The header first: a pixel bomb is refused before anything is decoded.
    let (width, height) = match reader()
        .map_err(image::ImageError::IoError)
        .and_then(|r| r.into_dimensions())
    {
        Ok(d) => d,
        Err(e) => {
            issue(format!("image cannot be read ({e})"));
            return None;
        }
    };
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        issue(format!(
            "{width}x{height} is over the pixel limit of {MAX_PIXELS} pixels"
        ));
        return None;
    }
    // Then a full decode, so a corrupt or truncated file is caught here rather than at build time.
    if let Err(e) = reader()
        .map_err(image::ImageError::IoError)
        .and_then(|r| r.decode())
    {
        issue(format!("image cannot be read ({e})"));
        return None;
    }
    if is_icon {
        if width != height {
            issue(format!("icon must be square, got {width}x{height}"));
            return None;
        }
        if width < ICON_MIN_SIZE {
            issue(format!(
                "icon must be at least {ICON_MIN_SIZE}x{ICON_MIN_SIZE}, got {width}x{height}"
            ));
            return None;
        }
        return Some(full);
    }
    let mut ok = true;
    for (key, value, min, word) in [
        ("minWidth", width, true, "narrower"),
        ("minHeight", height, true, "shorter"),
        ("maxWidth", width, false, "wider"),
        ("maxHeight", height, false, "taller"),
    ] {
        if let Some(limit) = opt.get(key).and_then(Value::as_u64) {
            let value = u64::from(value);
            if (min && value < limit) || (!min && value > limit) {
                issue(format!(
                    "image is {word} than {key} {limit} ({width}x{height})"
                ));
                ok = false;
            }
        }
    }
    ok.then_some(full)
}

/// `canonicalize` without Windows' `\\?\` prefix, so paths compare and print the same as the caller's.
fn dunce_canonical(p: &Path) -> std::io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    #[cfg(windows)]
    {
        if let Some(s) = c.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
            if !s.starts_with("UNC\\") {
                return Ok(PathBuf::from(s));
            }
        }
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_by_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(sniff(b"\xff\xd8\xff\xe0"), Some("jpeg"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff(b"GIF89a"), None);
        assert_eq!(sniff(b"RIFF"), None);
        assert_eq!(sniff(b"\0\0\0\x18ftypisom"), None);
        assert_eq!(sniff_media(b"\0\0\0\x18ftypisom"), Some("mp4"));
        assert_eq!(sniff_media(b"\x1a\x45\xdf\xa3\x9f"), Some("webm"));
        assert_eq!(sniff_media(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(sniff_media(b"\0\0\0\x18ftu"), None);
        assert_eq!(sniff_media(b"\0\0\0\x1cftypmp42\0\0\0\0"), Some("mp4"));
        assert_eq!(sniff_media(b"\0\0\0\x1cftypavif\0\0\0\0mif1"), None);
        assert_eq!(sniff_media(b"\0\0\0\x1cftypheic\0\0\0\0mif1"), None);
        assert_eq!(sniff_media(b"\0\0\0\x1cftypqt  "), None);
        assert_eq!(sniff_media(b"\0\0\0\x1cftyp"), None);
    }

    #[test]
    fn join_stays_inside() {
        let root = Path::new("/r");
        assert_eq!(
            join_inside(root, "a/./b.png"),
            Some(PathBuf::from("/r/a/b.png"))
        );
        assert_eq!(
            join_inside(root, "a/../b.png"),
            Some(PathBuf::from("/r/b.png"))
        );
        assert_eq!(join_inside(root, "../b.png"), None);
        assert_eq!(join_inside(root, "a/../../b.png"), None);
    }
}
