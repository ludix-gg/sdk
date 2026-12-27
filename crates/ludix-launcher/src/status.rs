//! The server-status badge's data: the core fetches the baked `values.statusUrl` (or a game's own), so the page needs
//! no network access (its CSP `connect-src` is IPC only) and the endpoint needs no CORS headers.

use serde::{Deserialize, Serialize};
use url::Url;

/// Per-request timeout (connect and body).
pub const TIMEOUT: std::time::Duration = crate::fetch::TIMEOUT;
/// Largest response body read; a bigger one is refused.
pub const MAX_BYTES: usize = 64 * 1024;

/// What the endpoint returns: `{"online": true, "players": 42}`; `players` is optional.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStatus {
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<u64>,
}

/// Parse a status body. Extra fields are ignored; `players` must be a non-negative integer.
pub fn parse(body: &[u8]) -> Result<ServerStatus, String> {
    serde_json::from_slice(body)
        .map_err(|e| format!("the status endpoint returned an unexpected body: {e}"))
}

/// Why a fetch failed.
#[derive(Debug)]
pub enum FetchError {
    /// Unreachable, timed out, an HTTP error status, or a body over [`MAX_BYTES`].
    Network(String),
    /// The body is not the status JSON.
    Invalid(String),
}

/// GET `url` and parse the status, within [`TIMEOUT`] and [`MAX_BYTES`].
pub async fn fetch(url: &Url) -> Result<ServerStatus, FetchError> {
    let body = crate::fetch::get_capped(url, MAX_BYTES, "server status")
        .await
        .map_err(|e| match e {
            // The status endpoint has no "not published yet" state: a 404 (or 403) is an HTTP error.
            crate::fetch::FetchError::NotFound => {
                FetchError::Network("server status: not found (HTTP 404/403)".into())
            }
            crate::fetch::FetchError::Network(m) => FetchError::Network(m),
        })?;
    parse(&body).map_err(FetchError::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_status_shape() {
        assert_eq!(
            parse(br#"{"online":true,"players":42,"extra":"x"}"#).unwrap(),
            ServerStatus {
                online: true,
                players: Some(42)
            }
        );
        assert_eq!(
            parse(br#"{"online":false}"#).unwrap(),
            ServerStatus {
                online: false,
                players: None
            }
        );
        for bad in [
            &br#"{"online":"yes"}"#[..],
            br#"{"online":true,"players":-3}"#,
            br#"{"online":true,"players":1.5}"#,
            br#"{"players":3}"#,
            b"<html>",
        ] {
            assert!(parse(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn serialises_without_absent_players() {
        let s = ServerStatus {
            online: true,
            players: None,
        };
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"online":true}"#);
    }
}
