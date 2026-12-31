//! A small fake `/v1` and storage on a local port, for the tests of `ldx push`. Not every test file uses all of it.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use ludix_cli::out::Out;
use serde_json::{json, Value};

pub const PID: &str = "prj_test";

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    /// The body as sent, and as JSON (`Null` when it isn't).
    pub raw: Vec<u8>,
    pub body: Value,
}

/// An answer: status, extra headers, body.
pub type Answer = (u16, Vec<(&'static str, String)>, String);

/// Serves every connection with `handler` (one request per connection); returns the base URL and the requests.
pub fn fake_server(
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
                raw: body,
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
pub struct Captured {
    pub out: Mutex<Vec<String>>,
    pub warned: Mutex<Vec<String>>,
}

impl Out for Captured {
    fn say(&self, line: &str) {
        self.out.lock().unwrap().push(line.to_string());
    }
    fn warn(&self, line: &str) {
        self.warned.lock().unwrap().push(line.to_string());
    }
}

pub fn p(path: &str) -> String {
    format!("/v1/projects/{PID}{path}")
}

pub const ACCESS_DENIED: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>"#;

/// A whole push where every blob is missing. `upload_url(sha, n)` is the link for the n-th (1-based) upload request of
/// that blob; `storage(path, n)` answers the n-th PUT to a storage path.
pub fn push_server(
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
            let builds = req.body["builds"].as_array().cloned();
            let missing: Vec<Value> = builds
                .unwrap_or_else(|| vec![req.body.clone()])
                .iter()
                .flat_map(|b| b["files"].as_array().unwrap().clone())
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
        } else if m == "PUT" && path.starts_with(&p("/channels/")) {
            json(
                200,
                json!({"channel": path.rsplit('/').next(), "seq": 2, "release_id": "rel_1"}),
            )
        } else {
            json(404, json!({"detail": "not found"}))
        }
    })
}
