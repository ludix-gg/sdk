//! ldx 0.6 private channels: what `push` sends, the hint, the channel list, and `channels set` on 202/409/426.
//! `ldx`'s API URL is a build-time constant, so these drive the library with `Api::with_base` against a small fake
//! `/v1` on a local port.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use assert_cmd::Command;
use ludix_cli::api::{Api, ChannelInfo};
use ludix_cli::channels::{channel_line, set_channel_and_wait, Wait};
use ludix_cli::out::Out;
use ludix_cli::push::{push, PushArgs, PUBLIC_HINT};
use serde_json::{json, Value};

const PID: &str = "prj_test";
const HINT: &str = "This release is public. Use --private to keep it for testers.";

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    body: Value,
}

/// An answer: status, extra headers, JSON body.
type Answer = (u16, Vec<(&'static str, String)>, String);
type Handler = dyn Fn(&Req) -> Answer + Send + Sync;

/// Serves every connection with `handler` (one request per connection); returns the base URL and the requests.
fn fake_api(
    handler: impl Fn(&Req) -> (u16, String) + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Req>>>) {
    fake_api_with_headers(move |req| {
        let (status, body) = handler(req);
        (status, vec![], body)
    })
}

/// [`fake_api`] whose answers can carry headers (`X-Ludix-Code`).
fn fake_api_with_headers(
    handler: impl Fn(&Req) -> Answer + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Req>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let handler: Arc<Handler> = Arc::new(handler);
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
                r.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
            let len: usize = headers
                .get("content-length")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let req = Req {
                method,
                path,
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            };
            log.lock().unwrap().push(req.clone());
            let (status, extra, payload) = handler(&req);
            let extra: String = extra.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            let resp = format!(
                "HTTP/1.1 {status} X\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    (base, seen)
}

/// Lines `push` and `channels set` would print, kept for the test.
#[derive(Default)]
struct Captured {
    out: Mutex<Vec<String>>,
    err: Mutex<Vec<String>>,
}

impl Out for Captured {
    fn say(&self, line: &str) {
        self.out.lock().unwrap().push(line.to_string());
    }
    fn warn(&self, line: &str) {
        self.err.lock().unwrap().push(line.to_string());
    }
}

impl Captured {
    fn out(&self) -> Vec<String> {
        self.out.lock().unwrap().clone()
    }
    fn err(&self) -> Vec<String> {
        self.err.lock().unwrap().clone()
    }
}

fn p(path: &str) -> String {
    format!("/v1/projects/{PID}{path}")
}

fn release(rid: &str, extra: Value) -> String {
    let mut r = json!({"release_id": rid, "version": "1.0.0", "status": "published"});
    if let Value::Object(m) = extra {
        for (k, v) in m {
            r[k] = v;
        }
    }
    r.to_string()
}

/// A server for a whole push: `channels` is the list, the draft answers `draft`, everything else succeeds.
fn push_server(channels: Value, draft: (u16, String)) -> (String, Arc<Mutex<Vec<Req>>>) {
    fake_api(move |req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        if m == "GET" && path == p("/channels") {
            (200, channels.to_string())
        } else if m == "POST" && path == p("/releases") {
            draft.clone()
        } else if m == "POST" && path == p("/releases/rel_1/finalize") {
            (200, "{}".into())
        } else if m == "GET" && path == p("/releases/rel_1") {
            (200, release("rel_1", json!({})))
        } else if m == "PUT" && path.starts_with(&p("/channels/")) {
            let ch = path.rsplit('/').next().unwrap();
            (
                200,
                json!({"channel": ch, "seq": 2, "release_id": "rel_1"}).to_string(),
            )
        } else {
            (404, json!({"detail": "not found"}).to_string())
        }
    })
}

fn draft_ok() -> (u16, String) {
    (
        200,
        json!({"release_id": "rel_1", "missing": []}).to_string(),
    )
}

fn input() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.exe"), b"game").unwrap();
    dir
}

fn args(dir: &tempfile::TempDir, channel: Option<&str>, private: bool) -> PushArgs {
    PushArgs {
        input: dir.path().into(),
        version: "1.0.0".into(),
        channel: channel.map(str::to_string),
        private,
        part: false,
        config: None,
        notes: None,
        hash_cache: None,
    }
}

fn draft_body(seen: &Arc<Mutex<Vec<Req>>>) -> Value {
    seen.lock()
        .unwrap()
        .iter()
        .find(|r| r.method == "POST" && r.path == p("/releases"))
        .expect("a draft was sent")
        .body
        .clone()
}

fn api(base: &str) -> Api {
    Api::with_base(base, PID, "ldx_test")
}

fn with_private_beta() -> Value {
    json!([
        {"name": "live", "seq": 1, "release_id": "rel_0", "version": "0.9.0", "private": false, "label": null},
        {"name": "beta", "seq": 1, "release_id": "rel_0", "version": "0.9.0", "private": true, "label": "Beta"}
    ])
}

fn only_public() -> Value {
    json!([
        {"name": "live", "seq": 1, "release_id": "rel_0", "version": "0.9.0", "private": false, "label": null}
    ])
}

#[tokio::test]
async fn push_to_private_channel_sends_private_true() {
    let (base, seen) = push_server(with_private_beta(), draft_ok());
    let dir = input();
    let out = Captured::default();
    push(&api(&base), args(&dir, Some("beta"), false), &out)
        .await
        .unwrap();
    let body = draft_body(&seen);
    assert_eq!(body["private"], json!(true), "{body}");
    assert_eq!(body["channel"], json!("beta"), "{body}");
    assert!(
        out.err().is_empty(),
        "no hint for a private release: {:?}",
        out.err()
    );
    // The list was read before the draft.
    let order: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    let list = order
        .iter()
        .position(|r| r == &format!("GET {}", p("/channels")));
    let draft = order
        .iter()
        .position(|r| r == &format!("POST {}", p("/releases")));
    assert!(list.unwrap() < draft.unwrap(), "{order:?}");
}

#[tokio::test]
async fn push_to_public_channel_sends_private_false_and_channel() {
    let (base, seen) = push_server(only_public(), draft_ok());
    let dir = input();
    push(
        &api(&base),
        args(&dir, Some("live"), false),
        &Captured::default(),
    )
    .await
    .unwrap();
    let body = draft_body(&seen);
    assert_eq!(body["private"], json!(false), "{body}");
    assert_eq!(body["channel"], json!("live"), "{body}");
}

#[tokio::test]
async fn push_to_a_new_channel_sends_its_name() {
    let (base, seen) = push_server(only_public(), draft_ok());
    let dir = input();
    push(
        &api(&base),
        args(&dir, Some("qa"), false),
        &Captured::default(),
    )
    .await
    .unwrap();
    let body = draft_body(&seen);
    assert_eq!(body["private"], json!(false), "{body}");
    assert_eq!(body["channel"], json!("qa"), "{body}");
}

#[tokio::test]
async fn push_private_flag_without_channel() {
    let (base, seen) = push_server(with_private_beta(), draft_ok());
    let dir = input();
    let out = Captured::default();
    push(&api(&base), args(&dir, None, true), &out)
        .await
        .unwrap();
    let body = draft_body(&seen);
    assert_eq!(body["private"], json!(true), "{body}");
    assert!(body.get("channel").is_none(), "{body}");
    assert!(out.err().is_empty(), "{:?}", out.err());
    assert!(
        !seen.lock().unwrap().iter().any(|r| r.method == "PUT"),
        "no channel is set"
    );
}

#[tokio::test]
async fn push_without_channel_sends_private_false_and_no_channel() {
    let (base, seen) = push_server(only_public(), draft_ok());
    let dir = input();
    push(&api(&base), args(&dir, None, false), &Captured::default())
        .await
        .unwrap();
    let body = draft_body(&seen);
    assert_eq!(body["private"], json!(false), "{body}");
    assert!(body.get("channel").is_none(), "{body}");
}

#[test]
fn push_private_with_channel_is_refused_by_clap() {
    let dir = input();
    let out = Command::cargo_bin("ldx")
        .unwrap()
        .env("LUDIX_PROJECT", PID)
        .env("LUDIX_TOKEN", "ldx_not_a_real_token")
        .arg("push")
        .arg(dir.path())
        .args(["--version", "1.0.0", "--channel", "beta", "--private"])
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "clap's usage error");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("cannot be used with"), "{stderr}");
}

#[tokio::test]
async fn push_public_in_project_with_private_channels_prints_hint() {
    assert_eq!(PUBLIC_HINT, HINT);
    let (base, _) = push_server(with_private_beta(), draft_ok());
    let dir = input();
    let out = Captured::default();
    push(&api(&base), args(&dir, Some("live"), false), &out)
        .await
        .unwrap();
    assert_eq!(out.err(), [HINT]);
}

#[tokio::test]
async fn push_public_in_project_without_private_channels_prints_no_hint() {
    let (base, _) = push_server(only_public(), draft_ok());
    let dir = input();
    let out = Captured::default();
    push(&api(&base), args(&dir, Some("live"), false), &out)
        .await
        .unwrap();
    assert!(out.err().is_empty(), "{:?}", out.err());
}

#[tokio::test]
async fn push_fails_when_the_channel_list_cannot_be_read() {
    let (base, seen) = fake_api(|_| (500, json!({"detail": "boom"}).to_string()));
    let dir = input();
    let err = push(
        &api(&base),
        args(&dir, Some("beta"), false),
        &Captured::default(),
    )
    .await
    .unwrap_err();
    assert!(format!("{err:#}").contains("HTTP 500"), "{err:#}");
    assert!(
        !seen.lock().unwrap().iter().any(|r| r.method == "POST"),
        "no draft without the list"
    );
}

#[test]
fn old_server_channel_list_without_private_fields_parses_as_public() {
    let list: Vec<ChannelInfo> = serde_json::from_value(json!([
        {"name": "live", "seq": 3, "release_id": "rel_1", "version": "1.0.0"}
    ]))
    .unwrap();
    assert!(!list[0].private);
    assert_eq!(list[0].label, None);
    assert_eq!(
        channel_line(&list[0]),
        "live  seq 3  private no  rel_1  1.0.0"
    );
}

#[test]
fn channel_list_shows_private_and_the_label() {
    let list: Vec<ChannelInfo> = serde_json::from_value(with_private_beta()).unwrap();
    assert_eq!(
        channel_line(&list[0]),
        "live  seq 1  private no  rel_0  0.9.0"
    );
    assert_eq!(
        channel_line(&list[1]),
        "beta (Beta)  seq 1  private yes  rel_0  0.9.0"
    );
}

const FAST: Wait = Wait {
    interval: Duration::from_millis(10),
    timeout: Duration::from_secs(10),
};

/// `PUT channels/live` answers 202; the list names `rel_2` on live after `rounds` reads, and the release carries
/// `publish_error` from the start when given.
fn promotion_server(
    rounds: usize,
    publish_error: Option<&'static str>,
) -> (String, Arc<Mutex<Vec<Req>>>) {
    let reads = Arc::new(Mutex::new(0usize));
    fake_api(move |req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        if m == "PUT" && path == p("/channels/live") {
            (
                202,
                json!({"channel": "live", "status": "publishing", "release_id": "rel_2"})
                    .to_string(),
            )
        } else if m == "GET" && path == p("/channels") {
            let mut n = reads.lock().unwrap();
            *n += 1;
            let rid = if *n > rounds { "rel_2" } else { "rel_1" };
            let seq = if *n > rounds { 5 } else { 4 };
            (
                200,
                json!([{"name": "live", "seq": seq, "release_id": rid, "version": "1.0.0",
                        "private": false, "label": null}])
                .to_string(),
            )
        } else if m == "GET" && path == p("/releases/rel_2") {
            (
                200,
                release(
                    "rel_2",
                    json!({"visibility": "private", "publish_error": publish_error}),
                ),
            )
        } else {
            (404, json!({"detail": "not found"}).to_string())
        }
    })
}

#[tokio::test]
async fn channel_set_202_waits_then_prints_done() {
    let (base, seen) = promotion_server(2, None);
    let out = Captured::default();
    let set = set_channel_and_wait(&api(&base), "live", "rel_2", FAST, &out)
        .await
        .unwrap();
    assert_eq!(
        (set.channel.as_str(), set.release_id.as_str(), set.seq),
        ("live", "rel_2", 5)
    );
    assert_eq!(out.out(), ["publishing rel_2 to live ...", "status: done"]);
    let lists = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.method == "GET" && r.path == p("/channels"))
        .count();
    assert_eq!(lists, 3, "polled until the channel named the release");
    let seen = seen.lock().unwrap();
    let put = seen.iter().find(|r| r.method == "PUT").unwrap();
    assert_eq!(put.path, p("/channels/live"));
    assert_eq!(put.body, json!({"release_id": "rel_2"}));
}

#[tokio::test]
async fn channel_set_202_stops_on_publish_error() {
    let (base, _) = promotion_server(usize::MAX, Some("Couldn't publish. Try again."));
    let out = Captured::default();
    let err = set_channel_and_wait(&api(&base), "live", "rel_2", FAST, &out)
        .await
        .unwrap_err();
    assert_eq!(format!("{err:#}"), "Couldn't publish. Try again.");
    assert_eq!(out.out(), ["publishing rel_2 to live ..."]);
}

#[tokio::test]
async fn channel_set_202_times_out_like_the_verify_wait() {
    let (base, _) = promotion_server(usize::MAX, None);
    let wait = Wait {
        interval: Duration::from_millis(10),
        timeout: Duration::from_millis(50),
    };
    let err = set_channel_and_wait(&api(&base), "live", "rel_2", wait, &Captured::default())
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").starts_with("timed out waiting for channel live"),
        "{err:#}"
    );
}

#[tokio::test]
async fn channel_set_200_prints_nothing_and_returns_the_set() {
    let (base, _) = push_server(only_public(), draft_ok());
    let out = Captured::default();
    let set = set_channel_and_wait(&api(&base), "live", "rel_1", FAST, &out)
        .await
        .unwrap();
    assert_eq!((set.channel.as_str(), set.seq), ("live", 2));
    assert!(out.out().is_empty(), "{:?}", out.out());
}

/// The only PUT sent was `channels/beta` with `{"release_id": "rel_1"}`.
fn assert_put_beta(seen: &Arc<Mutex<Vec<Req>>>) {
    let seen = seen.lock().unwrap();
    let puts: Vec<_> = seen.iter().filter(|r| r.method == "PUT").collect();
    assert_eq!(puts.len(), 1, "{seen:?}");
    assert_eq!(puts[0].path, p("/channels/beta"));
    assert_eq!(puts[0].body, json!({"release_id": "rel_1"}));
}

/// `PUT channels/beta` answers `status` with `detail`, and `X-Ludix-Code: <code>` when given (a server without the
/// header otherwise); anything else is a 404. Returns the error as `ldx` renders it.
async fn refused_set(status: u16, code: Option<&'static str>, detail: &'static str) -> String {
    let (base, seen) = fake_api_with_headers(move |req| {
        if req.method == "PUT" && req.path == p("/channels/beta") {
            let headers = code
                .map(|c| vec![("X-Ludix-Code", c.to_string())])
                .unwrap_or_default();
            (status, headers, json!({ "detail": detail }).to_string())
        } else {
            (404, vec![], json!({"detail": "not found"}).to_string())
        }
    });
    let err = set_channel_and_wait(&api(&base), "beta", "rel_1", FAST, &Captured::default())
        .await
        .unwrap_err();
    assert_put_beta(&seen);
    format!("{err:#}")
}

const PUBLISHING: &str = "Wait until Live finishes publishing.";
const RELEASE_PUBLIC: &str = "This release is public. Push it again to Beta to keep it private.";
const NOT_PUBLISHED: &str = "release is draft; only a published release can be set";
const NO_MANIFEST: &str = "release has no recorded manifest hash; republish it";

#[tokio::test]
async fn channel_set_409_publishing_prints_detail() {
    assert_eq!(
        refused_set(409, Some("publishing"), PUBLISHING).await,
        PUBLISHING
    );
}

#[tokio::test]
async fn channel_set_409_release_public_prints_detail() {
    assert_eq!(
        refused_set(409, Some("release_public"), RELEASE_PUBLIC).await,
        RELEASE_PUBLIC
    );
}

#[tokio::test]
async fn channel_set_409_not_published_keeps_the_usual_form() {
    assert_eq!(
        refused_set(409, Some("not_published"), NOT_PUBLISHED).await,
        format!("PUT /channels/beta failed: HTTP 409 Conflict: {NOT_PUBLISHED}")
    );
}

#[tokio::test]
async fn channel_set_other_codes_keep_the_usual_form() {
    for (status, code) in [(409, "no_manifest"), (409, "quota"), (404, "not_found")] {
        let out = refused_set(status, Some(code), NO_MANIFEST).await;
        assert!(
            out.starts_with(&format!("PUT /channels/beta failed: HTTP {status}")),
            "{code}: {out}"
        );
    }
}

#[tokio::test]
async fn channel_set_code_wins_over_the_text() {
    // A code that isn't a private-channel refusal keeps the usual form even if the text looks like one.
    let out = refused_set(409, Some("not_published"), PUBLISHING).await;
    assert!(
        out.starts_with("PUT /channels/beta failed: HTTP 409"),
        "{out}"
    );
}

#[tokio::test]
async fn channel_set_without_the_header_falls_back_to_the_text() {
    assert_eq!(refused_set(409, None, PUBLISHING).await, PUBLISHING);
    assert_eq!(refused_set(409, None, RELEASE_PUBLIC).await, RELEASE_PUBLIC);
    assert_eq!(
        refused_set(409, None, NOT_PUBLISHED).await,
        format!("PUT /channels/beta failed: HTTP 409 Conflict: {NOT_PUBLISHED}")
    );
    assert_eq!(
        refused_set(409, None, NO_MANIFEST).await,
        format!("PUT /channels/beta failed: HTTP 409 Conflict: {NO_MANIFEST}")
    );
}

#[tokio::test]
async fn push_426_prints_detail() {
    let detail = "Update ldx to 0.6 or newer to publish to this game.";
    let (base, _) = push_server(
        with_private_beta(),
        (426, json!({ "detail": detail }).to_string()),
    );
    let dir = input();
    let err = push(
        &api(&base),
        args(&dir, Some("beta"), false),
        &Captured::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(format!("{err:#}"), detail);
}

#[tokio::test]
async fn push_to_a_channel_that_answers_202_waits_too() {
    let reads = Arc::new(Mutex::new(0usize));
    let (base, _) = fake_api(move |req| {
        let (m, path) = (req.method.as_str(), req.path.as_str());
        if m == "GET" && path == p("/channels") {
            let mut n = reads.lock().unwrap();
            *n += 1;
            // Read 1 is push's own list; read 2 is the first wait round.
            let rid = if *n > 2 { "rel_1" } else { "rel_0" };
            (
                200,
                json!([{"name": "live", "seq": *n, "release_id": rid, "private": false}])
                    .to_string(),
            )
        } else if m == "POST" && path == p("/releases") {
            draft_ok()
        } else if m == "POST" && path == p("/releases/rel_1/finalize") {
            (200, "{}".into())
        } else if m == "GET" && path == p("/releases/rel_1") {
            (200, release("rel_1", json!({})))
        } else if m == "PUT" && path == p("/channels/live") {
            (
                202,
                json!({"channel": "live", "status": "publishing", "release_id": "rel_1"})
                    .to_string(),
            )
        } else {
            (404, json!({"detail": "not found"}).to_string())
        }
    });
    let dir = input();
    let out = Captured::default();
    ludix_cli::push::push_with(&api(&base), args(&dir, Some("live"), false), FAST, &out)
        .await
        .unwrap();
    let lines = out.out();
    assert!(
        lines.contains(&"publishing rel_1 to live ...".to_string()),
        "{lines:?}"
    );
    assert!(lines.contains(&"status: done".to_string()), "{lines:?}");
    assert!(
        lines.contains(&"channel live -> seq 3".to_string()),
        "{lines:?}"
    );
}
