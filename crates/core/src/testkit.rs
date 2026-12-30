//! Test helpers: publish signed releases in the spec 5.1 layout to a local
//! directory, and run `sync` against an injected filesystem.
//!
//! Helpers panic on I/O errors; they are for tests only.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::blob;
use crate::hash::sha256_bytes;
use crate::links::LinkEntry;
use crate::model::{BlobInfo, FileEntry, Manifest, Pointer, Policy, SystemEntry};
use crate::sign::SigningKey;
use crate::sync::{Remote, SyncEvent, SyncOptions, SyncOutcome};
use crate::CoreError;

pub use crate::fsio::{Fs, RealFs};

pub mod bench;

const TIMESTAMP: &str = "2026-12-01T00:00:00Z";

/// `sync` with a caller-supplied filesystem (e.g. one that simulates a locked file).
pub async fn sync_with_fs(
    remote: &Remote,
    install: &Path,
    opts: &SyncOptions,
    fs: Arc<dyn Fs>,
    on_event: impl Fn(SyncEvent) + Send + Sync,
) -> Result<SyncOutcome, CoreError> {
    crate::sync::sync_with_fs(remote, install, opts, fs, on_event).await
}

/// Options that sync the Windows build, whatever system runs the test.
pub fn windows_options(channel: impl Into<String>) -> SyncOptions {
    let mut opts = SyncOptions::new(channel);
    opts.system = Some(crate::system::WINDOWS.into());
    opts
}

/// One system's build for [`publish_systems`]. `exec` and `preserve` name some of `files`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TestBuild<'a> {
    pub system: &'a str,
    pub version: &'a str,
    pub files: &'a [(&'a str, &'a [u8])],
    pub exec: &'a [&'a str],
    pub preserve: &'a [&'a str],
    pub links: &'a [(&'a str, &'a str)],
    pub remove: &'a [&'a str],
}

/// Points `channel` at `builds`, each a release of its own version (`rel_<version>`), as the server does: per-system
/// manifests, a `systems` map unless there is only Windows, and format 2 without Windows.
pub fn publish_systems(
    root: &Path,
    key: &SigningKey,
    project_id: &str,
    channel: &str,
    seq: u64,
    builds: &[TestBuild],
) {
    let dir = project_dir(root, project_id);
    let mut systems = std::collections::BTreeMap::new();
    for b in builds {
        let release_id = format!("rel_{}", b.version);
        let windows = b.system == crate::system::WINDOWS;
        let files = b.files.iter().map(|(path, data)| {
            let (sha256, blob) = put_blob_info(root, project_id, data);
            FileEntry {
                path: (*path).into(),
                size: data.len() as u64,
                sha256,
                blob,
                policy: if b.preserve.contains(path) {
                    Policy::Preserve
                } else {
                    Policy::Managed
                },
                exec: b.exec.contains(path),
            }
        });
        let links = b.links.iter().map(|(path, target)| LinkEntry {
            path: (*path).into(),
            target: (*target).into(),
        });
        let manifest = Manifest {
            schema: 1,
            project_id: project_id.into(),
            release_id: release_id.clone(),
            version: b.version.into(),
            created_at: TIMESTAMP.into(),
            files: files.collect(),
            remove: b.remove.iter().map(|r| (*r).into()).collect(),
            system: (!windows).then(|| b.system.into()),
            links: links.collect(),
        };
        let bytes = serde_json::to_vec_pretty(&manifest).expect("serialize manifest");
        let name = if windows {
            format!("{release_id}.json")
        } else {
            format!("{release_id}.{}.json", b.system)
        };
        write_signed(&dir.join("releases").join(name), key, &bytes);
        let entry = SystemEntry {
            release_id,
            version: b.version.into(),
            manifest_sha256: sha256_bytes(&bytes),
        };
        systems.insert(b.system.to_string(), entry);
    }
    let windows = systems.get(crate::system::WINDOWS);
    let shown = windows
        .or(systems.values().next())
        .expect("a build")
        .clone();
    let pointer = Pointer {
        schema: if windows.is_some() { 1 } else { 2 },
        project_id: project_id.into(),
        channel: channel.into(),
        seq,
        release_id: shown.release_id,
        version: shown.version,
        manifest_sha256: shown.manifest_sha256,
        published_at: TIMESTAMP.into(),
        systems: (windows.is_none() || systems.len() > 1).then_some(systems),
    };
    write_signed(
        &dir.join("channels").join(format!("{channel}.json")),
        key,
        &serde_json::to_vec(&pointer).expect("serialize pointer"),
    );
}

fn project_dir(root: &Path, project_id: &str) -> PathBuf {
    root.join("p").join(project_id)
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().expect("path has a parent")).expect("create dir");
    fs::write(path, data).expect("write file");
}

fn write_signed(path: &Path, key: &SigningKey, data: &[u8]) {
    write(path, data);
    let mut sig = path.as_os_str().to_os_string();
    sig.push(".sig");
    write(Path::new(&sig), key.sign(data).as_bytes());
}

/// Stores `data` as `blobs/{sha256}` (zstd when smaller); returns the sha256.
pub fn put_blob(root: &Path, project_id: &str, data: &[u8]) -> String {
    put_blob_info(root, project_id, data).0
}

fn put_blob_info(root: &Path, project_id: &str, data: &[u8]) -> (String, BlobInfo) {
    let sha = sha256_bytes(data);
    let (encoding, stored) = blob::encode(data);
    write(
        &project_dir(root, project_id).join("blobs").join(&sha),
        &stored,
    );
    let info = BlobInfo {
        encoding,
        size: stored.len() as u64,
    };
    (sha, info)
}

/// Writes `manifest` verbatim as release `release_id` (signed) and points
/// `channel` at it with `seq` (signed). The manifest bytes are not validated.
#[allow(clippy::too_many_arguments)]
pub fn publish_raw(
    root: &Path,
    key: &SigningKey,
    project_id: &str,
    channel: &str,
    seq: u64,
    release_id: &str,
    version: &str,
    manifest: &[u8],
) {
    let dir = project_dir(root, project_id);
    write_signed(
        &dir.join("releases").join(format!("{release_id}.json")),
        key,
        manifest,
    );
    let pointer = Pointer {
        schema: 1,
        project_id: project_id.into(),
        channel: channel.into(),
        seq,
        release_id: release_id.into(),
        version: version.into(),
        manifest_sha256: sha256_bytes(manifest),
        published_at: TIMESTAMP.into(),
        systems: None,
    };
    write_signed(
        &dir.join("channels").join(format!("{channel}.json")),
        key,
        &serde_json::to_vec(&pointer).expect("serialize pointer"),
    );
}

/// Publishes a release with `files` and `remove`, and points `channel` at it.
/// The release id is derived from the content, so republishing identical
/// content yields the same release (byte-identical manifest). Returns the id.
#[allow(clippy::too_many_arguments)]
pub fn publish_dir(
    root: &Path,
    key: &SigningKey,
    project_id: &str,
    channel: &str,
    seq: u64,
    version: &str,
    files: &[(&str, &[u8], Policy)],
    remove: &[&str],
) -> String {
    let entries: Vec<FileEntry> = files
        .iter()
        .map(|(path, data, policy)| {
            let (sha256, blob) = put_blob_info(root, project_id, data);
            FileEntry {
                path: (*path).into(),
                size: data.len() as u64,
                sha256,
                blob,
                policy: *policy,
                exec: false,
            }
        })
        .collect();
    let remove: Vec<String> = remove.iter().map(|r| (*r).into()).collect();
    let identity =
        serde_json::to_vec(&(project_id, version, &entries, &remove)).expect("serialize identity");
    let release_id = format!("rel_{}", &sha256_bytes(&identity)[..16]);
    let manifest = Manifest {
        schema: 1,
        project_id: project_id.into(),
        release_id: release_id.clone(),
        version: version.into(),
        created_at: TIMESTAMP.into(),
        files: entries,
        remove,
        system: None,
        links: Vec::new(),
    };
    let bytes = serde_json::to_vec_pretty(&manifest).expect("serialize manifest");
    publish_raw(
        root,
        key,
        project_id,
        channel,
        seq,
        &release_id,
        version,
        &bytes,
    );
    release_id
}

// ---------------------------------------------------------------------------
// Fake `/play/v1` player API
// ---------------------------------------------------------------------------

/// Which of the fake's two listeners a request reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeHost {
    /// The API host: `/play/v1/...`.
    Api,
    /// The blob host (a stand-in for the vault store and the public CDN): blob URLs only.
    Blob,
}

/// One request the fake saw. `headers` has lowercase names.
#[derive(Debug, Clone)]
pub struct FakeRequest {
    pub host: FakeHost,
    pub method: String,
    /// Path with any query string.
    pub path: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
}

struct FakeState {
    root: PathBuf,
    requests: Vec<FakeRequest>,
    url_batches: Vec<(String, Vec<String>)>,
    expires_in: u64,
    /// URLs issued with a lower generation answer 403.
    generation: u64,
    public: std::collections::HashSet<String>,
    deny: Option<String>,
    refuse_vault: bool,
    redirect_api: bool,
    /// Vault URLs carry a presigned-style query (`X-Amz-...`).
    presign: bool,
    /// The blob host closes every connection without an answer.
    drop_blobs: bool,
    blob_port: u16,
    /// What `GET /v1/projects/<pid>/channels` answers (`ldx` reads the list first); `None` answers 404.
    channel_list: Option<(&'static str, serde_json::Value)>,
}

/// A local stand-in for the server's `/play/v1` routes plus the blob host.
///
/// `root` is a directory in the spec 5.1 layout (as written by `publish_dir`); the API serves
/// `/play/v1/p/...` from it, and `/urls` answers with URLs on a second listener (a different
/// host:port from the API) that serves the blobs. Every request is recorded. Dropping it stops both.
pub struct FakePlayApi {
    /// Base URL of the API host, e.g. `http://127.0.0.1:4000`.
    pub api: reqwest::Url,
    state: Arc<std::sync::Mutex<FakeState>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakePlayApi {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl FakePlayApi {
    pub async fn start(root: &Path) -> FakePlayApi {
        let api_l = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind api");
        let blob_l = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind blobs");
        let api_port = api_l.local_addr().expect("api addr").port();
        let blob_port = blob_l.local_addr().expect("blob addr").port();
        let state = Arc::new(std::sync::Mutex::new(FakeState {
            root: root.to_path_buf(),
            requests: Vec::new(),
            url_batches: Vec::new(),
            expires_in: 900,
            generation: 0,
            public: Default::default(),
            deny: None,
            refuse_vault: false,
            redirect_api: false,
            presign: false,
            drop_blobs: false,
            blob_port,
            channel_list: None,
        }));
        let mut tasks = Vec::new();
        for (listener, host) in [(api_l, FakeHost::Api), (blob_l, FakeHost::Blob)] {
            let state = state.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    let Ok((sock, _)) = listener.accept().await else {
                        return;
                    };
                    let state = state.clone();
                    tokio::spawn(async move {
                        let _ = fake_connection(sock, host, state).await;
                    });
                }
            }));
        }
        FakePlayApi {
            api: reqwest::Url::parse(&format!("http://127.0.0.1:{api_port}")).expect("api url"),
            state,
            tasks,
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().expect("fake state")
    }

    /// Every request seen so far, in arrival order.
    pub fn requests(&self) -> Vec<FakeRequest> {
        self.st().requests.clone()
    }

    /// `(release_id, shas)` of every `/urls` call, in order.
    pub fn url_batches(&self) -> Vec<(String, Vec<String>)> {
        self.st().url_batches.clone()
    }

    /// The `expires_in` the next `/urls` answers carry (default 900).
    pub fn set_expires_in(&self, secs: u64) {
        self.st().expires_in = secs;
    }

    /// Every URL issued so far starts answering 403; new `/urls` calls issue working ones.
    pub fn expire_issued_urls(&self) {
        self.st().generation += 1;
    }

    /// `/urls` answers this blob with a public-CDN style URL (`/cdn/p/<pid>/blobs/<sha>`).
    pub fn make_public(&self, sha: &str) {
        self.st().public.insert(sha.to_string());
    }

    /// Vault blob URLs answer 403 whatever their age (a refresh then fails too).
    pub fn refuse_vault_blobs(&self, on: bool) {
        self.st().refuse_vault = on;
    }

    /// Every API GET answers a 302 to the blob host (to check redirects are not followed with credentials).
    pub fn redirect_api_to_blob_host(&self, on: bool) {
        self.st().redirect_api = on;
    }

    /// Vault URLs issued from now on end in a presigned-style query
    /// (`?X-Amz-Credential=...&X-Amz-Signature=...`), as a real store's do.
    pub fn presign_vault_urls(&self, on: bool) {
        self.st().presign = on;
    }

    /// The blob host closes every connection without answering (a send error on the client).
    pub fn drop_blob_connections(&self, on: bool) {
        self.st().drop_blobs = on;
    }

    /// `GET /v1/projects/<pid>/channels` on the API host answers `status` with `body` (the management API's channel
    /// list `ldx` reads before a sync); `None` (the default) answers 404. Panics on a status the fake can't send
    /// (200, 401, 403, 404 and 500 are supported).
    pub fn set_channel_list(&self, answer: Option<(u16, serde_json::Value)>) {
        let answer = answer.map(|(status, body)| {
            let line = match status {
                200 => "200 OK",
                401 => "401 Unauthorized",
                403 => "403 Forbidden",
                404 => "404 Not Found",
                500 => "500 Internal Server Error",
                other => panic!("FakePlayApi::set_channel_list: unsupported status {other}"),
            };
            (line, body)
        });
        self.st().channel_list = answer;
    }

    /// Every API request answers 401 `{code}` (or works again with `None`).
    pub fn deny(&self, code: Option<&str>) {
        self.st().deny = code.map(str::to_string);
    }
}

async fn fake_connection(
    mut sock: tokio::net::TcpStream,
    host: FakeHost,
    state: Arc<std::sync::Mutex<FakeState>>,
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = Vec::new();
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let mut chunk = [0u8; 4096];
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (method, path) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let headers: std::collections::BTreeMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let mut chunk = [0u8; 4096];
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let req = FakeRequest {
        host,
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).to_string(),
    };
    let dropped = host == FakeHost::Blob && state.lock().expect("fake state").drop_blobs;
    if dropped {
        state.lock().expect("fake state").requests.push(req);
        // No answer at all: the client sees the connection close.
        return Ok(());
    }
    let (status, content_type, payload) = fake_route(&state, &req);
    state.lock().expect("fake state").requests.push(req);
    // A 302's payload is its Location.
    let location = if status.starts_with("302") {
        format!("Location: {}\r\n", String::from_utf8_lossy(&payload))
    } else {
        String::new()
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    sock.write_all(resp.as_bytes()).await?;
    sock.write_all(&payload).await?;
    sock.shutdown().await
}

fn json_reply(status: &'static str, v: serde_json::Value) -> (&'static str, &'static str, Vec<u8>) {
    (status, "application/json", v.to_string().into_bytes())
}

fn file_reply(path: &Path) -> (&'static str, &'static str, Vec<u8>) {
    match fs::read(path) {
        Ok(b) => ("200 OK", "application/octet-stream", b),
        Err(_) => json_reply("404 Not Found", serde_json::json!({"code": "not_found"})),
    }
}

fn rel_path(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return None;
    }
    Some(rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s)))
}

fn fake_route(
    state: &Arc<std::sync::Mutex<FakeState>>,
    req: &FakeRequest,
) -> (&'static str, &'static str, Vec<u8>) {
    let mut s = state.lock().expect("fake state");
    let path = req.path.split('?').next().unwrap_or("");
    match req.host {
        FakeHost::Api => {
            let parts: Vec<&str> = path.split('/').collect();
            if let (["", "v1", "projects", _pid, "channels"], "GET", Some((status, body))) =
                (&parts[..], req.method.as_str(), &s.channel_list)
            {
                return json_reply(status, body.clone());
            }
            let Some(rel) = path.strip_prefix("/play/v1/") else {
                return json_reply("404 Not Found", serde_json::json!({"code": "not_found"}));
            };
            if s.redirect_api && req.method == "GET" {
                let to = format!("http://127.0.0.1:{}/cdn/{rel}", s.blob_port);
                return ("302 Found", "text/plain", to.into_bytes());
            }
            if let Some(code) = &s.deny {
                return json_reply("401 Unauthorized", serde_json::json!({"code": code}));
            }
            if req.method == "POST" {
                // POST /play/v1/p/<pid>/channels/<ch>/urls
                let parts: Vec<&str> = rel.split('/').collect();
                if let ["p", pid, "channels", _ch, "urls"] = parts[..] {
                    let body: serde_json::Value =
                        serde_json::from_str(&req.body).unwrap_or_default();
                    let release = body["release_id"].as_str().unwrap_or("").to_string();
                    let shas: Vec<String> = body["blobs"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    s.url_batches.push((release, shas.clone()));
                    if shas.len() > 500 {
                        return json_reply(
                            "400 Bad Request",
                            serde_json::json!({"code": "too_many", "message": "Too many files at once."}),
                        );
                    }
                    let mut urls = serde_json::Map::new();
                    for sha in &shas {
                        let exists = rel_path(&s.root, &format!("p/{pid}/blobs/{sha}"))
                            .is_some_and(|p| p.is_file());
                        if !exists {
                            return json_reply(
                                "400 Bad Request",
                                serde_json::json!({"code": "unknown_blob", "message": "That file is not part of this version."}),
                            );
                        }
                        let url = if s.public.contains(sha) {
                            format!("http://127.0.0.1:{}/cdn/p/{pid}/blobs/{sha}", s.blob_port)
                        } else {
                            let query = if s.presign {
                                "?X-Amz-Credential=AKIATESTKEY&X-Amz-Signature=presigned0secret"
                            } else {
                                ""
                            };
                            format!(
                                "http://127.0.0.1:{}/v/{}/{pid}/{sha}{query}",
                                s.blob_port, s.generation
                            )
                        };
                        urls.insert(sha.clone(), url.into());
                    }
                    return json_reply(
                        "200 OK",
                        serde_json::json!({"urls": urls, "expires_in": s.expires_in}),
                    );
                }
                return json_reply("404 Not Found", serde_json::json!({"code": "not_found"}));
            }
            match rel_path(&s.root, rel) {
                Some(p) if rel.starts_with("p/") => file_reply(&p),
                _ => json_reply("404 Not Found", serde_json::json!({"code": "not_found"})),
            }
        }
        FakeHost::Blob => {
            // /v/<generation>/<pid>/<sha> (vault) or /cdn/p/<pid>/blobs/<sha> (public)
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            match parts[..] {
                ["v", generation, pid, sha] => {
                    if s.refuse_vault || generation.parse::<u64>().ok() != Some(s.generation) {
                        return ("403 Forbidden", "text/plain", b"expired".to_vec());
                    }
                    rel_path(&s.root, &format!("p/{pid}/blobs/{sha}"))
                        .map_or(("404 Not Found", "text/plain", vec![]), |p| file_reply(&p))
                }
                ["cdn", "p", pid, "blobs", sha] => {
                    rel_path(&s.root, &format!("p/{pid}/blobs/{sha}"))
                        .map_or(("404 Not Found", "text/plain", vec![]), |p| file_reply(&p))
                }
                _ => ("404 Not Found", "text/plain", vec![]),
            }
        }
    }
}
