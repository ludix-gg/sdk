//! The server-status badge's data: the core fetches the baked `values.statusUrl`, so the page needs
//! no network access (its CSP `connect-src` is IPC only) and the endpoint needs no CORS headers.

use serde::{Deserialize, Serialize};
use std::time::Duration;
use url::Url;

/// Per-request timeout (connect and body).
pub const TIMEOUT: Duration = Duration::from_secs(5);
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
    let net = |e: reqwest::Error| FetchError::Network(format!("server status: {e}"));
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .map_err(net)?;
    let mut res = client
        .get(url.clone())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(net)?
        .error_for_status()
        .map_err(net)?;
    let too_big = || FetchError::Network(format!("server status: response over {MAX_BYTES} bytes"));
    if res.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(net)? {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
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
