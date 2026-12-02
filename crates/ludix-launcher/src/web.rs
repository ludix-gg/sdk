//! Which URLs the page may open in the system browser. Pure: no Tauri APIs.

use url::Url;

/// `text` parsed as a URL, if it is `http` or `https`. Everything else (`file:`, `javascript:`,
/// `ms-settings:`, custom app schemes, relative or malformed URLs) is refused, so page script
/// can't use `open_url` to start local programs or protocol handlers.
pub fn web_url(text: &str) -> Result<Url, String> {
    let url = Url::parse(text.trim()).map_err(|e| format!("invalid URL {text:?}: {e}"))?;
    match url.scheme() {
        "http" | "https" if url.host_str().is_some_and(|h| !h.is_empty()) => Ok(url),
        "http" | "https" => Err(format!("URL {text:?} has no host")),
        other => Err(format!(
            "only http and https URLs may be opened, not {other:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_https() {
        assert_eq!(
            web_url("https://discord.gg/abc").unwrap().as_str(),
            "https://discord.gg/abc"
        );
        assert_eq!(
            web_url(" http://example.com/x?y=1 ").unwrap().host_str(),
            Some("example.com")
        );
    }

    #[test]
    fn rejects_other_schemes() {
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "ftp://example.com/",
            "steam://run/1",
            "/relative/path",
            "not a url",
            "",
        ] {
            assert!(web_url(bad).is_err(), "{bad:?} must be rejected");
        }
    }
}
