//! Fetchers for the public static layout (spec 5.1). Paths are relative, e.g.
//! `p/{project_id}/channels/{channel}.json`.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use reqwest::{StatusCode, Url};

use crate::CoreError;

#[async_trait]
pub trait Fetcher: Send + Sync {
    /// Returns the object at `rel`; a missing object gives `CoreError::NotFound(rel)`.
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError>;

    /// Called once by `sync` after planning, with the blob rels (`p/{project}/blobs/{sha}`) it is about to
    /// download, so a fetcher can resolve them in bulk (the private-channel fetcher asks the server for
    /// download URLs, 500 at a time). The default does nothing.
    async fn prepare(&self, rels: &[String]) -> Result<(), CoreError> {
        let _ = rels;
        Ok(())
    }

    /// [`Fetcher::get`] for a blob `sync` knows the size of (stored bytes). HTTP fetchers fetch blobs over
    /// [`LARGE_BLOB`] on connections of their own, so large files don't hold the connections small ones reuse. The
    /// default is `get`.
    async fn get_blob(&self, rel: &str, size: u64) -> Result<Bytes, CoreError> {
        let _ = size;
        self.get(rel).await
    }
}

/// Blobs larger than this (1 MiB) are "large": `sync` holds them to its byte budget, and HTTP fetchers fetch them on
/// connections of their own, apart from the small ones'.
pub const LARGE_BLOB: u64 = 1024 * 1024;

/// The two HTTP clients a fetcher uses, both HTTP/1.1 with keep-alive: `shared` for small blobs, `bulk` for large
/// ones, so a few large downloads never hold the connections the many small ones reuse. Not HTTP/2: a proxy or
/// antivirus that breaks it would stall every small download at once, and there is no fallback to HTTP/1.1 yet.
/// reqwest keeps every idle connection per host (no cap) for 90 s, so the 32 parallel downloads reuse their
/// connections: the timing test's 4,000 small files take 32 connections at concurrency 32.
pub(crate) fn clients(
    builder: impl Fn() -> reqwest::ClientBuilder,
) -> (reqwest::Client, reqwest::Client) {
    // Building only fails if the TLS backend cannot initialise, where `Client::new()` would panic as well.
    let shared = builder()
        .http1_only()
        .build()
        .expect("initialise HTTP client");
    let bulk = builder()
        .http1_only()
        .build()
        .expect("initialise HTTP client");
    (shared, bulk)
}

/// How long to wait before retry `attempt` (0-based): exponential from [`BASE_DELAY`], with up to half again of
/// random jitter, so many parallel downloads that failed together don't retry together.
pub(crate) fn backoff(attempt: u32) -> Duration {
    let base = BASE_DELAY * 2u32.pow(attempt);
    let mut r = [0u8; 2];
    let jitter = match getrandom::fill(&mut r) {
        Ok(()) => u16::from_le_bytes(r) as u32,
        Err(_) => 0,
    };
    base + base / 2 * jitter / u16::MAX as u32
}

/// Rejects anything but plain `/`-separated relative segments.
/// An optional `?r=<hex>` cache-busting query is allowed (and ignored by `DirFetcher`).
pub(crate) fn check_rel(rel: &str) -> Result<(), CoreError> {
    let (rel, query) = match rel.split_once('?') {
        Some((r, q)) => (r, Some(q)),
        None => (rel, None),
    };
    let query_ok = query.is_none_or(|q| {
        q.strip_prefix("r=").is_some_and(|h| {
            !h.is_empty() && h.len() <= 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
        })
    });
    let ok = query_ok
        && !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains(['\\', ':', '?', '#', '%'])
        && rel
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..");
    if ok {
        Ok(())
    } else {
        Err(CoreError::Invalid(format!("bad fetch path: {rel:?}")))
    }
}

pub(crate) const RETRIES: u32 = 3;
pub(crate) const BASE_DELAY: Duration = Duration::from_millis(250);
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Fetches `{base}/{rel}` over HTTPS (rustls), retrying transient failures
/// (network errors, 5xx, 429) 3 times with exponential backoff.
pub struct HttpFetcher {
    client: reqwest::Client,
    bulk: reqwest::Client,
    base: Url,
}

impl HttpFetcher {
    pub fn new(base: Url) -> HttpFetcher {
        let mut base = base;
        if !base.path().ends_with('/') {
            let p = format!("{}/", base.path());
            base.set_path(&p);
        }
        // Read timeout is per read (idle), not total, so large blobs still work.
        let (client, bulk) = clients(|| {
            reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
        });
        HttpFetcher { client, bulk, base }
    }

    async fn attempt(
        &self,
        client: &reqwest::Client,
        url: &Url,
        rel: &str,
    ) -> Result<Bytes, (CoreError, bool)> {
        let resp = client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| (CoreError::Http(format!("{rel}: {e}")), true))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Err((CoreError::NotFound(rel.to_string()), false));
        }
        if !status.is_success() {
            let retry = status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS;
            return Err((CoreError::Http(format!("{rel}: HTTP {status}")), retry));
        }
        resp.bytes()
            .await
            .map_err(|e| (CoreError::Http(format!("{rel}: {e}")), true))
    }
}

impl HttpFetcher {
    async fn get_with(&self, client: &reqwest::Client, rel: &str) -> Result<Bytes, CoreError> {
        check_rel(rel)?;
        let url = self
            .base
            .join(rel)
            .map_err(|e| CoreError::Invalid(format!("url for {rel:?}: {e}")))?;
        let mut attempt = 0;
        loop {
            match self.attempt(client, &url, rel).await {
                Ok(b) => return Ok(b),
                Err((e, retry)) if !retry || attempt >= RETRIES => return Err(e),
                Err(_) => {
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
            }
        }
    }
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        self.get_with(&self.client, rel).await
    }

    async fn get_blob(&self, rel: &str, size: u64) -> Result<Bytes, CoreError> {
        let client = if size > LARGE_BLOB {
            &self.bulk
        } else {
            &self.client
        };
        self.get_with(client, rel).await
    }
}

/// Reads the layout from a local directory (tests, offline mirrors).
pub struct DirFetcher {
    root: PathBuf,
}

impl DirFetcher {
    pub fn new(root: PathBuf) -> DirFetcher {
        DirFetcher { root }
    }
}

#[async_trait]
impl Fetcher for DirFetcher {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        check_rel(rel)?;
        let path = rel.split('?').next().unwrap_or(rel);
        let path = path.split('/').fold(self.root.clone(), |p, s| p.join(s));
        match tokio::fs::read(&path).await {
            Ok(b) => Ok(Bytes::from(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(CoreError::NotFound(rel.to_string()))
            }
            Err(e) => Err(e.into()),
        }
    }
}
