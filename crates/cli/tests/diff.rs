//! `ldx diff`: a folder or zip against a channel, and two releases. `ldx`'s API and CDN URLs are build-time
//! constants, so these drive the library with `Endpoints` given by the test: one small fake server answers the API
//! calls diff makes (project, channels, releases, `blobs/missing`) and serves the CDN layout from a folder.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ludix_cli::diff::{self, DiffArgs, Label, Report, Reports, Target, ToUpload};
use ludix_cli::out::Out;
use ludix_cli::syncing::Endpoints;
use ludix_core::hash::sha256_bytes;
use ludix_core::model::Policy;
use ludix_core::sign::SigningKey;
use ludix_core::testkit::{publish_dir, FakePlayApi};
use serde_json::{json, Value};

const PID: &str = "prj_test";
const TOKEN: &str = "ldx_secret_project_token";

/// What the fake API answers; changed by the tests.
#[derive(Default)]
struct Answers {
    /// `public_key` in `GET /v1/projects/{id}`.
    public_key: Option<String>,
    channels: Value,
    releases: Value,
    /// `GET /releases/open`; null: no such endpoint.
    open: Value,
    /// The contents Ludix holds; `None`: no `blobs/missing` endpoint (404).
    held: Option<BTreeSet<String>>,
    /// What `/play/v1` answers: status, code and message.
    play_refusal: (&'static str, &'static str, &'static str),
    /// An error status `blobs/missing` answers instead.
    missing_status: Option<&'static str>,
    /// Every request: method and path.
    seen: Vec<(String, String)>,
    /// The hashes `blobs/missing` was asked about.
    asked: Vec<String>,
}

type Shared = Arc<Mutex<Answers>>;

fn respond(s: &mut impl Write, status: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
}

/// The API under `/v1/projects/{PID}` and the CDN (every other GET, from `root`).
fn fake_server(root: PathBuf, answers: Shared) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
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
            let _ = r.read_exact(&mut body);
            let mut a = answers.lock().unwrap();
            a.seen.push((method.clone(), path.clone()));
            let api = format!("/v1/projects/{PID}");
            if let Some(rest) = path.strip_prefix(&api) {
                let authorized = headers.get("authorization") == Some(&format!("Bearer {TOKEN}"));
                if !authorized {
                    respond(&mut s, "401 Unauthorized", b"{}");
                    continue;
                }
                if let Some(status) = a.missing_status.filter(|_| rest == "/blobs/missing") {
                    respond(&mut s, status, b"{}");
                    continue;
                }
                let answer = match (method.as_str(), rest) {
                    ("GET", "") => {
                        let mut v = json!({"project_id": PID, "name": "Test"});
                        if let Some(k) = &a.public_key {
                            v["public_key"] = json!(k);
                        }
                        Some(v)
                    }
                    ("GET", "/channels") => Some(a.channels.clone()),
                    ("GET", "/releases/open") if !a.open.is_null() => Some(a.open.clone()),
                    ("GET", "/releases") => Some(a.releases.clone()),
                    ("POST", "/blobs/missing") => {
                        let asked: Value = serde_json::from_slice(&body).unwrap();
                        let asked: Vec<String> = asked["sha256"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| v.as_str().unwrap().to_string())
                            .collect();
                        a.asked.extend(asked.iter().cloned());
                        a.held.clone().map(|held| {
                            json!({"missing": asked.into_iter().filter(|s| !held.contains(s)).collect::<Vec<_>>()})
                        })
                    }
                    _ => None,
                };
                match answer {
                    Some(v) => respond(&mut s, "200 OK", v.to_string().as_bytes()),
                    None => respond(&mut s, "404 Not Found", b"{\"detail\":\"Not Found\"}"),
                }
                continue;
            }
            let (status, code, message) = a.play_refusal;
            drop(a);
            if path.starts_with("/play/v1/") {
                let refused = json!({"code": code, "message": message});
                respond(&mut s, status, refused.to_string().as_bytes());
                continue;
            }
            let file = path
                .split('?')
                .next()
                .unwrap()
                .trim_start_matches('/')
                .split('/')
                .fold(root.clone(), |p, seg| p.join(seg));
            match std::fs::read(&file) {
                Ok(b) if method == "GET" && !path.contains("..") => respond(&mut s, "200 OK", &b),
                _ => respond(&mut s, "404 Not Found", b""),
            }
        }
    });
    base
}

/// Collects result lines; everything else is dropped.
#[derive(Default)]
struct Lines(Mutex<Vec<String>>);

impl Out for Lines {
    fn say(&self, _line: &str) {}
    fn warn(&self, _line: &str) {}
    fn result(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

impl Lines {
    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

struct World {
    cdn: tempfile::TempDir,
    key: SigningKey,
    answers: Shared,
    base: String,
}

impl World {
    fn new() -> World {
        let cdn = tempfile::tempdir().unwrap();
        let key = SigningKey::from_seed([5; 32]);
        let answers: Shared = Arc::new(Mutex::new(Answers {
            public_key: Some(key.public_b64()),
            channels: json!([]),
            releases: json!([]),
            held: Some(BTreeSet::new()),
            play_refusal: (
                "403 Forbidden",
                "not_in_channel",
                "This release is no longer available. Try again.",
            ),
            ..Answers::default()
        }));
        let base = fake_server(cdn.path().to_path_buf(), answers.clone());
        World {
            cdn,
            key,
            answers,
            base,
        }
    }

    fn endpoints(&self) -> Endpoints {
        Endpoints {
            api: self.base.clone(),
            cdn: self.base.clone(),
        }
    }

    fn publish(
        &self,
        channel: &str,
        seq: u64,
        version: &str,
        files: &[(&str, &[u8], Policy)],
        remove: &[&str],
    ) -> String {
        publish_dir(
            self.cdn.path(),
            &self.key,
            PID,
            channel,
            seq,
            version,
            files,
            remove,
        )
    }

    fn args(&self) -> DiffArgs {
        DiffArgs {
            project: PID.into(),
            token: Some(TOKEN.into()),
            public_key: None,
            channel: "live".into(),
            config: None,
            json: false,
            verbose: false,
            rehash: false,
            hash_cache: None,
        }
    }

    fn hold(&self, data: &[u8]) {
        let mut a = self.answers.lock().unwrap();
        a.held
            .get_or_insert_with(BTreeSet::new)
            .insert(sha256_bytes(data));
    }
}

/// [`diff::run_diff_at`] where only Windows is compared.
async fn run_diff_at(
    ep: &Endpoints,
    a: &DiffArgs,
    t: &Target,
    out: &dyn Out,
) -> anyhow::Result<Report> {
    match diff::run_diff_at(ep, a, t, out).await? {
        Reports::One(r) => Ok(*r),
        other => panic!("several systems: {other:?}"),
    }
}

fn write(dir: &Path, files: &[(&str, &[u8])]) {
    for (rel, data) in files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }
}

fn paths(l: &[ludix_cli::diff::Entry]) -> Vec<&str> {
    l.iter().map(|e| e.path.as_str()).collect()
}

/// The game folder of the next release: `keep.txt` is unchanged, `game.exe` changed, `new/level.pak` new (its
/// content is in an older release Ludix still holds), `old.dll` removed; ludix.toml makes `settings.ini` preserve and
/// adds `logs/` to the remove list; `.env` is left out by default, as push leaves it out.
fn next_release(dir: &Path) {
    write(
        dir,
        &[
            ("keep.txt", b"same"),
            ("game.exe", b"game v2"),
            ("new/level.pak", b"level from an older release"),
            ("brand-new.bin", b"never uploaded"),
            ("settings.ini", b"defaults"),
            (".env", b"SECRET=1"),
            (
                "ludix.toml",
                b"preserve = [\"settings.ini\"]\nremove = [\"logs/\"]\n",
            ),
        ],
    );
}

fn first_release(w: &World) {
    w.publish(
        "live",
        1,
        "2.0.5",
        &[
            ("keep.txt", b"same", Policy::Managed),
            ("game.exe", b"game v1", Policy::Managed),
            ("old.dll", b"old", Policy::Managed),
            ("settings.ini", b"defaults", Policy::Managed),
        ],
        &[],
    );
}

#[tokio::test]
async fn a_folder_is_compared_with_the_channel_as_push_would_see_it() {
    let w = World::new();
    first_release(&w);
    w.hold(b"level from an older release");
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    let out = Lines::default();
    let r = run_diff_at(
        &w.endpoints(),
        &w.args(),
        &Target::Folder(game.path().into()),
        &out,
    )
    .await
    .unwrap();
    let d = &r.diff;
    assert_eq!(
        paths(&d.added),
        ["brand-new.bin", "new/level.pak"],
        ".env and ludix.toml are left out"
    );
    assert_eq!(
        d.changed
            .iter()
            .map(|c| c.1.path.as_str())
            .collect::<Vec<_>>(),
        ["game.exe"]
    );
    assert_eq!(paths(&d.removed), ["old.dll"]);
    assert_eq!(paths(&d.unchanged), ["keep.txt", "settings.ini"]);
    assert_eq!(d.policy.len(), 1);
    assert_eq!(
        (d.policy[0].1.path.as_str(), d.policy[0].1.policy),
        ("settings.ini", Policy::Preserve)
    );
    assert_eq!(d.remove_added, ["logs/"]);
    assert!(matches!(&r.old, Label::Channel { version, .. } if version == "2.0.5"));
    // The level's content is held already: only the brand new file and the new game.exe go up.
    let up = (b"never uploaded".len() + b"game v2".len()) as u64;
    assert_eq!(
        r.upload,
        Some(ToUpload::Exact {
            files: 2,
            bytes: up
        })
    );
    let lines = out.all();
    assert!(
        lines[0].ends_with(" compared with channel live (2.0.5)"),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"  ! 1 file changes policy".to_string()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"  x 1 added to the remove list".to_string()),
        "{lines:?}"
    );
    assert_eq!(lines.last().unwrap(), &format!("To upload: {up} B"));

    // Read-only: no draft, no upload request, nothing but GETs and the missing-blobs question.
    let a = w.answers.lock().unwrap();
    assert!(
        a.seen
            .iter()
            .all(|(m, p)| m == "GET" || p.ends_with("/blobs/missing")),
        "{:?}",
        a.seen
    );
    assert!(
        !a.asked.contains(&sha256_bytes(b"same")),
        "content the release has is never asked about"
    );
}

#[tokio::test]
async fn nothing_differs_when_the_folder_is_the_release() {
    let w = World::new();
    w.publish("live", 1, "1.0.0", &[("a.txt", b"a", Policy::Managed)], &[]);
    let game = tempfile::tempdir().unwrap();
    write(game.path(), &[("a.txt", b"a")]);
    let r = run_diff_at(
        &w.endpoints(),
        &w.args(),
        &Target::Folder(game.path().into()),
        &Lines::default(),
    )
    .await
    .unwrap();
    assert!(!r.diff.differs());
    assert_eq!(r.upload, Some(ToUpload::Exact { files: 0, bytes: 0 }));
    assert!(
        w.answers.lock().unwrap().asked.is_empty(),
        "nothing to ask about"
    );
}

#[tokio::test]
async fn a_zip_is_scanned_like_a_folder() {
    let w = World::new();
    w.publish("live", 1, "1.0.0", &[("a.txt", b"a", Policy::Managed)], &[]);
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("game.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in [("a.txt", &b"a"[..]), ("b.txt", b"b"), (".env", b"x")] {
        z.start_file(name, opts).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
    let r = run_diff_at(
        &w.endpoints(),
        &w.args(),
        &Target::Folder(zip_path),
        &Lines::default(),
    )
    .await
    .unwrap();
    assert_eq!(paths(&r.diff.added), ["b.txt"]);
    assert_eq!(paths(&r.diff.unchanged), ["a.txt"]);
}

#[tokio::test]
async fn a_channel_with_no_release_makes_everything_new() {
    let w = World::new();
    let game = tempfile::tempdir().unwrap();
    write(game.path(), &[("a.txt", b"aa"), ("b.txt", b"bbb")]);
    let mut args = w.args();
    args.channel = "beta".into();
    let out = Lines::default();
    let r = run_diff_at(
        &w.endpoints(),
        &args,
        &Target::Folder(game.path().into()),
        &out,
    )
    .await
    .unwrap();
    assert_eq!(r.old, Label::EmptyChannel("beta".into()));
    assert_eq!(paths(&r.diff.added), ["a.txt", "b.txt"]);
    assert_eq!(r.upload, Some(ToUpload::Exact { files: 2, bytes: 5 }));
    assert!(out.all()[0].ends_with("compared with channel beta (no release yet)"));
}

#[tokio::test]
async fn without_the_missing_blobs_endpoint_the_upload_is_an_upper_bound() {
    let w = World::new();
    first_release(&w);
    w.answers.lock().unwrap().held = None;
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    let out = Lines::default();
    let r = run_diff_at(
        &w.endpoints(),
        &w.args(),
        &Target::Folder(game.path().into()),
        &out,
    )
    .await
    .unwrap();
    let all =
        (b"never uploaded".len() + b"game v2".len() + b"level from an older release".len()) as u64;
    assert_eq!(
        r.upload,
        Some(ToUpload::AtMost {
            files: 3,
            bytes: all
        })
    );
    let last = out.all().last().unwrap().clone();
    assert!(
        last.starts_with(&format!("To upload: up to {all} B (")),
        "{last}"
    );
}

/// A busy server doesn't lose the comparison; a refused question is still an error.
#[tokio::test]
async fn a_busy_server_makes_the_upload_an_upper_bound() {
    let w = World::new();
    first_release(&w);
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    let t = Target::Folder(game.path().into());
    for status in ["429 Too Many Requests", "503 Service Unavailable"] {
        w.answers.lock().unwrap().missing_status = Some(status);
        let r = run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
            .await
            .unwrap();
        assert!(
            matches!(r.upload, Some(ToUpload::AtMost { .. })),
            "{status}"
        );
    }
    w.answers.lock().unwrap().missing_status = Some("422 Unprocessable Entity");
    assert!(
        run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_key_comes_from_ludix_and_the_signature_is_still_checked() {
    let w = World::new();
    first_release(&w);
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    let t = Target::Folder(game.path().into());
    // Ludix sends another key than the one the releases are signed with: refused, not compared. (Two releases, as a
    // channel's signature is retried for over a minute, for the CDN's cache.)
    let rid = w.publish("other", 1, "3.0.0", &[("a", b"a", Policy::Managed)], &[]);
    let mut wrong = w.args();
    w.answers.lock().unwrap().releases =
        json!([{"release_id": rid, "version": "3.0.0", "status": "published"}]);
    w.answers.lock().unwrap().public_key = Some(SigningKey::from_seed([6; 32]).public_b64());
    let two = Target::Releases {
        old: "3.0.0".into(),
        new: "3.0.0".into(),
    };
    let err = run_diff_at(&w.endpoints(), &wrong, &two, &Lines::default())
        .await
        .unwrap_err();
    assert!(
        matches!(
            err.downcast_ref::<ludix_core::CoreError>(),
            Some(ludix_core::CoreError::BadSignature)
        ),
        "{err:#}"
    );
    wrong.public_key = Some(w.key.public_b64());
    run_diff_at(&w.endpoints(), &wrong, &two, &Lines::default())
        .await
        .unwrap();
    // --public-key wins over the key from Ludix.
    let mut args = w.args();
    args.public_key = Some(w.key.public_b64());
    run_diff_at(&w.endpoints(), &args, &t, &Lines::default())
        .await
        .unwrap();
    // A server that doesn't send the key: --public-key is needed.
    w.answers.lock().unwrap().public_key = None;
    let err = run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("pass --public-key"), "{err}");
    // Not logged in: the key must be given, and the upload is an upper bound (nobody to ask).
    let mut args = w.args();
    args.token = None;
    let err = run_diff_at(&w.endpoints(), &args, &t, &Lines::default())
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("run ldx login, or pass --public-key"),
        "{err}"
    );
    args.public_key = Some(w.key.public_b64());
    let r = run_diff_at(&w.endpoints(), &args, &t, &Lines::default())
        .await
        .unwrap();
    assert!(matches!(r.upload, Some(ToUpload::AtMost { .. })));
}

#[tokio::test]
async fn two_versions_compare_those_releases() {
    let w = World::new();
    let old = w.publish(
        "live",
        1,
        "2.0.5",
        &[
            ("a.txt", b"a", Policy::Managed),
            ("b.txt", b"b", Policy::Managed),
        ],
        &[],
    );
    let new = w.publish(
        "live",
        2,
        "2.0.6",
        &[
            ("a.txt", b"a2", Policy::Managed),
            ("c.txt", b"c", Policy::Preserve),
        ],
        &["b.txt"],
    );
    w.answers.lock().unwrap().releases = json!([
        {"release_id": new, "version": "2.0.6", "status": "published", "visibility": "public"},
        {"release_id": "rel_draft", "version": "2.0.7", "status": "draft"},
        {"release_id": old, "version": "2.0.5", "status": "published", "visibility": "public"},
    ]);
    let out = Lines::default();
    let t = Target::Releases {
        old: "2.0.5".into(),
        new: "2.0.6".into(),
    };
    let r = run_diff_at(&w.endpoints(), &w.args(), &t, &out)
        .await
        .unwrap();
    assert_eq!(paths(&r.diff.added), ["c.txt"]);
    assert_eq!(r.diff.changed.len(), 1);
    assert_eq!(paths(&r.diff.removed), ["b.txt"]);
    assert_eq!(r.diff.remove_added, ["b.txt"]);
    assert_eq!(r.upload, None);
    let lines = out.all();
    assert_eq!(lines[0], "2.0.6 compared with 2.0.5");
    assert!(
        !lines.iter().any(|l| l.starts_with("To upload")),
        "{lines:?}"
    );
    // A version that isn't published is refused by name.
    let t = Target::Releases {
        old: "2.0.5".into(),
        new: "2.0.7".into(),
    };
    let err = run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("no published release with version 2.0.7"),
        "{err}"
    );
}

#[tokio::test]
async fn json_is_one_object_on_stdout() {
    let w = World::new();
    first_release(&w);
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    let mut args = w.args();
    args.json = true;
    let out = Lines::default();
    run_diff_at(
        &w.endpoints(),
        &args,
        &Target::Folder(game.path().into()),
        &out,
    )
    .await
    .unwrap();
    let lines = out.all();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let v: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(v["differs"], true);
    assert_eq!(v["old"]["channel"], "live");
    assert_eq!(v["new"]["kind"], "folder");
    assert_eq!(v["removed"][0]["path"], "old.dll");
    assert_eq!(v["policy_changed"][0]["to"], "preserve");
    assert_eq!(v["upload"]["exact"], true);
    assert_eq!(v["unchanged"], 2);
}

#[tokio::test]
async fn verbose_lists_every_changed_file() {
    let w = World::new();
    first_release(&w);
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    let mut args = w.args();
    args.verbose = true;
    let out = Lines::default();
    run_diff_at(
        &w.endpoints(),
        &args,
        &Target::Folder(game.path().into()),
        &out,
    )
    .await
    .unwrap();
    let lines = out.all();
    for want in [
        "+ brand-new.bin  14 B",
        "~ game.exe  7 B (was 7 B)",
        "- old.dll",
        "! settings.ini  managed -> preserve",
        "x remove logs/",
    ] {
        assert!(lines.iter().any(|l| l == want), "{want:?} not in {lines:?}");
    }
}

/// A private channel is read through `/play/v1` with the token, as `sync` and `verify` read it.
#[tokio::test]
async fn a_private_channel_is_read_with_the_token() {
    let private = tempfile::tempdir().unwrap();
    let key = SigningKey::from_seed([9; 32]);
    publish_dir(
        private.path(),
        &key,
        PID,
        "beta",
        1,
        "3.0.0",
        &[("game.exe", b"private game", Policy::Managed)],
        &[],
    );
    let play = FakePlayApi::start(private.path()).await;
    play.set_channel_list(Some((
        200,
        json!([{"name": "beta", "seq": 1, "release_id": "rel_x", "version": "3.0.0", "private": true, "label": null}]),
    )));
    let ep = Endpoints {
        api: play.api.as_str().to_string(),
        cdn: "http://127.0.0.1:9/".into(), // never asked: nothing listens there
    };
    let game = tempfile::tempdir().unwrap();
    write(game.path(), &[("game.exe", b"private game 2")]);
    let args = DiffArgs {
        project: PID.into(),
        token: Some(TOKEN.into()),
        public_key: Some(key.public_b64()),
        channel: "beta".into(),
        config: None,
        json: false,
        verbose: false,
        rehash: false,
        hash_cache: None,
    };
    let r = run_diff_at(
        &ep,
        &args,
        &Target::Folder(game.path().into()),
        &Lines::default(),
    )
    .await
    .unwrap();
    assert!(matches!(&r.old, Label::Channel { version, .. } if version == "3.0.0"));
    assert_eq!(r.diff.changed.len(), 1);
}

#[tokio::test]
async fn an_unreadable_channel_is_never_called_empty() {
    let w = World::new();
    let game = tempfile::tempdir().unwrap();
    write(game.path(), &[("a.txt", b"a")]);
    let t = Target::Folder(game.path().into());
    // Not logged in: the channel could be private.
    let mut args = w.args();
    args.token = None;
    args.public_key = Some(w.key.public_b64());
    let err = run_diff_at(&w.endpoints(), &args, &t, &Lines::default())
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("if it is private, run ldx login"),
        "{err}"
    );
    // The pointer names a release whose manifest is missing.
    let rid = w.publish("live", 1, "1.0.0", &[("a.txt", b"a", Policy::Managed)], &[]);
    std::fs::remove_file(w.cdn.path().join(format!("p/{PID}/releases/{rid}.json"))).unwrap();
    let err = run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("could not read channel live"),
        "{err}"
    );
}

/// `ldx diff` against `ldx verify` on the same folder. Not part of the normal run:
/// `cargo test --release -p ludix-cli --test diff -- --ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn perf_diff_against_verify() {
    use ludix_cli::syncing::{run_verify_at, RemoteArgs};
    use std::time::{Duration, Instant};
    const MIB: usize = 1024 * 1024;
    for (name, n, len) in [
        ("4,000 files of 64 KiB", 4000, 64 * 1024),
        ("8 files of 256 MiB", 8, 256 * MIB),
        ("1 file of 1 GiB", 1, 1024 * MIB),
    ] {
        let w = World::new();
        let game = tempfile::tempdir().unwrap();
        // Different content per file, the same in the release and the folder: both commands hash every byte.
        let data: Vec<(String, Vec<u8>)> = (0..n)
            .map(|i| {
                let mut v = vec![(i % 251) as u8; len];
                v[..8].copy_from_slice(&(i as u64).to_le_bytes());
                (format!("d/{i}.bin"), v)
            })
            .collect();
        let files: Vec<(&str, &[u8], Policy)> = data
            .iter()
            .map(|(p, d)| (p.as_str(), d.as_slice(), Policy::Managed))
            .collect();
        w.publish("live", 1, "1.0.0", &files, &[]);
        for (p, d) in &data {
            write(game.path(), &[(p.as_str(), d.as_slice())]);
        }
        let remote = RemoteArgs {
            system: None,
            project: PID.into(),
            public_key: w.key.public_b64(),
            channel: "live".into(),
            token: Some(TOKEN.into()),
        };
        let (mut verify, mut diff) = (Duration::MAX, Duration::MAX);
        for _ in 0..3 {
            let t = Instant::now();
            assert_eq!(
                run_verify_at(&w.endpoints(), &remote, game.path())
                    .await
                    .unwrap(),
                0
            );
            verify = verify.min(t.elapsed());
            let t = Instant::now();
            let target = Target::Folder(game.path().into());
            let r = run_diff_at(&w.endpoints(), &w.args(), &target, &Lines::default())
                .await
                .unwrap();
            diff = diff.min(t.elapsed());
            assert!(!r.diff.differs());
        }
        // Again with remembered hashes (files settle first: a just-written one isn't remembered).
        std::thread::sleep(Duration::from_secs(3));
        let cache = tempfile::tempdir().unwrap();
        let mut args = w.args();
        args.hash_cache = Some(cache.path().into());
        let mut again = Duration::ZERO;
        for _ in 0..2 {
            let t = Instant::now();
            let target = Target::Folder(game.path().into());
            run_diff_at(&w.endpoints(), &args, &target, &Lines::default())
                .await
                .unwrap();
            again = t.elapsed();
        }
        println!("{name}: verify {verify:.2?}, first diff {diff:.2?}, next diff {again:.2?}");
    }
}

/// The next diff reads only files whose size or times changed; `--rehash` reads them all.
#[tokio::test]
async fn hashes_are_remembered_between_runs() {
    use std::time::{Duration, SystemTime};
    let w = World::new();
    w.publish(
        "live",
        1,
        "1.0.0",
        &[("a.bin", b"aaaa", Policy::Managed)],
        &[],
    );
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let file = game.path().join("a.bin");
    let old = SystemTime::now() - Duration::from_secs(3600);
    // Rewrites the file in place with a given modification time.
    let put = |data: &[u8], at: SystemTime| {
        std::fs::write(&file, data).unwrap();
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(at).unwrap();
    };
    let mut args = w.args();
    args.hash_cache = Some(cache.path().into());
    let t = Target::Folder(game.path().into());
    let ep = w.endpoints();
    let changed = async |args: &DiffArgs| {
        let r = run_diff_at(&ep, args, &t, &Lines::default()).await.unwrap();
        r.diff.changed.len()
    };
    put(b"aaaa", old);
    assert_eq!(changed(&args).await, 0);
    assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 1);
    assert_eq!(
        std::fs::read_dir(game.path()).unwrap().count(),
        1,
        "nothing is written in the game folder"
    );
    // Another time, same size: read again.
    put(b"bbbb", old + Duration::from_secs(60));
    assert_eq!(changed(&args).await, 1);
    // Same size and times, other content: trusted on Windows (Unix also has the change time), found by --rehash.
    put(b"aaaa", old + Duration::from_secs(60));
    assert_eq!(changed(&args).await, usize::from(cfg!(windows)));
    args.rehash = true;
    assert_eq!(changed(&args).await, 0);
    // A broken cache is ignored.
    args.rehash = false;
    for e in std::fs::read_dir(cache.path()).unwrap() {
        std::fs::write(e.unwrap().path(), b"{").unwrap();
    }
    assert_eq!(changed(&args).await, 0);
    // A file changed a moment ago is not remembered. Its time is an hour ahead, so it is still that new however long
    // a busy machine takes to get to it.
    put(b"cccc", SystemTime::now() + Duration::from_secs(3600));
    assert_eq!(changed(&args).await, 1);
    let kept = std::fs::read_dir(cache.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert!(!std::fs::read_to_string(kept.path())
        .unwrap()
        .contains("a.bin"));
}

/// A private release that no private channel has: the reason in plain words, not a code or an HTTP status.
#[tokio::test]
async fn a_private_release_off_every_channel_says_why() {
    let w = World::new();
    let old = w.publish("live", 1, "1.0.0", &[("a", b"a", Policy::Managed)], &[]);
    w.answers.lock().unwrap().releases = json!([
        {"release_id": old, "version": "1.0.0", "status": "published", "visibility": "public"},
        {"release_id": "rel_private", "version": "1.1.0", "status": "published", "visibility": "private"},
    ]);
    let t = Target::Releases {
        old: "1.0.0".into(),
        new: "1.1.0".into(),
    };
    let err = run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
        .await
        .unwrap_err();
    let text = format!("{err:#}");
    assert!(
        text.starts_with("can't compare release 1.1.0: it is private"),
        "{text}"
    );
    assert!(text.contains("Set it on a private channel"), "{text}");
    assert!(
        !text.contains("not_in_channel") && !text.contains("403"),
        "{text}"
    );

    // Any other refusal keeps its own text: a private channel wouldn't help.
    for (refusal, want) in [
        (
            (
                "429 Too Many Requests",
                "rate_limited",
                "Too many tries. Wait a minute.",
            ),
            "Too many tries. Wait a minute.",
        ),
        (("401 Unauthorized", "invalid", "Not valid."), "invalid"),
        (("404 Not Found", "not_found", "Not found."), "rel_private"),
    ] {
        w.answers.lock().unwrap().play_refusal = refusal;
        let err = run_diff_at(&w.endpoints(), &w.args(), &t, &Lines::default())
            .await
            .unwrap_err();
        let text = format!("{err:#}");
        assert!(text.starts_with("could not read release 1.1.0: "), "{text}");
        assert!(text.contains(want), "{text}");
        assert!(!text.contains("private channel"), "{text}");
    }
}

#[tokio::test]
async fn hashes_of_folders_long_unused_are_deleted() {
    use std::time::{Duration, SystemTime};
    let w = World::new();
    let game = tempfile::tempdir().unwrap();
    write(game.path(), &[("a", b"a")]);
    let cache = tempfile::tempdir().unwrap();
    for (name, days) in [("old.json", 61), ("newer.json", 59), ("other.txt", 400)] {
        let f = std::fs::File::create(cache.path().join(name)).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(days * 86400))
            .unwrap();
    }
    let mut args = w.args();
    args.hash_cache = Some(cache.path().into());
    run_diff_at(
        &w.endpoints(),
        &args,
        &Target::Folder(game.path().into()),
        &Lines::default(),
    )
    .await
    .unwrap();
    assert!(!cache.path().join("old.json").exists());
    assert!(cache.path().join("newer.json").exists());
    assert!(
        cache.path().join("other.txt").exists(),
        "only ldx's own files"
    );
}

/// `ldx status` with these fakes: the lines it prints, or its error.
async fn status(
    w: &World,
    entry: Option<&str>,
    build: Option<&Path>,
) -> Result<Vec<String>, String> {
    let game = ludix_cli::everyday::Game {
        api: ludix_cli::api::Api::with_base(&w.base, PID, TOKEN),
        token: TOKEN.into(),
        id: PID.into(),
        name: "Aurora Online".into(),
        flag: String::new(),
    };
    let entry = entry.map(|channel| ludix_cli::folders::Entry {
        project: PID.into(),
        channel: channel.into(),
        sent: None,
    });
    let build = build.map(|p| ludix_cli::status::Build {
        input: ludix_cli::game_build::Input::Plain(p.into()),
        config: None,
    });
    let out = Lines::default();
    ludix_cli::status::status(&w.endpoints(), &game, entry.as_ref(), build, None, &out)
        .await
        .map_err(|e| format!("{e:#}"))?;
    assert!(w
        .answers
        .lock()
        .unwrap()
        .seen
        .iter()
        .all(|(m, _)| m == "GET"));
    Ok(out.all())
}

/// A game whose channel list names what `first_release` published.
fn with_live() -> World {
    let w = World::new();
    first_release(&w);
    w.answers.lock().unwrap().channels =
        json!([{"name": "live", "seq": 1, "release_id": "rel_1", "version": "2.0.5"}]);
    w
}

#[tokio::test]
async fn status_is_a_short_diff_and_asks_for_no_upload() {
    let w = with_live();
    w.answers.lock().unwrap().open = json!([{"release_id": "rel_9", "version": "2.1.0", "systems": ["windows", "macos"],
                "visibility": "public", "open_until": "2027-01-09T00:00:00Z"}]);
    let game = tempfile::tempdir().unwrap();
    next_release(game.path());
    for i in 0..12 {
        write(game.path(), &[(&format!("more/{i:02}.txt"), b"m")]);
    }
    let dir = game.path().display();
    let lines = status(&w, Some("live"), Some(game.path())).await.unwrap();
    assert_eq!(
        lines[..5],
        [
            "Aurora Online, channel live (all players)".to_string(),
            "live has 2.0.5".into(),
            "2.1.0 isn't finished yet (Windows, Mac)".into(),
            String::new(),
            format!("{dir} compared with 2.0.5"),
        ]
    );
    assert_eq!(lines[5], "  ~ game.exe  7 B");
    assert_eq!(lines.iter().filter(|l| l.starts_with("  + ")).count(), 11);
    assert!(lines.contains(&"  + and 4 more".to_string()), "{lines:?}");
    assert!(lines.contains(&"  - old.dll".to_string()), "{lines:?}");
    assert_eq!(
        lines[lines.len() - 3..],
        [
            "  16 files differ, 2 are the same. 2 changes in links, permissions or ludix.toml rules"
                .to_string(),
            String::new(),
            format!("For every detail: ldx diff {dir} --channel live"),
        ]
    );
}

#[tokio::test]
async fn status_says_when_nothing_changed() {
    let w = with_live();
    let game = tempfile::tempdir().unwrap();
    write(
        game.path(),
        &[
            ("keep.txt", b"same"),
            ("game.exe", b"game v1"),
            ("old.dll", b"old"),
            ("settings.ini", b"defaults"),
        ],
    );
    let lines = status(&w, Some("live"), Some(game.path())).await.unwrap();
    let want = format!(
        "{} compared with 2.0.5: nothing changed",
        game.path().display()
    );
    assert_eq!(lines.last(), Some(&want));
}

#[tokio::test]
async fn status_without_a_build_or_a_channel() {
    let w = with_live();
    assert_eq!(
        status(&w, Some("live"), None).await.unwrap(),
        [
            "Aurora Online, channel live (all players)",
            "live has 2.0.5",
            "",
            "To see what changed, name the build: ldx status ./Game",
        ]
    );
    assert_eq!(
        status(&w, None, None).await.unwrap(),
        [
            "Aurora Online. This folder has no channel of its own",
            "  live has 2.0.5 (all players)",
            "To use one of them here: ldx switch live",
        ]
    );
    let e = status(&w, None, Some(Path::new("Game"))).await.unwrap_err();
    assert!(e.ends_with("ldx diff Game --channel live"), "{e}");
    let e = status(&w, Some("beta"), None).await.unwrap_err();
    assert!(
        e.contains("has no channel beta any more") && e.ends_with("ldx switch live"),
        "{e}"
    );
}
