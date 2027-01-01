//! Client for the management API (`{API_URL}/v1/projects/{project_id}/...`).

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use bytes::Bytes;
use ludix_core::model::{Encoding, Policy};
use reqwest::{Client, Method, Response};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::Granted;
use crate::endpoints::API_URL;
use crate::game_build::{label, Build, Contents};
use crate::scan::ScannedFile;

#[derive(Clone)]
pub struct Api {
    /// The API and small uploads: HTTP/1.1 with keep-alive, connections reused across requests.
    client: Client,
    /// Uploads over [`LARGE_UPLOAD`]: HTTP/1.1, a connection each, so a large file isn't held to one shared connection.
    bulk: Client,
    base: String,
    token: String,
}

/// What the answer to an upload progress report means for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportOutcome {
    /// The server stored it.
    Sent,
    /// Rate-limited, a server error or a network error: try again on the next tick.
    Retry,
    /// An older server without the route (404/405/410), no access (401/403), or the release is no longer a draft
    /// (409): stop reporting for this run.
    Stop,
}

/// Maps a progress report's HTTP status to what to do next (see [`ReportOutcome`]).
pub fn report_outcome(status: u16) -> ReportOutcome {
    match status {
        200..=299 => ReportOutcome::Sent,
        429 | 500..=599 => ReportOutcome::Retry,
        _ => ReportOutcome::Stop,
    }
}

/// A progress report never holds up the uploads for long.
const PROGRESS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Deserialize)]
pub struct DraftResponse {
    pub release_id: String,
    pub missing: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum UploadTarget {
    Single {
        url: String,
    },
    Multipart {
        upload_id: String,
        part_size: u64,
        part_urls: Vec<String>,
    },
}

/// One blob in a batch link request (`POST /releases/{id}/upload-links`): the fields the per-blob request takes.
#[derive(Debug, Clone, Serialize)]
pub struct LinkItem {
    pub sha256: String,
    pub size: u64,
    pub encoding: Encoding,
    pub stored_size: u64,
}

/// The server's answer for one blob of a batch link request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAnswer {
    /// PUT the stored bytes to this URL.
    Upload { url: String },
    /// The server already holds a verified copy.
    Stored,
    /// Too large for one PUT: ask the per-blob endpoint (a multipart upload).
    UseSingle,
}

#[derive(Debug, Deserialize)]
struct LinkWire {
    sha256: String,
    status: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LinksWire {
    links: Vec<LinkWire>,
}

/// Most blobs in one batch link request.
pub const LINKS_BATCH: usize = 100;

#[derive(Debug, Serialize)]
pub struct Part {
    pub part_number: u32,
    pub etag: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseInfo {
    pub release_id: String,
    pub version: String,
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub total_size: Option<u64>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub has_notes: bool,
    /// Set when publishing a private release onto a public channel gave up ("Couldn't publish. Try again.").
    #[serde(default)]
    pub publish_error: Option<String>,
    /// `public` or `private`; `None` from a server without private channels.
    #[serde(default)]
    pub visibility: Option<String>,
    /// The systems it has builds for; empty from a server without Mac and Linux games.
    #[serde(default)]
    pub systems: Vec<String>,
}

/// Answer of `POST /releases/parts`. `push_id` names this push: the same system pushed again gets another.
#[derive(Debug, Deserialize)]
pub struct PartCreated {
    pub release_id: String,
    pub push_id: String,
    pub missing: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Finished {
    pub release_id: String,
    /// It was finished before: the notes sent now were not used.
    #[serde(default)]
    pub already_finished: bool,
}

/// What `GET /releases/{id}/parts` says of a version pushed in parts.
#[derive(Debug, Deserialize)]
pub struct Parts {
    /// Still takes parts.
    pub open: bool,
    pub parts: Vec<PartStatus>,
}

#[derive(Debug, Deserialize)]
pub struct PartStatus {
    pub system: String,
    #[serde(default)]
    pub push_id: Option<String>,
    /// `uploading`, `verifying`, `checked` or `failed`.
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// A version that waits to be finished. It counts toward the plan's limits until then.
#[derive(Debug, Deserialize)]
pub struct OpenVersion {
    pub release_id: String,
    pub version: String,
    pub visibility: String,
    /// Bytes it takes.
    #[serde(default)]
    pub total_size: u64,
    #[serde(default)]
    pub systems: Vec<String>,
    /// When the server deletes it unless something happens before.
    pub open_until: String,
}

/// Answer of `PUT /releases/{id}/notes`.
#[derive(Debug, Clone, Deserialize)]
pub struct NotesSet {
    #[serde(default)]
    pub notes: Option<String>,
    /// False when the channel notes files could not be written (the notes are saved).
    #[serde(default = "yes")]
    pub published: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct ChannelInfo {
    pub name: String,
    pub seq: u64,
    pub release_id: String,
    #[serde(default)]
    pub version: Option<String>,
    /// False from a server without private channels.
    #[serde(default)]
    pub private: bool,
    /// Whether everyone who can see the game gets its versions: false for a channel that needs an invite. `None` from a
    /// server that doesn't say.
    #[serde(default)]
    pub everyone: Option<bool>,
    /// The name players see, when the studio gave one.
    #[serde(default)]
    pub label: Option<String>,
    /// The version each system gets; empty from a server without Mac and Linux games.
    #[serde(default)]
    pub builds: Vec<ServedBuild>,
}

/// What a channel serves to one system.
#[derive(Debug, Deserialize)]
pub struct ServedBuild {
    pub system: String,
    pub release_id: String,
    pub version: String,
}

#[derive(Debug, Deserialize)]
pub struct ChannelSet {
    pub channel: String,
    pub seq: u64,
    pub release_id: String,
}

/// What `PUT channels/{name}` did.
#[derive(Debug)]
pub enum SetChannel {
    /// 200: the channel points at the release.
    Set(ChannelSet),
    /// 202: a private release onto a public channel; the server publishes it, then moves the channel.
    Publishing { channel: String, release_id: String },
}

#[derive(Debug, Deserialize)]
struct Publishing {
    channel: String,
    release_id: String,
}

/// A refusal whose text the server wrote for the user (`{"detail": ...}` of a 409 or 426, or a release's
/// `publish_error`): `ldx` prints it as it is, with nothing around it.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// `PUT channels/{name}` with an `expected_seq`: the channel was changed since, so nothing was set.
#[derive(Debug)]
pub struct ChannelChanged(pub String);

impl std::fmt::Display for ChannelChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ChannelChanged {}

/// The storage behind a presigned URL refused an upload: a 4xx answer other than 429, which another try of the same
/// URL won't change. `code` is the storage's error code (`<Code>` of an S3 XML error, such as `AccessDenied`), kept for
/// support; the rest of the storage's XML is not shown.
#[derive(Debug)]
pub struct StorageRefused {
    pub status: u16,
    pub code: Option<String>,
}

impl std::fmt::Display for StorageRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the storage refused the upload (HTTP {}", self.status)?;
        if let Some(code) = &self.code {
            write!(f, ", {code}")?;
        }
        f.write_str(")")
    }
}

impl std::error::Error for StorageRefused {}

/// The `<Code>` of an S3-style XML error body (`<Error><Code>AccessDenied</Code>...`), when it looks like one.
pub fn storage_code(body: &str) -> Option<String> {
    let start = body.find("<Code>")? + "<Code>".len();
    let len = body[start..].find("</Code>")?;
    let code = body[start..start + len].trim();
    (!code.is_empty()
        && code.len() <= 64
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_'))
    .then(|| code.to_string())
}

#[derive(Debug, Serialize)]
pub struct LauncherPlatform {
    pub filename: String,
    pub size: u64,
    pub signature: String,
}

/// A post of the game's news. `ldx news --json` prints these fields.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NewsPost {
    pub post_id: String,
    pub title: String,
    pub url: Option<String>,
    pub image: Option<String>,
    pub published_at: String,
    pub hidden: bool,
}

/// `published`: whether the file that launchers read has the change too.
#[derive(Debug, Deserialize)]
pub struct NewsSaved {
    pub post: NewsPost,
    pub published: bool,
}

#[derive(Deserialize)]
struct NewsPublished {
    published: bool,
}

#[derive(Debug, Deserialize)]
pub struct LauncherCreated {
    pub launcher_release_id: String,
    pub uploads: BTreeMap<String, String>,
}

fn builds_json(builds: &[Build]) -> Value {
    (builds.iter())
        .map(|b| {
            json!({
                "system": b.system, "files": files_json(&b.files), "links": b.links, "remove": b.remove,
            })
        })
        .collect()
}

/// A route the server doesn't have: an older one answers without `X-Ludix-Code`.
fn is_unknown_route(resp: &Response) -> bool {
    matches!(resp.status().as_u16(), 404 | 405) && resp.headers().get(CODE_HEADER).is_none()
}

fn files_json(files: &[ScannedFile]) -> Value {
    (files.iter())
        .map(|f| {
            let policy = match f.policy {
                Policy::Managed => "managed",
                Policy::Preserve => "preserve",
            };
            let mut v =
                json!({"path": f.path, "size": f.size, "sha256": f.sha256, "policy": policy});
            if f.exec {
                v["exec"] = json!(true);
            }
            v
        })
        .collect()
}

/// Renders a FastAPI error body: `{"detail": "msg"}` or `{"detail": [..]}`.
pub fn format_detail(body: &str) -> String {
    match serde_json::from_str::<Value>(body) {
        Ok(v) => match v.get("detail") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(list))
                if !list.is_empty() && list.iter().all(|e| e["error"].is_string()) =>
            {
                path_errors(list)
            }
            Some(other) => other.to_string(),
            None => body.trim().to_string(),
        },
        Err(_) => body.trim().to_string(),
    }
}

/// `[{"system"?, "path", "error"}]`: the names in a push the server doesn't take, one a line.
fn path_errors(list: &[Value]) -> String {
    const SHOWN: usize = 20;
    let mut out = "Some file names can't be published:".to_string();
    for e in list.iter().take(SHOWN) {
        let system = e["system"].as_str().map(label);
        let path = e["path"].as_str().filter(|p| !p.is_empty());
        let parts: Vec<&str> = (system.into_iter())
            .chain(path)
            .chain(e["error"].as_str())
            .collect();
        out.push_str(&format!("\n  {}", parts.join(": ")));
    }
    if list.len() > SHOWN {
        out.push_str(&format!("\n  and {} more", list.len() - SHOWN));
    }
    out
}

/// A refused `DELETE …/releases/{id}`. A 409 (live on a channel, pinned, still being verified) carries a sentence
/// meant for the user, which is passed on as it is.
pub fn delete_error(status: u16, body: &str) -> anyhow::Error {
    let detail = format_detail(body);
    match status {
        409 => anyhow!("can't delete: {detail}"),
        404 => anyhow!("release not found (already deleted?)"),
        _ => anyhow!("deleting the release failed: HTTP {status}: {detail}"),
    }
}

/// The kind of a `/v1` channel error (`publishing`, `release_public`, `not_published`, ...), when the server sends it.
const CODE_HEADER: &str = "x-ludix-code";

/// Which failed answers carry a sentence for the user: `(status, X-Ludix-Code, detail) -> bool`.
type IsRefusal = fn(u16, Option<&str>, &str) -> bool;

/// Codes whose detail is always a sentence for the user, whatever was asked.
const SENTENCES: [&str; 15] = [
    "already_replaced",
    "game_stopped",
    "invalid_paths",
    "newer_release",
    "not_open",
    "over_limits",
    "part_replaced",
    "parts_missing",
    "parts_unchecked",
    "pending_limit",
    "public_channel",
    "rights_required",
    "too_large",
    "version_closed",
    "version_open",
];

fn no_refusal(_: u16, _: Option<&str>, _: &str) -> bool {
    false
}

/// `POST /releases`: 426 `client_outdated` ("Update ldx to 0.6 or newer to publish to this game.").
fn draft_refusal(status: u16, _: Option<&str>, _: &str) -> bool {
    status == 426
}

/// `PUT channels/{name}`: only the private-channel refusals, `X-Ludix-Code` `publishing` ("Wait until <Label>
/// finishes publishing.") and `release_public` ("This release is public. Push it again to <Label> to keep it
/// private."). Any other code (`not_published`, `no_manifest`, `quota`, `not_found`) keeps the usual form. A server
/// without the header is matched on those two sentences, for a 409 only.
pub fn channel_refusal(status: u16, code: Option<&str>, detail: &str) -> bool {
    match code {
        Some(code) => matches!(code, "publishing" | "release_public"),
        None => {
            status == 409
                && ((detail.starts_with("Wait until ")
                    && detail.ends_with(" finishes publishing."))
                    || detail.starts_with("This release is public. Push it again to "))
        }
    }
}

/// A failed answer's `X-Ludix-Code` and detail.
async fn failure(resp: Response) -> (Option<String>, String) {
    let code = resp
        .headers()
        .get(CODE_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = resp.text().await.unwrap_or_default();
    (code, format_detail(&body))
}

/// A 409 of `POST /blobs/{sha}/upload` that means "nothing to upload". The endpoint has always sent this text, and
/// so far no code.
fn already_stored(code: Option<&str>, detail: &str) -> bool {
    match code {
        Some(code) => code == "blob_verified",
        None => detail.starts_with("blob already verified"),
    }
}

/// The news routes: their own refusals, each with a sentence for the user.
fn news_refusal(_: u16, code: Option<&str>, _: &str) -> bool {
    matches!(
        code,
        Some(
            "invalid_image"
                | "media_limit"
                | "news_limit"
                | "not_found"
                | "rate_limited"
                | "token_without_user"
                | "unsupported_image"
        )
    )
}

async fn check(resp: Response, what: &str) -> Result<Response> {
    check_refusing(resp, what, no_refusal).await
}

/// Like [`check`], but a failed answer `is_refusal` picks is the server's `detail` alone ([`Refused`]).
async fn check_refusing(resp: Response, what: &str, is_refusal: IsRefusal) -> Result<Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let (code, detail) = failure(resp).await;
    if code.as_deref() == Some("channel_changed") {
        return Err(ChannelChanged(detail).into());
    }
    let sentence = code.as_deref().is_some_and(|c| SENTENCES.contains(&c));
    if sentence || is_refusal(status.as_u16(), code.as_deref(), &detail) {
        return Err(Refused(detail).into());
    }
    bail!("{what} failed: HTTP {status}: {detail}");
}

/// HTTP/1.1 only, as the SDK's download clients (`ludix_core::fetch`): no HTTP/2 until it can fall back.
fn client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .http1_only()
        .build()
        .expect("initialise HTTP client")
}

/// Uploads larger than this (1 MiB) go on [`Api`]'s HTTP/1.1 client.
pub const LARGE_UPLOAD: usize = 1024 * 1024;

fn bulk_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .http1_only()
        .build()
        .expect("initialise HTTP client")
}

/// What `GET /v1/token` says about a token: the project it belongs to.
#[derive(Debug, Clone, Deserialize)]
pub struct TokenInfo {
    pub project_id: String,
    pub project_name: String,
    pub token_id: String,
    pub token_name: String,
}

/// Checks `token` against the API and returns its project (what `ldx login` stores).
pub async fn token_info(token: &str) -> Result<TokenInfo> {
    let url = format!("{}/v1/token", API_URL.trim_end_matches('/'));
    let resp = client()
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    Ok(check(resp, "checking the token").await?.json().await?)
}

/// `{"detail": {"code", "message"}}` from the login endpoints.
fn error_code(body: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let d = v.get("detail")?;
    Some((
        d.get("code")?.as_str()?.to_string(),
        d.get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    ))
}

fn api_url(path: &str) -> String {
    format!("{}{path}", API_URL.trim_end_matches('/'))
}

/// A refused login exchange, by the server's code.
fn login_error(code: &str, message: &str) -> anyhow::Error {
    match code {
        "access_denied" => anyhow!("login denied: {message}"),
        "expired_token" => anyhow!("login timed out; run ldx login again"),
        _ => anyhow!("login failed: {message}"),
    }
}

async fn read_grant(resp: Response, what: &str) -> Result<Option<Vec<Granted>>> {
    if resp.status().is_success() {
        return Ok(Some(resp.json().await.context("reading the login answer")?));
    }
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    match error_code(&body) {
        Some((code, _)) if code == "authorization_pending" => Ok(None),
        Some((code, message)) if status.as_u16() == 400 => Err(login_error(&code, &message)),
        _ => bail!("{what} failed: HTTP {status}: {}", format_detail(&body)),
    }
}

/// Loopback flow: trade the one-time code from the browser and the PKCE verifier for the tokens.
pub async fn exchange_code(code: &str, verifier: &str) -> Result<Vec<Granted>> {
    let url = api_url("/v1/cli/token");
    let resp = client()
        .post(&url)
        .json(&json!({"code": code, "verifier": verifier}))
        .send()
        .await
        .with_context(|| format!("POST {url}"))?;
    read_grant(resp, "finishing the login")
        .await?
        .ok_or_else(|| anyhow!("login failed: the server has no approval for this code"))
}

/// Device flow: `None` while nobody has answered in the console yet.
pub async fn poll_device(verifier: &str) -> Result<Option<Vec<Granted>>> {
    let url = api_url("/v1/cli/device/token");
    let resp = client()
        .post(&url)
        .json(&json!({"verifier": verifier}))
        .send()
        .await
        .with_context(|| format!("POST {url}"))?;
    read_grant(resp, "checking the login").await
}

#[derive(Debug, PartialEq, Eq)]
pub enum Revoked {
    Revoked,
    /// The server no longer knows the token (revoked in the console, or the game was deleted).
    AlreadyInvalid,
}

/// Revokes `token` itself (`DELETE /v1/token`).
pub async fn revoke_token(token: &str) -> Result<Revoked> {
    let url = api_url("/v1/token");
    let resp = client()
        .delete(&url)
        .bearer_auth(token)
        .send()
        .await
        .with_context(|| format!("DELETE {url}"))?;
    if resp.status().as_u16() == 401 {
        return Ok(Revoked::AlreadyInvalid);
    }
    check(resp, "revoking the token").await?;
    Ok(Revoked::Revoked)
}

impl Api {
    pub fn new(project_id: &str, token: &str) -> Api {
        Api::with_base(API_URL, project_id, token)
    }

    /// An API client for another base URL. For tests against a fake server only: `ldx` itself always uses
    /// [`Api::new`] (the build-time `API_URL`), and nothing in its arguments or environment reaches this.
    pub fn with_base(api_url: &str, project_id: &str, token: &str) -> Api {
        Api {
            client: client(),
            bulk: bulk_client(),
            base: format!(
                "{}/v1/projects/{}",
                api_url.trim_end_matches('/'),
                project_id
            ),
            token: token.to_string(),
        }
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Result<Response> {
        self.send_refusing(method, path, body, no_refusal).await
    }

    /// Like `send`, but a failed answer `is_refusal` picks is the server's `detail` alone ([`Refused`]).
    async fn send_refusing(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        is_refusal: IsRefusal,
    ) -> Result<Response> {
        let what = format!("{method} {path}");
        let mut req = self
            .client
            .request(method, format!("{}{}", self.base, path))
            .bearer_auth(&self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.with_context(|| what.clone())?;
        check_refusing(resp, &what, is_refusal).await
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<T> {
        let what = format!("{method} {path}");
        let resp = self.send(method, path, body).await?;
        resp.json()
            .await
            .with_context(|| format!("{what}: bad response"))
    }

    /// For endpoints whose success body (if any) is not needed.
    async fn call_no_body(&self, method: Method, path: &str, body: Option<Value>) -> Result<()> {
        self.send(method, path, body).await?;
        Ok(())
    }

    /// Like `call_no_body` but returns the JSON body when there is one.
    async fn call_opt_json(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let text = self.send(method, path, body).await?.text().await?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn create_release(
        &self,
        version: &str,
        contents: &Contents,
        notes: Option<&str>,
        private: bool,
        channel: Option<&str>,
    ) -> Result<DraftResponse> {
        // In this order: a plain push sends what it always did (tests/push_request.rs).
        let mut body = json!({ "version": version });
        match contents {
            Contents::Plain(b) => {
                body["files"] = files_json(&b.files);
                body["remove"] = json!(b.remove);
            }
            Contents::Systems(builds) => {
                body["builds"] = builds_json(builds);
            }
        }
        body["notes"] = json!(notes);
        body["private"] = json!(private);
        if let Some(channel) = channel {
            body["channel"] = json!(channel);
        }
        // 426: an old client in a project with a private channel; the server's sentence is printed as it is.
        let sent = self.send_refusing(Method::POST, "/releases", Some(body), draft_refusal);
        let resp = match (sent.await, contents) {
            // A server from before Mac and Linux builds knows only `files`, and misses them.
            (Err(e), Contents::Systems(_))
                if format!("{e:#}").contains(r#""loc":["body","files"]"#) =>
            {
                bail!("this server can't take Mac and Linux builds yet")
            }
            (r, _) => r?,
        };
        resp.json().await.context("POST /releases: bad response")
    }

    /// `None` when the server already holds a verified copy: nothing to upload. Any other 409 (a stopped game, a plan's
    /// limits) carries a sentence for the user.
    pub async fn request_upload(
        &self,
        sha256: &str,
        size: u64,
        encoding: Encoding,
        stored_size: u64,
    ) -> Result<Option<UploadTarget>> {
        let path = format!("/blobs/{sha256}/upload");
        let what = format!("POST {path}");
        let resp = self
            .client
            .post(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
            .json(&json!({"size": size, "encoding": encoding, "stored_size": stored_size}))
            .send()
            .await
            .with_context(|| what.clone())?;
        if resp.status() == reqwest::StatusCode::CONFLICT {
            let (code, detail) = failure(resp).await;
            if already_stored(code.as_deref(), &detail) {
                return Ok(None);
            }
            return Err(Refused(detail).into());
        }
        let resp = check(resp, &what).await?;
        Ok(Some(
            resp.json()
                .await
                .with_context(|| format!("{what}: bad response"))?,
        ))
    }

    /// Upload links for up to [`LINKS_BATCH`] blobs of the draft `release_id` in one request, in the order asked.
    /// `None` when the server has no such endpoint (an older server: a 404 without `X-Ludix-Code`, or a 405); the
    /// caller then asks per blob ([`Api::request_upload`]).
    pub async fn request_upload_links(
        &self,
        release_id: &str,
        items: &[LinkItem],
    ) -> Result<Option<Vec<(String, LinkAnswer)>>> {
        let path = format!("/releases/{release_id}/upload-links");
        let what = format!("POST {path}");
        let resp = self
            .client
            .post(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
            .json(&json!({ "blobs": items }))
            .send()
            .await
            .with_context(|| what.clone())?;
        let status = resp.status().as_u16();
        if status == 405 || (status == 404 && resp.headers().get(CODE_HEADER).is_none()) {
            return Ok(None);
        }
        let resp = check(resp, &what).await?;
        let wire: LinksWire = resp
            .json()
            .await
            .with_context(|| format!("{what}: bad response"))?;
        wire.links
            .into_iter()
            .map(|l| {
                let answer = match (l.status.as_str(), l.kind.as_deref(), l.url) {
                    ("upload", Some("single") | None, Some(url)) => LinkAnswer::Upload { url },
                    ("stored", _, _) => LinkAnswer::Stored,
                    ("use_single", _, _) => LinkAnswer::UseSingle,
                    (s, _, _) => bail!("{what}: bad response (status {s:?} for {})", l.sha256),
                };
                Ok((l.sha256, answer))
            })
            .collect::<Result<Vec<_>>>()
            .map(Some)
    }

    /// PUTs to a presigned URL without the Authorization header; returns the `ETag` as received. Network errors, 429
    /// and 5xx answers are tried 3 times in all; any other 4xx is a [`StorageRefused`] at once.
    pub async fn put_presigned(&self, url: &str, data: Bytes) -> Result<Option<String>> {
        let mut last = anyhow!("upload failed");
        for attempt in 0..3u32 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(500 * 2u64.pow(attempt))).await;
            }
            let client = if data.len() > LARGE_UPLOAD {
                &self.bulk
            } else {
                &self.client
            };
            let resp = match client.put(url).body(data.clone()).send().await {
                Ok(r) => r,
                Err(e) => {
                    last = anyhow!("upload failed: {e}");
                    continue;
                }
            };
            let status = resp.status();
            if status.is_success() {
                return Ok(resp
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string));
            }
            let code = storage_code(&resp.text().await.unwrap_or_default());
            if status.is_client_error() && status.as_u16() != 429 {
                return Err(StorageRefused {
                    status: status.as_u16(),
                    code,
                }
                .into());
            }
            last = match code {
                Some(code) => anyhow!(
                    "the storage did not take the upload (HTTP {}, {code})",
                    status.as_u16()
                ),
                None => anyhow!(
                    "the storage did not take the upload (HTTP {})",
                    status.as_u16()
                ),
            };
        }
        Err(last)
    }

    pub async fn complete_upload(
        &self,
        sha256: &str,
        upload_id: &str,
        parts: &[Part],
    ) -> Result<()> {
        self.call_no_body(
            Method::POST,
            &format!("/blobs/{sha256}/complete"),
            Some(json!({"upload_id": upload_id, "parts": parts})),
        )
        .await
    }

    /// `POST /releases/{id}/progress {"uploaded_bytes": n}`: how many raw (file-size) bytes of the draft's missing
    /// blobs this push has uploaded, for the console's task manager. Best effort: never an error, only what to do
    /// next.
    pub async fn report_progress(&self, release_id: &str, uploaded_bytes: u64) -> ReportOutcome {
        let sent = self
            .client
            .post(format!("{}/releases/{release_id}/progress", self.base))
            .bearer_auth(&self.token)
            .json(&json!({ "uploaded_bytes": uploaded_bytes }))
            .timeout(PROGRESS_TIMEOUT)
            .send()
            .await;
        match sent {
            Ok(resp) => report_outcome(resp.status().as_u16()),
            Err(_) => ReportOutcome::Retry,
        }
    }

    pub async fn finalize(&self, release_id: &str) -> Result<()> {
        self.call_no_body(
            Method::POST,
            &format!("/releases/{release_id}/finalize"),
            None,
        )
        .await
    }

    /// Pushes builds of a version that other machines add to (`POST /releases/parts`). `private` may still be asked for
    /// when it is finished.
    pub async fn create_part(
        &self,
        version: &str,
        builds: &[Build],
        private: bool,
    ) -> Result<PartCreated> {
        let body = json!({"version": version, "private": private, "builds": builds_json(builds)});
        self.parts_call(Method::POST, "/releases/parts", body).await
    }

    /// Every file of the part is uploaded: the server checks it.
    pub async fn finalize_part(&self, release_id: &str, push_id: &str) -> Result<()> {
        let path = format!("/releases/{release_id}/parts/{push_id}/finalize");
        self.call_no_body(Method::POST, &path, None).await
    }

    /// `None` when the version is gone: finished versions stay, a deleted or expired one doesn't.
    pub async fn get_parts(&self, release_id: &str) -> Result<Option<Parts>> {
        let what = format!("GET /releases/{release_id}/parts");
        let resp = (self
            .client
            .get(format!("{}/releases/{release_id}/parts", self.base)))
        .bearer_auth(&self.token)
        .send()
        .await
        .with_context(|| what.clone())?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let resp = check(resp, &what).await?;
        Ok(Some(
            resp.json()
                .await
                .with_context(|| format!("{what}: bad response"))?,
        ))
    }

    /// Publishes a version pushed in parts. Asking again for a finished one answers the same.
    pub async fn finish_version(
        &self,
        version: &str,
        require: &[&str],
        notes: Option<&str>,
        private: bool,
        channel: Option<&str>,
    ) -> Result<Finished> {
        let body = json!({
            "version": version, "require": require, "notes": notes, "private": private, "channel": channel,
        });
        self.parts_call(Method::POST, "/releases/finish", body)
            .await
    }

    async fn parts_call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<T> {
        let what = format!("{method} {path}");
        let resp = (self
            .client
            .request(method, format!("{}{}", self.base, path)))
        .bearer_auth(&self.token)
        .json(&body)
        .send()
        .await
        .with_context(|| what.clone())?;
        if is_unknown_route(&resp) {
            bail!("this server can't take a version in parts yet");
        }
        // "There is no version 1.4.0. Push its parts first."
        let refusal =
            |_, code: Option<&str>, _: &str| matches!(code, Some("not_found" | "release_public"));
        let resp = check_refusing(resp, &what, refusal).await?;
        resp.json()
            .await
            .with_context(|| format!("{what}: bad response"))
    }

    /// Versions pushed in parts that aren't finished, newest first; none from an older server.
    pub async fn list_open(&self) -> Result<Vec<OpenVersion>> {
        let what = "GET /releases/open";
        let resp = (self.client.get(format!("{}/releases/open", self.base)))
            .bearer_auth(&self.token)
            .send()
            .await
            .context(what)?;
        if is_unknown_route(&resp) {
            return Ok(Vec::new());
        }
        let resp = check(resp, what).await?;
        resp.json()
            .await
            .with_context(|| format!("{what}: bad response"))
    }

    pub async fn get_release(&self, release_id: &str) -> Result<ReleaseInfo> {
        self.call(Method::GET, &format!("/releases/{release_id}"), None)
            .await
    }

    pub async fn list_releases(&self) -> Result<Vec<ReleaseInfo>> {
        self.call(Method::GET, "/releases", None).await
    }

    /// Set (`Some`) or clear (`None`) a release's notes.
    pub async fn set_notes(&self, release_id: &str, notes: Option<&str>) -> Result<NotesSet> {
        self.call(
            Method::PUT,
            &format!("/releases/{release_id}/notes"),
            Some(json!({ "notes": notes })),
        )
        .await
    }

    /// Deletes a release that is not live on a channel or pinned (`DELETE …/releases/{id}`, 204). When the server
    /// refuses, its reason is the error, see [`delete_error`].
    pub async fn delete_release(&self, release_id: &str) -> Result<()> {
        let path = format!("/releases/{release_id}");
        let resp = self
            .client
            .request(Method::DELETE, format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
            .send()
            .await
            .with_context(|| format!("DELETE {path}"))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        Err(delete_error(status.as_u16(), &body))
    }

    pub async fn pin(&self, release_id: &str, pinned: bool) -> Result<()> {
        self.call_no_body(
            Method::POST,
            &format!("/releases/{release_id}/pin"),
            Some(json!({"pinned": pinned})),
        )
        .await
    }

    pub async fn list_channels(&self) -> Result<Vec<ChannelInfo>> {
        self.call(Method::GET, "/channels", None).await
    }

    /// Like [`Api::list_channels`], but `None` when the server answers 403: the token is not valid for this project
    /// (another project's token), which `sync` treats as having no token. Every other failure is an error.
    pub async fn list_channels_if_allowed(&self) -> Result<Option<Vec<ChannelInfo>>> {
        let what = "GET /channels";
        let resp = self
            .client
            .get(format!("{}/channels", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .context(what)?;
        if resp.status() == reqwest::StatusCode::FORBIDDEN {
            return Ok(None);
        }
        let resp = check_refusing(resp, what, no_refusal).await?;
        let channels = resp
            .json()
            .await
            .with_context(|| format!("{what}: bad response"))?;
        Ok(Some(channels))
    }

    /// The project's release signing key (base64, as `--public-key` takes it) from `GET /v1/projects/{id}`; `None`
    /// from a server that doesn't send it.
    pub async fn project_public_key(&self) -> Result<Option<String>> {
        let v: Value = self.call(Method::GET, "", None).await?;
        Ok(v.get("public_key")
            .and_then(Value::as_str)
            .map(str::to_string))
    }

    /// Whether the server does `feature`, which an older one would ignore.
    pub async fn has_feature(&self, feature: &str) -> Result<bool> {
        let v: Value = self.call(Method::GET, "", None).await?;
        let all = v.get("features").and_then(Value::as_array);
        Ok(all.is_some_and(|all| all.iter().any(|f| f == feature)))
    }

    /// Which of `shas` the project has no verified copy of: `POST /blobs/missing {"sha256": [...]}` answers
    /// `{"missing": [...]}`. Read-only. `None` from a server without the endpoint (404, 405) or too busy to
    /// answer (429, 5xx), so the caller can say it doesn't know rather than guess or fail.
    pub async fn missing_blobs(&self, shas: &[&str]) -> Result<Option<Vec<String>>> {
        let what = "POST /blobs/missing";
        let resp = self
            .client
            .post(format!("{}/blobs/missing", self.base))
            .bearer_auth(&self.token)
            .json(&json!({ "sha256": shas }))
            .send()
            .await
            .context(what)?;
        if matches!(resp.status().as_u16(), 404 | 405 | 429 | 500..=599) {
            return Ok(None);
        }
        #[derive(Deserialize)]
        struct Missing {
            missing: Vec<String>,
        }
        let m: Missing = check_refusing(resp, what, no_refusal)
            .await?
            .json()
            .await
            .with_context(|| format!("{what}: bad response"))?;
        Ok(Some(m.missing))
    }

    /// `PUT channels/{name}`: 200 set, 202 publishing. Still publishing, or a public release onto a private channel,
    /// is the server's sentence as it is ([`Refused`], see [`channel_refusal`]); other errors keep the usual form.
    /// With `only_forward` the server changes nothing when the channel already has the release, and refuses when it
    /// has one that was published later.
    pub async fn set_channel(
        &self,
        channel: &str,
        release_id: &str,
        only_forward: bool,
    ) -> Result<SetChannel> {
        self.set_channel_expecting(channel, release_id, only_forward, None)
            .await
    }

    /// [`Api::set_channel`], only if the channel's `seq` is still `expected_seq`; else [`ChannelChanged`]. For a server with
    /// that feature ([`Api::has_feature`]): an older one would ignore it. Safe to send again when an answer was lost: a
    /// channel that has the release already is a success.
    pub async fn set_channel_expecting(
        &self,
        channel: &str,
        release_id: &str,
        only_forward: bool,
        expected_seq: Option<u64>,
    ) -> Result<SetChannel> {
        let path = format!("/channels/{channel}");
        let mut body = json!({ "release_id": release_id });
        if only_forward {
            body["only_forward"] = json!(true);
        }
        if let Some(seq) = expected_seq {
            body["expected_seq"] = json!(seq);
        }
        let resp = self
            .send_refusing(Method::PUT, &path, Some(body), channel_refusal)
            .await?;
        let what = format!("PUT {path}: bad response");
        if resp.status() == reqwest::StatusCode::ACCEPTED {
            let p: Publishing = resp.json().await.context(what)?;
            Ok(SetChannel::Publishing {
                channel: p.channel,
                release_id: p.release_id,
            })
        } else {
            Ok(SetChannel::Set(resp.json().await.context(what)?))
        }
    }

    pub async fn launcher_create(
        &self,
        version: &str,
        channel: &str,
        notes: &str,
        platforms: &BTreeMap<String, LauncherPlatform>,
    ) -> Result<LauncherCreated> {
        self.call(
            Method::POST,
            "/launcher-releases",
            Some(json!({
                "version": version,
                "channel": channel,
                "notes": notes,
                "platforms": platforms,
            })),
        )
        .await
    }

    pub async fn launcher_publish(&self, lrid: &str) -> Result<Value> {
        self.call_opt_json(
            Method::POST,
            &format!("/launcher-releases/{lrid}/publish"),
            None,
        )
        .await
    }

    pub async fn launcher_republish(&self, lrid: &str, version: &str) -> Result<Value> {
        self.call_opt_json(
            Method::POST,
            &format!("/launcher-releases/{lrid}/republish"),
            Some(json!({"version": version})),
        )
        .await
    }

    /// Every post, newest first, hidden ones too.
    pub async fn list_news(&self) -> Result<Vec<NewsPost>> {
        self.news(Method::GET, "/news", None).await
    }

    pub async fn add_news(&self, body: &Value) -> Result<NewsSaved> {
        self.news(Method::POST, "/news", Some(body.clone())).await
    }

    /// Changes only the fields in `body`.
    pub async fn change_news(&self, post_id: &str, body: &Value) -> Result<NewsSaved> {
        let path = format!("/news/{post_id}");
        self.news(Method::PATCH, &path, Some(body.clone())).await
    }

    /// Whether the launchers' news was updated too.
    pub async fn delete_news(&self, post_id: &str) -> Result<bool> {
        let path = format!("/news/{post_id}");
        let r: NewsPublished = self.news(Method::DELETE, &path, None).await?;
        Ok(r.published)
    }

    /// Writes the launchers' news again; whether that worked.
    pub async fn publish_news(&self) -> Result<bool> {
        let r: NewsPublished = self.news(Method::POST, "/news/publish", None).await?;
        Ok(r.published)
    }

    /// Uploads a picture (at most 1 MB) and returns what goes in a post's `image`.
    pub async fn upload_news_image(&self, data: Vec<u8>) -> Result<String> {
        #[derive(Deserialize)]
        struct Uploaded {
            url: String,
        }
        let what = "POST /media";
        let resp = self
            .client
            .post(format!("{}/media", self.base))
            .bearer_auth(&self.token)
            .header("content-type", "application/octet-stream")
            .body(data)
            .send()
            .await
            .context(what)?;
        let resp = check_refusing(resp, what, news_refusal).await?;
        let up: Uploaded = (resp.json().await).with_context(|| format!("{what}: bad response"))?;
        Ok(up.url)
    }

    async fn news<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<T> {
        let what = format!("{method} {path}");
        let resp = (self.send_refusing(method, path, body, news_refusal)).await?;
        (resp.json().await).with_context(|| format!("{what}: bad response"))
    }

    pub async fn launcher_list(&self) -> Result<Value> {
        self.call(Method::GET, "/launcher-releases", None).await
    }
}

#[cfg(test)]
mod tests {
    use super::{delete_error, format_detail};

    #[test]
    fn delete_refusals_pass_the_servers_reason_on() {
        let live = r#"{"detail":"release 1.2.0 is live on channel(s) live, beta; move them to another release first"}"#;
        assert_eq!(
            delete_error(409, live).to_string(),
            "can't delete: release 1.2.0 is live on channel(s) live, beta; move them to another release first"
        );
        let pinned = r#"{"detail":"release 1.1.0 is pinned; unpin it first"}"#;
        assert_eq!(
            delete_error(409, pinned).to_string(),
            "can't delete: release 1.1.0 is pinned; unpin it first"
        );
        assert_eq!(
            delete_error(404, r#"{"detail":"release not found"}"#).to_string(),
            "release not found (already deleted?)"
        );
        let other = delete_error(500, "boom").to_string();
        assert!(
            other.contains("HTTP 500") && other.contains("boom"),
            "{other}"
        );
    }

    #[test]
    fn detail_string_list_and_raw() {
        assert_eq!(format_detail(r#"{"detail":"nope"}"#), "nope");
        assert_eq!(
            format_detail(r#"{"detail":[{"path":"a","error":"bad"}]}"#),
            "Some file names can't be published:\n  a: bad"
        );
        // A request the server's model refuses has another shape: shown as it is.
        assert_eq!(
            format_detail(r#"{"detail":[{"loc":["body"],"msg":"bad"}]}"#),
            r#"[{"loc":["body"],"msg":"bad"}]"#
        );
        assert_eq!(format_detail(r#"{"detail":[]}"#), "[]");
        assert_eq!(format_detail("boom\n"), "boom");
    }
}
