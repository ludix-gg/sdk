//! The core's bounded GET: a timeout, a body cap and a split between "not there" and "unreachable".
//! Used for the server status and the launcher's news and welcome files.

use std::time::Duration;
use url::Url;

/// Per-request timeout (connect and body).
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// Why a fetch failed.
#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    /// HTTP 404: the file does not exist (for example, nothing published yet).
    NotFound,
    /// Unreachable, timed out, any other HTTP error status, or a body over the cap. The message
    /// starts with what was being fetched.
    Network(String),
}

/// GET `url` (asking for JSON) within [`TIMEOUT`], reading at most `max` bytes. `what` names the
/// resource in error messages ("server status", "news").
pub async fn get_capped(url: &Url, max: usize, what: &str) -> Result<Vec<u8>, FetchError> {
    let net = |e: reqwest::Error| FetchError::Network(format!("{what}: {e}"));
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .map_err(net)?;
    let res = client
        .get(url.clone())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(net)?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(FetchError::NotFound);
    }
    let mut res = res.error_for_status().map_err(net)?;
    let too_big = || FetchError::Network(format!("{what}: response over {max} bytes"));
    if res.content_length().is_some_and(|n| n > max as u64) {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(net)? {
        if body.len() + chunk.len() > max {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
