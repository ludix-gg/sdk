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

use crate::fetch::{check_rel, Fetcher, BASE_DELAY, CONNECT_TIMEOUT, READ_TIMEOUT, RETRIES};
use crate::CoreError;

/// The server accepts at most this many blobs per `/urls` call.
const URLS_BATCH: usize = 500;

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
    /// sha256 -> (download URL, when it stops being valid).
    urls: HashMap<String, (Url, Instant)>,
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
    cache: Mutex<Cache>,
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
        PlayFetcher {
            api,
            auth,
            project: None,
            api_client: builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("initialise HTTP client"),
            blob_client: builder().build().expect("initialise HTTP client"),
            cache: Mutex::new(Cache::default()),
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
                release_manifest: name.strip_suffix(".json"),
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
                    tokio::time::sleep(BASE_DELAY * 2u32.pow(attempt)).await;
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
        let code = serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v["code"].as_str().map(str::to_string));
        Err(match status {
            StatusCode::UNAUTHORIZED => (
                CoreError::AccessDenied(code.unwrap_or_else(|| "invalid".into())),
                false,
            ),
            StatusCode::NOT_FOUND => (CoreError::NotFound(rel.to_string()), false),
            s => {
                let retry = s.is_server_error() || s == StatusCode::TOO_MANY_REQUESTS;
                let code = code.map(|c| format!(" {c}")).unwrap_or_default();
                (CoreError::Http(format!("{rel}: HTTP {s}{code}")), retry)
            }
        })
    }

    async fn get_api(&self, url: Url, rel: &str) -> Result<Bytes, CoreError> {
        self.with_retries(|| self.api_attempt(self.api_client.get(url.clone()), rel))
            .await
    }

    /// Asks the server for the download URLs of `shas` (at most 500) and caches them.
    async fn request_urls(&self, shas: &[String]) -> Result<(), CoreError> {
        let release_id = self.cache().release_id.clone().ok_or_else(|| {
            CoreError::Invalid("download URLs asked for before any release was fetched".into())
        })?;
        let (pid, channel) = self
            .project
            .as_ref()
            .ok_or_else(|| CoreError::Invalid("no project and channel set (for_channel)".into()))?;
        let url = self.api_url(&format!("p/{pid}/channels/{channel}/urls"))?;
        let body = serde_json::json!({ "release_id": release_id, "blobs": shas });
        let rel = format!("p/{pid}/channels/{channel}/urls");
        let bytes = self
            .with_retries(|| self.api_attempt(self.api_client.post(url.clone()).json(&body), &rel))
            .await?;
        let parsed: UrlsResponse = serde_json::from_slice(&bytes)?;
        let expires = Instant::now() + Duration::from_secs(parsed.expires_in);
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
            found.push((sha.clone(), (u, expires)));
        }
        self.cache().urls.extend(found);
        Ok(())
    }

    async fn blob_attempt(&self, url: &Url, rel: &str) -> Result<BlobTry, (CoreError, bool)> {
        // No credential headers: this may be any host.
        let resp = self
            .blob_client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| (CoreError::Http(format!("{rel}: {e}")), true))?;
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
            .map_err(|e| (CoreError::Http(format!("{rel}: {e}")), true))
    }

    async fn get_blob(&self, sha: &str, rel: &str) -> Result<Bytes, CoreError> {
        let cached = self
            .cache()
            .urls
            .get(sha)
            .filter(|(_, expires)| Instant::now() < *expires)
            .map(|(u, _)| u.clone());
        // At most one `/urls` call for this blob per get.
        let (mut url, mut refreshed) = match cached {
            Some(u) => (u, false),
            None => (self.refresh(sha).await?, true),
        };
        loop {
            match self.with_retries(|| self.blob_attempt(&url, rel)).await? {
                BlobTry::Done(b) => return Ok(b),
                BlobTry::Forbidden if !refreshed => {
                    url = self.refresh(sha).await?;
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

    async fn refresh(&self, sha: &str) -> Result<Url, CoreError> {
        self.request_urls(&[sha.to_string()]).await?;
        self.cache()
            .urls
            .get(sha)
            .map(|(u, _)| u.clone())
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
            Rel::Blob(sha) => self.get_blob(sha, rel).await,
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
        for batch in shas.chunks(URLS_BATCH) {
            self.request_urls(batch).await?;
        }
        Ok(())
    }
}
