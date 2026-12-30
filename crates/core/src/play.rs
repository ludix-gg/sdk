//! Fetcher for private channels: reads the channel through the server's `/play/v1` player API
//! instead of the public CDN.
//!
//! - Pointers, manifests (and their `.sig`) and notes come from `{api}/play/v1/{rel}`, with the device
//!   credential.
//! - Blobs come from the download URLs `POST .../channels/{ch}/urls` returns. Those URLs may be on any
//!   host (the vault store, or the public CDN for public blobs) and are fetched with no credential
//!   headers at all.
//! - `Authorization` / `X-Ludix-Device` go to the API host only; the API client never follows
//!   redirects, so they cannot be carried to another host.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use reqwest::{StatusCode, Url};
use serde::Deserialize;

use crate::fetch::{
    backoff, check_rel, clients, Fetcher, CONNECT_TIMEOUT, LARGE_BLOB, READ_TIMEOUT, RETRIES,
};
use crate::CoreError;

/// The server accepts at most this many blobs per `/urls` call.
const URLS_BATCH: usize = 500;
/// A URL counts as expired this long before the server's `expires_in` runs out.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

enum Auth {
    /// A device credential (`ldd_...`) and the hash of this computer for the project.
    Device {
        credential: String,
        device_hash: String,
    },
    /// A project API token (ldx); no device header.
    Token(String),
}

#[derive(Default)]
struct Cache {
    /// From the last manifest rel fetched; `/urls` needs it.
    release_id: Option<String>,
    /// sha256 -> its download URL and the release it was asked for.
    urls: HashMap<String, Entry>,
}

struct Entry {
    url: Url,
    /// When to stop trusting the URL (a little before the server's `expires_in`).
    expires: Instant,
    /// The release this blob was prepared for; refreshes ask for the same one.
    release_id: String,
    /// Already downloaded: not worth refreshing in a batch.
    fetched: bool,
}

/// What a blob fetch did.
enum BlobTry {
    Done(Bytes),
    /// 403: the URL is no longer honoured.
    Forbidden,
}

#[derive(Deserialize)]
struct UrlsResponse {
    urls: HashMap<String, String>,
    expires_in: u64,
}

/// A parsed fetch path.
enum Rel<'a> {
    /// Channel pointer, release manifest or notes, with or without `.sig`: forwarded to the API.
    Api {
        release_manifest: Option<&'a str>,
    },
    Blob(&'a str),
}

pub struct PlayFetcher {
    api: Url,
    auth: Auth,
    project: Option<(String, String)>,
    api_client: reqwest::Client,
    blob_client: reqwest::Client,
    /// Large blobs: HTTP/1.1, a connection each ([`crate::fetch::LARGE_BLOB`]).
    blob_bulk: reqwest::Client,
    cache: Mutex<Cache>,
    /// Only one URL refresh runs at a time; the others then find fresh URLs in the cache.
    refresh_lock: tokio::sync::Mutex<()>,
}

/// The release id in a manifest's name: `rel_1` for `rel_1` and for `rel_1.macos`.
fn release_of(stem: &str) -> &str {
    match stem.rsplit_once('.') {
        Some((id, system)) if crate::system::ALL.contains(&system) => id,
        _ => stem,
    }
}

impl PlayFetcher {
    /// A launcher player: `Authorization: Bearer <credential>` plus `X-Ludix-Device: <device_hash>`.
    pub fn with_device(api: Url, credential: String, device_hash: String) -> PlayFetcher {
        PlayFetcher::new(
            api,
            Auth::Device {
                credential,
                device_hash,
            },
        )
    }

    /// A project API token (ldx): only `Authorization: Bearer <token>`.
    pub fn with_token(api: Url, token: String) -> PlayFetcher {
        PlayFetcher::new(api, Auth::Token(token))
    }

    /// Names the project and channel the `/urls` calls are made for.
    pub fn for_channel(
        mut self,
        project_id: impl Into<String>,
        channel: impl Into<String>,
    ) -> Self {
        self.project = Some((project_id.into(), channel.into()));
        self
    }

    fn new(mut api: Url, auth: Auth) -> PlayFetcher {
        if !api.path().ends_with('/') {
            let p = format!("{}/", api.path());
            api.set_path(&p);
        }
        // Building only fails if the TLS backend cannot initialise (as in `HttpFetcher`).
        let builder = || {
            reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
        };
        let (blob_client, blob_bulk) = clients(builder);
        PlayFetcher {
            api,
            auth,
            project: None,
            api_client: builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("initialise HTTP client"),
            blob_client,
            blob_bulk,
            cache: Mutex::new(Cache::default()),
            refresh_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.cache.lock().expect("play fetcher cache")
    }

    fn authorize(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth {
            Auth::Device {
                credential,
                device_hash,
            } => req
                .bearer_auth(credential)
                .header("X-Ludix-Device", device_hash),
            Auth::Token(token) => req.bearer_auth(token),
        }
    }

    fn api_url(&self, path: &str) -> Result<Url, CoreError> {
        self.api
            .join(&format!("play/v1/{path}"))
            .map_err(|e| CoreError::Invalid(format!("url for {path:?}: {e}")))
    }

    /// Parses `rel` (query already stripped) against this fetcher's project.
    fn parse_rel<'a>(&self, rel: &'a str) -> Result<Rel<'a>, CoreError> {
        let bad = || CoreError::Invalid(format!("not a private channel path: {rel:?}"));
        let parts: Vec<&str> = rel.split('/').collect();
        let ["p", pid, kind, name] = parts[..] else {
            return Err(bad());
        };
        if self.project.as_ref().is_some_and(|(p, _)| p != pid) {
            return Err(bad());
        }
        let json = |n: &'a str| {
            n.strip_suffix(".json")
                .or_else(|| n.strip_suffix(".json.sig"))
        };
        match kind {
            "channels" | "notes" if json(name).is_some() => Ok(Rel::Api {
                release_manifest: None,
            }),
            "releases" if json(name).is_some() => Ok(Rel::Api {
                release_manifest: name.strip_suffix(".json").map(release_of),
            }),
            "blobs" if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()) => {
                Ok(Rel::Blob(name))
            }
            _ => Err(bad()),
        }
    }

    /// Runs `send` until it yields a final answer, retrying network errors, 5xx and 429 like `HttpFetcher`.
    async fn with_retries<T, F, Fut>(&self, mut send: F) -> Result<T, CoreError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, (CoreError, bool)>>,
    {
        let mut attempt = 0;
        loop {
            match send().await {
                Ok(v) => return Ok(v),
                Err((e, retry)) if !retry || attempt >= RETRIES => return Err(e),
                Err(_) => {
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
            }
        }
    }

    /// One API request: maps 401 to `AccessDenied(code)` and 404 to `NotFound(rel)`.
    async fn api_attempt(
        &self,
        req: reqwest::RequestBuilder,
        rel: &str,
    ) -> Result<Bytes, (CoreError, bool)> {
        let resp = self
            .authorize(req)
            .send()
            .await
            .map_err(|e| (CoreError::Http(format!("{rel}: {e}")), true))?;
        let status = resp.status();
        if status.is_success() {
            return resp
                .bytes()
                .await
                .map_err(|e| (CoreError::Http(format!("{rel}: {e}")), true));
        }
        let body = resp.bytes().await.unwrap_or_default();
        let json = serde_json::from_slice::<serde_json::Value>(&body).ok();
        let field = |k: &str| {
            json.as_ref()
                .and_then(|v| v[k].as_str())
                .map(str::to_string)
        };
        let (code, message) = (field("code"), field("message"));
        Err(match status {
            StatusCode::UNAUTHORIZED => (
                CoreError::AccessDenied(code.unwrap_or_else(|| "invalid".into())),
                false,
            ),
            StatusCode::NOT_FOUND => (CoreError::NotFound(rel.to_string()), false),
            s => {
                let retry = s.is_server_error() || s == StatusCode::TOO_MANY_REQUESTS;
                let err = match code {
                    Some(code) if s.is_client_error() => CoreError::Play {
                        status: s.as_u16(),
                        code,
                        message: message.unwrap_or_default(),
                    },
                    _ => CoreError::Http(format!("{rel}: HTTP {s}")),
                };
                (err, retry)
            }
        })
    }

    async fn get_api(&self, url: Url, rel: &str) -> Result<Bytes, CoreError> {
        self.with_retries(|| self.api_attempt(self.api_client.get(url.clone()), rel))
            .await
    }

    /// The release the next `/urls` call for unprepared blobs names: the last manifest fetched.
    fn last_release(&self) -> Result<String, CoreError> {
        self.cache().release_id.clone().ok_or_else(|| {
            CoreError::Invalid("download URLs asked for before any release was fetched".into())
        })
    }

    /// Asks the server for the download URLs of `shas` (at most 500) of `release_id` and caches them.
    async fn request_urls(&self, shas: &[String], release_id: &str) -> Result<(), CoreError> {
        let (pid, channel) = self
            .project
            .as_ref()
            .ok_or_else(|| CoreError::Invalid("no project and channel set (for_channel)".into()))?;
        let rel = format!("p/{pid}/channels/{channel}/urls");
        let url = self.api_url(&rel)?;
        let body = serde_json::json!({ "release_id": release_id, "blobs": shas });
        let bytes = self
            .with_retries(|| self.api_attempt(self.api_client.post(url.clone()).json(&body), &rel))
            .await?;
        let parsed: UrlsResponse = serde_json::from_slice(&bytes)?;
        let expires =
            Instant::now() + Duration::from_secs(parsed.expires_in).saturating_sub(EXPIRY_MARGIN);
        let mut found = Vec::with_capacity(shas.len());
        for sha in shas {
            let u = parsed
                .urls
                .get(sha)
                .ok_or_else(|| CoreError::Invalid(format!("the server gave no URL for {sha}")))?;
            let u = Url::parse(u).map_err(|e| CoreError::Invalid(format!("download URL: {e}")))?;
            if !matches!(u.scheme(), "http" | "https") {
                return Err(CoreError::Invalid("download URL is not http(s)".into()));
            }
            found.push((
                sha.clone(),
                Entry {
                    url: u,
                    expires,
                    release_id: release_id.to_string(),
                    fetched: false,
                },
            ));
        }
        self.cache().urls.extend(found);
        Ok(())
    }

    async fn blob_attempt(
        &self,
        large: bool,
        url: &Url,
        rel: &str,
    ) -> Result<BlobTry, (CoreError, bool)> {
        // No credential headers: this may be any host. Errors never carry the URL: a presigned
        // URL's query is a credential for that blob.
        let client = if large {
            &self.blob_bulk
        } else {
            &self.blob_client
        };
        let resp = client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| (CoreError::Http(format!("{rel}: {}", e.without_url())), true))?;
        let status = resp.status();
        if status == StatusCode::FORBIDDEN {
            return Ok(BlobTry::Forbidden);
        }
        if status == StatusCode::NOT_FOUND {
            return Err((CoreError::NotFound(rel.to_string()), false));
        }
        if !status.is_success() {
            let retry = status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS;
            return Err((CoreError::Http(format!("{rel}: HTTP {status}")), retry));
        }
        resp.bytes()
            .await
            .map(BlobTry::Done)
            .map_err(|e| (CoreError::Http(format!("{rel}: {}", e.without_url())), true))
    }

    async fn get_blob_of(&self, sha: &str, rel: &str, large: bool) -> Result<Bytes, CoreError> {
        let cached = self
            .cache()
            .urls
            .get(sha)
            .filter(|e| Instant::now() < e.expires)
            .map(|e| e.url.clone());
        // At most one refresh for this blob per get.
        let (mut url, mut refreshed) = match cached {
            Some(u) => (u, false),
            None => (self.refresh(sha, None).await?, true),
        };
        loop {
            match self
                .with_retries(|| self.blob_attempt(large, &url, rel))
                .await?
            {
                BlobTry::Done(b) => {
                    if let Some(e) = self.cache().urls.get_mut(sha) {
                        e.fetched = true;
                    }
                    return Ok(b);
                }
                BlobTry::Forbidden if !refreshed => {
                    url = self.refresh(sha, Some(&url)).await?;
                    refreshed = true;
                }
                BlobTry::Forbidden => {
                    return Err(CoreError::Http(format!(
                        "{rel}: HTTP 403 (the download link was refused after a refresh)"
                    )))
                }
            }
        }
    }

    /// New download URL for `sha`. The same call renews every other URL that is expired and not
    /// downloaded yet (same release, up to 500), so a long sync makes about one call per 500 blobs.
    /// One refresh runs at a time; `stale` is the URL the caller was refused, so a refresh another
    /// task finished meanwhile is reused instead of repeated.
    async fn refresh(&self, sha: &str, stale: Option<&Url>) -> Result<Url, CoreError> {
        let _guard = self.refresh_lock.lock().await;
        let (release_id, batch) = {
            let cache = self.cache();
            let now = Instant::now();
            if let Some(e) = cache.urls.get(sha) {
                if now < e.expires && stale != Some(&e.url) {
                    return Ok(e.url.clone());
                }
            }
            let release_id = match cache.urls.get(sha) {
                Some(e) => e.release_id.clone(),
                None => cache.release_id.clone().ok_or_else(|| {
                    CoreError::Invalid(
                        "download URLs asked for before any release was fetched".into(),
                    )
                })?,
            };
            let mut batch = vec![sha.to_string()];
            batch.extend(
                cache
                    .urls
                    .iter()
                    .filter(|(k, e)| {
                        k.as_str() != sha
                            && !e.fetched
                            && now >= e.expires
                            && e.release_id == release_id
                    })
                    .map(|(k, _)| k.clone())
                    .take(URLS_BATCH - 1),
            );
            (release_id, batch)
        };
        self.request_urls(&batch, &release_id).await?;
        self.cache()
            .urls
            .get(sha)
            .map(|e| e.url.clone())
            .ok_or_else(|| CoreError::Invalid(format!("the server gave no URL for {sha}")))
    }
}

#[async_trait]
impl Fetcher for PlayFetcher {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        check_rel(rel)?;
        // The cache-buster means nothing to the API (`no-store`); drop it.
        let path = rel.split('?').next().unwrap_or(rel);
        match self.parse_rel(path)? {
            Rel::Api { release_manifest } => {
                let url = self.api_url(path)?;
                let bytes = self.get_api(url, rel).await?;
                if let Some(rid) = release_manifest {
                    self.cache().release_id = Some(rid.to_string());
                }
                Ok(bytes)
            }
            Rel::Blob(sha) => self.get_blob_of(sha, rel, false).await,
        }
    }

    async fn get_blob(&self, rel: &str, size: u64) -> Result<Bytes, CoreError> {
        check_rel(rel)?;
        let path = rel.split('?').next().unwrap_or(rel);
        match self.parse_rel(path)? {
            Rel::Blob(sha) => self.get_blob_of(sha, rel, size > LARGE_BLOB).await,
            Rel::Api { .. } => self.get(rel).await,
        }
    }

    async fn prepare(&self, rels: &[String]) -> Result<(), CoreError> {
        let mut shas: Vec<String> = Vec::new();
        for rel in rels {
            check_rel(rel)?;
            if let Rel::Blob(sha) = self.parse_rel(rel.split('?').next().unwrap_or(rel))? {
                shas.push(sha.to_string());
            }
        }
        shas.sort();
        shas.dedup();
        if shas.is_empty() {
            return Ok(());
        }
        // These blobs belong to the release fetched last; refreshes keep using it for them.
        let release_id = self.last_release()?;
        for batch in shas.chunks(URLS_BATCH) {
            self.request_urls(batch, &release_id).await?;
        }
        Ok(())
    }
}
