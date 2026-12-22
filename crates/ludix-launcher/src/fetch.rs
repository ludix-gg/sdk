//! The core's bounded GET: a timeout, a body cap and a split between "not there" and "unreachable".
//! Used for the server status and the launcher's news and welcome files.

use std::time::Duration;
use url::Url;

/// Per-request timeout (connect and body).
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// Why a fetch failed.
#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    /// HTTP 404, or 403: the file does not exist (for example, nothing published yet). A public
    /// bucket without ListBucket answers 403 for a missing key on S3-compatible stores.
    NotFound,
    /// Unreachable, timed out, any other HTTP error status, or a body over the cap. The message
    /// starts with what was being fetched.
    Network(String),
}

/// GET `url` (asking for JSON) within [`TIMEOUT`], reading at most `max` bytes. `what` names the
/// resource in error messages ("server status", "news").
pub async fn get_capped(url: &Url, max: usize, what: &str) -> Result<Vec<u8>, FetchError> {
    get_capped_within(url, max, what, TIMEOUT).await
}

/// [`get_capped`] with its own timeout.
pub async fn get_capped_within(
    url: &Url,
    max: usize,
    what: &str,
    timeout: Duration,
) -> Result<Vec<u8>, FetchError> {
    let net = |e: reqwest::Error| FetchError::Network(format!("{what}: {e}"));
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(net)?;
    let res = client
        .get(url.clone())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(net)?;
    if matches!(
        res.status(),
        reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::FORBIDDEN
    ) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serve one connection with `response` verbatim; returns the URL.
    fn serve(response: Vec<u8>) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/f.json", listener.local_addr().unwrap())).unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(&response);
        });
        url
    }

    fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut r = format!("HTTP/1.1 {status}\r\n{headers}Connection: close\r\n\r\n").into_bytes();
        r.extend_from_slice(body);
        r
    }

    fn get(response: Vec<u8>, max: usize) -> Result<Vec<u8>, FetchError> {
        let url = serve(response);
        tauri::async_runtime::block_on(get_capped(&url, max, "test"))
    }

    #[test]
    fn missing_file_is_not_found() {
        for status in ["404 Not Found", "403 Forbidden"] {
            assert_eq!(
                get(http(status, "Content-Length: 0\r\n", b""), 10),
                Err(FetchError::NotFound)
            );
        }
    }

    #[test]
    fn other_http_errors_are_network() {
        let r = get(
            http("500 Internal Server Error", "Content-Length: 0\r\n", b""),
            10,
        );
        assert!(matches!(r, Err(FetchError::Network(_))), "{r:?}");
    }

    #[test]
    fn body_over_the_cap_is_refused() {
        let body = [b'x'; 20];
        let with_len = http("200 OK", "Content-Length: 20\r\n", &body);
        assert!(matches!(get(with_len, 10), Err(FetchError::Network(_))));
        let mut chunked =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..2 {
            chunked.extend_from_slice(b"a\r\nxxxxxxxxxx\r\n");
        }
        chunked.extend_from_slice(b"0\r\n\r\n");
        assert!(matches!(get(chunked, 10), Err(FetchError::Network(_))));
    }

    #[test]
    fn body_under_the_cap_is_returned() {
        let r = get(http("200 OK", "Content-Length: 5\r\n", b"hello"), 10);
        assert_eq!(r, Ok(b"hello".to_vec()));
    }
}
