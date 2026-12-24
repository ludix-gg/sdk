//! The product name: the server name made safe as a Windows file name (the installer and exe are named after it) and
//! as text in the generated installer script, where `$`, `%`, `{`, `}` and backticks would be read as variables.

use regex::Regex;
use std::sync::LazyLock;

static FORBIDDEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[<>:"/\\|?*\x00-\x1f\x7f$%{}`]"#).unwrap());

/// Remove what Windows forbids in a file name and what the installer script would expand (`$`, `%`, `{`, `}`,
/// backticks), then trailing dots and spaces. May return `""`. The window title keeps the name as typed.
pub fn sanitise_product_name(name: &str) -> String {
    let cleaned = FORBIDDEN.replace_all(name, "");
    cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim()
        .to_string()
}

/// A Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`), with or without an extension.
pub fn is_reserved_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}
