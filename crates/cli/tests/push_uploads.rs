//! `ldx push`'s blob uploads against storage that refuses or stumbles: a refusal for good ends the push after a
//! bounded number of requests with a readable error; transient errors and an expired link still recover. Drives the
//! library with `Api::with_base` against a small fake `/v1` and fake storage on a local port.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use ludix_cli::api::{storage_code, Api, StorageRefused};
use ludix_cli::out::Out;
use ludix_cli::push::{push, PushArgs, STEPS, UPLOAD_CONCURRENCY};
use ludix_cli::ui::Session;
use serde_json::{json, Value};

const PID: &str = "prj_test";

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    body: Value,
}

/// An answer: status, extra headers, body.
type Answer = (u16, Vec<(&'static str, String)>, String);

/// Serves every connection with `handler` (one request per connection); returns the base URL and the requests.
fn fake_server(
    handler: impl Fn(&str, &Req) -> Answer + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Req>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, b) = (seen.clone(), base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or_default().to_string();
            let path = parts.next().unwrap_or_default().to_string();
            let mut headers = BTreeMap::new();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).is_err() {
                    break;
                }
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let len: usize = headers
                .get("content-length")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0; len];
            if r.read_exact(&mut body).is_err() {
                continue;
            }
            let req = Req {
                method,
                path,
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            };
            log.lock().unwrap().push(req.clone());
            let (status, extra, payload) = handler(&b, &req);
            let extra: String = extra.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            let resp = format!(
                "HTTP/1.1 {status} X\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    (base, seen)
}

#[derive(Default)]
struct Captured {
    out: Mutex<Vec<String>>,
}

impl Out for Captured {
    fn say(&self, line: &str) {
        self.out.lock().unwrap().push(line.to_string());
    }
    fn warn(&self, _line: &str) {}
}

fn p(path: &str) -> String {
    format!("/v1/projects/{PID}{path}")
}

const ACCESS_DENIED: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>"#;

/// A whole push where every blob is missing. `upload_url(sha, n)` is the link for the n-th (1-based) upload request of
/// that blob; `storage(path, n)` answers the n-th PUT to a storage path.
fn push_server(
    storage: impl Fn(&str, usize) -> (u16, String) + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Req>>>) {
    let counts: Mutex<HashMap<String, usize>> = Mutex::default();
    fake_server(move |base, req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        let json = |status: u16, v: Value| (status, vec![], v.to_string());
        let bump = |key: &str| {
            let mut c = counts.lock().unwrap();
            let n = c.entry(key.to_string()).or_default();
            *n += 1;
            *n
        };
        if m == "GET" && path == p("/channels") {
            json(200, json!([]))
        } else if m == "POST" && path == p("/releases") {
            let missing: Vec<Value> = req.body["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["sha256"].clone())
                .collect();
            json(200, json!({"release_id": "rel_1", "missing": missing}))
        } else if m == "POST" && path.starts_with(&p("/blobs/")) && path.ends_with("/upload") {
            let sha = path.trim_end_matches("/upload").rsplit('/').next().unwrap();
            let n = bump(path);
            json(
                200,
                json!({"kind": "single", "url": format!("{base}/storage/{sha}?link={n}")}),
            )
        } else if m == "PUT" && path.starts_with("/storage/") {
            let n = bump(path);
            let (status, body) = storage(path, n);
            (status, vec![("ETag", "\"etag\"".into())], body)
        } else if m == "POST" && path == p("/releases/rel_1/finalize") {
            json(200, json!({}))
        } else if m == "GET" && path == p("/releases/rel_1") {
            json(
                200,
                json!({"release_id": "rel_1", "version": "1.0.0", "status": "published"}),
            )
        } else {
            json(404, json!({"detail": "not found"}))
        }
    })
}

/// `n` files with different contents, so `n` different blobs.
fn input(n: usize) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..n {
        std::fs::write(
            dir.path().join(format!("file{i:04}.bin")),
            format!("content {i}"),
        )
        .unwrap();
    }
    dir
}

fn args(dir: &tempfile::TempDir) -> PushArgs {
    PushArgs {
        input: dir.path().to_path_buf(),
        version: "1.0.0".into(),
        channel: None,
        private: false,
        config: None,
        notes: None,
        hash_cache: None,
    }
}

fn count(seen: &Arc<Mutex<Vec<Req>>>, pred: impl Fn(&Req) -> bool) -> usize {
    seen.lock().unwrap().iter().filter(|r| pred(r)).count()
}

fn is_upload_request(r: &Req) -> bool {
    r.method == "POST" && r.path.ends_with("/upload")
}

fn is_put(r: &Req) -> bool {
    r.method == "PUT" && r.path.starts_with("/storage/")
}

#[tokio::test]
async fn storage_refusing_every_upload_stops_the_push_after_a_bounded_number_of_requests() {
    const FILES: usize = 300;
    let (base, seen) = push_server(|_, _| (403, ACCESS_DENIED.to_string()));
    let dir = input(FILES);
    let out = Captured::default();
    let err = push(&Api::with_base(&base, PID, "ldx_test"), args(&dir), &out)
        .await
        .unwrap_err();

    let msg = format!("{err:#}");
    assert!(msg.starts_with("could not upload file"), "{msg}");
    assert!(
        msg.ends_with(": the storage refused the upload (HTTP 403, AccessDenied)"),
        "{msg}"
    );
    assert!(!msg.contains('<'), "no storage XML in the message: {msg}");
    let refused = err
        .downcast_ref::<StorageRefused>()
        .expect("a StorageRefused");
    assert_eq!(
        (refused.status, refused.code.as_deref()),
        (403, Some("AccessDenied"))
    );

    // Each blob in flight asks for a link, PUTs (403), asks for a fresh link and PUTs again; then the push stops. A
    // few more blobs may start while the first failure is being handled, but nowhere near all of them.
    let (links, puts) = (count(&seen, is_upload_request), count(&seen, is_put));
    let bound = 4 * UPLOAD_CONCURRENCY;
    assert!(links >= 2 && puts >= 2, "links {links}, puts {puts}");
    assert!(
        links <= bound && puts <= bound,
        "links {links}, puts {puts} for {FILES} files"
    );
    assert_eq!(count(&seen, |r| r.path.ends_with("/finalize")), 0);
}

#[tokio::test]
async fn a_403_gets_one_fresh_link_and_then_succeeds() {
    const FILES: usize = 12;
    // The first link of every blob has "expired"; the second works.
    let (base, seen) = push_server(|path, _| {
        if path.ends_with("?link=1") {
            (403, ACCESS_DENIED.to_string())
        } else {
            (200, String::new())
        }
    });
    let dir = input(FILES);
    let out = Captured::default();
    push(&Api::with_base(&base, PID, "ldx_test"), args(&dir), &out)
        .await
        .unwrap();
    assert_eq!(count(&seen, is_upload_request), 2 * FILES);
    assert_eq!(count(&seen, is_put), 2 * FILES);
    assert_eq!(count(&seen, |r| r.path.ends_with("/finalize")), 1);
}

#[tokio::test]
async fn transient_storage_errors_are_retried_and_the_push_succeeds() {
    const FILES: usize = 6;
    // Every link answers 503, then 500, then takes the upload: put_presigned's three tries.
    let (base, seen) = push_server(|_, n| match n {
        1 => (503, "<Error><Code>SlowDown</Code></Error>".to_string()),
        2 => (500, String::new()),
        _ => (200, String::new()),
    });
    let dir = input(FILES);
    let out = Captured::default();
    push(&Api::with_base(&base, PID, "ldx_test"), args(&dir), &out)
        .await
        .unwrap();
    assert_eq!(
        count(&seen, is_upload_request),
        FILES,
        "no fresh links for transient errors"
    );
    assert_eq!(count(&seen, is_put), 3 * FILES);
    let uploaded = out
        .out
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.starts_with("uploaded "))
        .count();
    assert_eq!(uploaded, FILES);
}

#[tokio::test]
async fn a_storage_error_that_never_clears_names_the_code_without_the_xml() {
    let (base, _) = push_server(|_, _| {
        (503, "<Error><Code>SlowDown</Code><Message>Please reduce your request rate.</Message></Error>".to_string())
    });
    let dir = input(1);
    let out = Captured::default();
    let err = push(&Api::with_base(&base, PID, "ldx_test"), args(&dir), &out)
        .await
        .unwrap_err();
    assert_eq!(
        format!("{err:#}"),
        "could not upload file0000.bin: the storage did not take the upload (HTTP 503, SlowDown)"
    );
}

#[test]
fn storage_codes_come_from_s3_xml_errors_only() {
    assert_eq!(storage_code(ACCESS_DENIED).as_deref(), Some("AccessDenied"));
    assert_eq!(
        storage_code("<Error><Code> SignatureDoesNotMatch </Code></Error>").as_deref(),
        Some("SignatureDoesNotMatch")
    );
    assert_eq!(storage_code(""), None);
    assert_eq!(storage_code("forbidden"), None);
    assert_eq!(storage_code("<Code></Code>"), None);
    assert_eq!(storage_code("<Code>not a code <b></Code>"), None);
}

/// What `ldx push` prints in plain mode (CI logs, redirected output): the lines it always printed, without a line
/// per file unless --verbose. A step that runs longer than a few seconds also prints a progress line
/// ("Upload files: 2 / 3 files, ...") every few seconds; on a slow machine that happens here too, so those are left
/// out of the comparison.
#[tokio::test]
async fn plain_output_of_a_push() {
    fn without_progress(c: Vec<(&'static str, String)>) -> Vec<(&'static str, String)> {
        c.into_iter()
            .filter(|(_, l)| !STEPS.iter().any(|s| l.starts_with(&format!("{s}: "))))
            .collect()
    }
    let (base, _) = push_server(|_, _| (200, String::new()));
    let dir = input(3);
    let session = Session::plain_capture("ldx push 1.0.0", &STEPS, false);
    push(
        &Api::with_base(&base, PID, "ldx_test"),
        args(&dir),
        session.as_ref(),
    )
    .await
    .unwrap();
    session.finish(None);
    let out = |l: &str| ("out", l.to_string());
    assert_eq!(
        without_progress(session.captured()),
        [
            out("scanned 3 files (27 bytes)"),
            out("draft rel_1 created, 3 blob(s) to upload"),
            out("finalizing rel_1 ..."),
            out("status: published"),
            out("release rel_1 version 1.0.0"),
        ]
    );

    let verbose = Session::plain_capture("ldx push 1.0.0", &STEPS, true);
    push(
        &Api::with_base(&base, PID, "ldx_test"),
        args(&dir),
        verbose.as_ref(),
    )
    .await
    .unwrap();
    verbose.finish(None);
    let lines: Vec<String> = without_progress(verbose.captured())
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    assert_eq!(
        lines[..2],
        [
            "scanned 3 files (27 bytes)",
            "draft rel_1 created, 3 blob(s) to upload"
        ]
    );
    let mut files: Vec<&str> = lines[2..5].iter().map(String::as_str).collect();
    files.sort();
    assert_eq!(
        files,
        [
            "uploaded file0000.bin",
            "uploaded file0001.bin",
            "uploaded file0002.bin"
        ]
    );
    assert_eq!(
        lines[5..],
        [
            "finalizing rel_1 ...",
            "status: published",
            "release rel_1 version 1.0.0"
        ]
    );
}

/// A multipart upload whose second part gets a 403 is sent again from part 1 with fresh links; the parts of the
/// failed attempt are not counted twice, so the final progress report is exactly the files' size.
#[tokio::test]
async fn a_retried_multipart_upload_counts_its_bytes_once() {
    let counts: Mutex<HashMap<String, usize>> = Mutex::default();
    let (base, seen) = fake_server(move |base, req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        let json = |status: u16, v: Value| (status, vec![], v.to_string());
        if m == "GET" && path == p("/channels") {
            json(200, json!([]))
        } else if m == "POST" && path == p("/releases") {
            let missing: Vec<Value> = req.body["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["sha256"].clone())
                .collect();
            json(200, json!({"release_id": "rel_1", "missing": missing}))
        } else if m == "POST" && path.ends_with("/upload") {
            let sha = path.trim_end_matches("/upload").rsplit('/').next().unwrap();
            let n = {
                let mut c = counts.lock().unwrap();
                let n = c.entry(path.to_string()).or_default();
                *n += 1;
                *n
            };
            let urls: Vec<String> = (1..=8)
                .map(|i| format!("{base}/storage/{sha}/{n}/{i}"))
                .collect();
            json(
                200,
                json!({"kind": "multipart", "upload_id": "up", "part_size": 4, "part_urls": urls}),
            )
        } else if m == "PUT" && path.starts_with("/storage/") {
            // The first links' second part is refused; everything else is taken.
            let status = if path.ends_with("/1/2") { 403 } else { 200 };
            (
                status,
                vec![("ETag", "\"etag\"".into())],
                ACCESS_DENIED.to_string(),
            )
        } else if m == "POST"
            && (path.ends_with("/complete")
                || path == p("/releases/rel_1/progress")
                || path == p("/releases/rel_1/finalize"))
        {
            json(200, json!({}))
        } else if m == "GET" && path == p("/releases/rel_1") {
            json(
                200,
                json!({"release_id": "rel_1", "version": "1.0.0", "status": "published"}),
            )
        } else {
            json(404, json!({"detail": "not found"}))
        }
    });
    let dir = input(3);
    let total: u64 = (0..3).map(|i| format!("content {i}").len() as u64).sum();
    push(
        &Api::with_base(&base, PID, "ldx_test"),
        args(&dir),
        &Captured::default(),
    )
    .await
    .unwrap();
    let seen = seen.lock().unwrap();
    assert!(
        seen.iter().any(|r| r.path.ends_with("/1/2")),
        "a part was refused"
    );
    let reports: Vec<u64> = seen
        .iter()
        .filter(|r| r.path == p("/releases/rel_1/progress"))
        .map(|r| r.body["uploaded_bytes"].as_u64().unwrap())
        .collect();
    assert_eq!(reports.last(), Some(&total), "{reports:?}");
    assert!(reports.iter().all(|&n| n <= total), "{reports:?}");
}

/// A push against a server with the batch link endpoint: links come many at a time, a blob the server already holds
/// is not uploaded, and one too large for a single PUT goes to the per-blob endpoint.
#[tokio::test]
async fn links_come_in_batches_from_a_server_that_has_the_endpoint() {
    // More files than one batch and far more than the uploads at once: links are asked while blobs wait for their
    // memory, not for an upload slot, so batches fill up (with a slot per link request they held about 2 links).
    const FILES: usize = 250;
    let dir = input(FILES);
    let sha = |i: usize| {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(format!("content {i}").as_bytes()))
    };
    let (stored, single) = (sha(3), sha(7));
    let (s2, g2) = (stored.clone(), single.clone());
    let (base, seen) = fake_server(move |base, req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        let json = |status: u16, v: Value| (status, vec![], v.to_string());
        if m == "GET" && path == p("/channels") {
            json(200, json!([]))
        } else if m == "POST" && path == p("/releases") {
            let missing: Vec<Value> = req.body["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["sha256"].clone())
                .collect();
            json(200, json!({"release_id": "rel_1", "missing": missing}))
        } else if m == "POST" && path == p("/releases/rel_1/upload-links") {
            let links: Vec<Value> = req.body["blobs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| {
                    let sha = b["sha256"].as_str().unwrap();
                    assert!(b["stored_size"].as_u64().is_some() && b["encoding"].is_string());
                    if sha == s2 {
                        json!({"sha256": sha, "status": "stored"})
                    } else if sha == g2 {
                        json!({"sha256": sha, "status": "use_single"})
                    } else {
                        json!({"sha256": sha, "status": "upload", "kind": "single", "url": format!("{base}/storage/{sha}")})
                    }
                })
                .collect();
            json(200, json!({ "links": links }))
        } else if m == "POST" && path.ends_with("/upload") {
            let sha = path.trim_end_matches("/upload").rsplit('/').next().unwrap();
            json(
                200,
                json!({"kind": "single", "url": format!("{base}/storage/{sha}")}),
            )
        } else if m == "PUT" && path.starts_with("/storage/") {
            (200, vec![("ETag", "\"e\"".into())], String::new())
        } else if m == "POST" && path == p("/releases/rel_1/finalize") {
            json(200, json!({}))
        } else if m == "GET" && path == p("/releases/rel_1") {
            json(
                200,
                json!({"release_id": "rel_1", "version": "1.0.0", "status": "published"}),
            )
        } else {
            json(404, json!({"detail": "not found"}))
        }
    });
    let out = Captured::default();
    push(&Api::with_base(&base, PID, "ldx_test"), args(&dir), &out)
        .await
        .unwrap();
    let batches = count(&seen, |r| r.path.ends_with("/upload-links"));
    assert!(
        (3..=12).contains(&batches),
        "{batches} batch requests for {FILES} files"
    );
    let singles: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|r| is_upload_request(r))
        .map(|r| r.path.clone())
        .collect();
    assert_eq!(singles, vec![p(&format!("/blobs/{single}/upload"))]);
    assert_eq!(
        count(&seen, is_put),
        FILES - 1,
        "every blob but the stored one"
    );
    assert_eq!(count(&seen, |r| r.path == format!("/storage/{stored}")), 0);
}

/// A batch the server refuses as a whole (here: over the plan's limits) ends the push with the server's sentence.
#[tokio::test]
async fn a_refused_batch_ends_the_push_with_the_servers_sentence() {
    let dir = input(5);
    let (base, seen) = fake_server(move |_, req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        let json = |status: u16, v: Value| (status, vec![], v.to_string());
        if m == "GET" && path == p("/channels") {
            json(200, json!([]))
        } else if m == "POST" && path == p("/releases") {
            let missing: Vec<Value> = req.body["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["sha256"].clone())
                .collect();
            json(200, json!({"release_id": "rel_1", "missing": missing}))
        } else if m == "POST" && path == p("/releases/rel_1/upload-links") {
            (
                409,
                vec![("X-Ludix-Code", "over_limits".into())],
                json!({"detail": "This release is over your plan's storage."}).to_string(),
            )
        } else {
            json(404, json!({"detail": "not found"}))
        }
    });
    let out = Captured::default();
    let err = push(&Api::with_base(&base, PID, "ldx_test"), args(&dir), &out)
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("over your plan's storage"),
        "{err:#}"
    );
    assert_eq!(count(&seen, is_upload_request), 0, "no per-blob fallback");
    assert_eq!(count(&seen, is_put), 0);
}

/// Files with the same content are one blob: asked for once even when the server's missing list repeats it, since
/// the batch endpoint refuses a hash listed twice in one call (422 duplicate_blob).
#[tokio::test]
async fn a_blob_held_by_two_files_is_asked_for_once() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.bin", "b.bin", "c.bin"] {
        std::fs::write(dir.path().join(name), "same content").unwrap();
    }
    std::fs::write(dir.path().join("d.bin"), "other content").unwrap();
    let (base, seen) = fake_server(move |base, req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        let json = |status: u16, v: Value| (status, vec![], v.to_string());
        if m == "GET" && path == p("/channels") {
            json(200, json!([]))
        } else if m == "POST" && path == p("/releases") {
            // One entry per file, as a server that doesn't dedupe might answer.
            let missing: Vec<Value> = req.body["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["sha256"].clone())
                .collect();
            json(200, json!({"release_id": "rel_1", "missing": missing}))
        } else if m == "POST" && path == p("/releases/rel_1/upload-links") {
            let blobs = req.body["blobs"].as_array().unwrap();
            let mut shas: Vec<&str> = blobs
                .iter()
                .map(|b| b["sha256"].as_str().unwrap())
                .collect();
            shas.sort();
            if shas.windows(2).any(|w| w[0] == w[1]) {
                return (
                    422,
                    vec![("X-Ludix-Code", "duplicate_blob".into())],
                    json!({"detail": "listed twice"}).to_string(),
                );
            }
            let links: Vec<Value> = shas
                .iter()
                .map(|sha| json!({"sha256": sha, "status": "upload", "kind": "single", "url": format!("{base}/storage/{sha}")}))
                .collect();
            json(200, json!({ "links": links }))
        } else if m == "PUT" && path.starts_with("/storage/") {
            (200, vec![("ETag", "\"e\"".into())], String::new())
        } else if m == "POST"
            && (path == p("/releases/rel_1/finalize") || path == p("/releases/rel_1/progress"))
        {
            json(200, json!({}))
        } else if m == "GET" && path == p("/releases/rel_1") {
            json(
                200,
                json!({"release_id": "rel_1", "version": "1.0.0", "status": "published"}),
            )
        } else {
            json(404, json!({"detail": "not found"}))
        }
    });
    push(
        &Api::with_base(&base, PID, "ldx_test"),
        args(&dir),
        &Captured::default(),
    )
    .await
    .unwrap();
    assert_eq!(count(&seen, is_put), 2, "one upload per blob");
    let asked: usize = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.path.ends_with("/upload-links"))
        .map(|r| r.body["blobs"].as_array().unwrap().len())
        .sum();
    assert_eq!(asked, 2, "each blob asked for once");
}
