//! ldx 0.6 `sync` and `verify` of a private channel: with a project token, a channel the list calls private is read
//! through `/play/v1` with that token; everything else reads the public CDN as before. `ldx`'s API and CDN URLs are
//! build-time constants, so these drive the library with `Endpoints` given by the test: `FakePlayApi` stands in for
//! the API host (`/v1` channel list and `/play/v1`) and the vault, and a small file server for the CDN.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ludix_cli::syncing::{run_sync_at, run_verify_at, Endpoints, RemoteArgs};
use ludix_core::model::Policy;
use ludix_core::sign::SigningKey;
use ludix_core::testkit::{
    publish_dir, publish_systems, FakeHost, FakePlayApi, FakeRequest, TestBuild,
};
use serde_json::{json, Value};

const PID: &str = "prj_test";
const TOKEN: &str = "ldx_secret_project_token";

/// One request the fake CDN saw: path and lowercase headers.
type CdnSeen = Arc<Mutex<Vec<(String, BTreeMap<String, String>)>>>;

/// A public CDN serving `root` (the spec 5.1 layout); records every request.
fn fake_cdn(root: PathBuf) -> (String, CdnSeen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: CdnSeen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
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
            log.lock().unwrap().push((path.clone(), headers));
            let file = path
                .trim_start_matches('/')
                .split('/')
                .fold(root.clone(), |p, seg| p.join(seg));
            let (status, body) = match std::fs::read(&file) {
                Ok(b) if !path.contains("..") => ("200 OK", b),
                _ => ("404 Not Found", Vec::new()),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    (base, seen)
}

struct World {
    _public: tempfile::TempDir,
    private: tempfile::TempDir,
    install: tempfile::TempDir,
    key: SigningKey,
    play: FakePlayApi,
    cdn: String,
    cdn_seen: CdnSeen,
}

impl World {
    fn endpoints(&self) -> Endpoints {
        Endpoints {
            api: self.play.api.as_str().to_string(),
            cdn: self.cdn.clone(),
        }
    }

    fn args(&self, channel: &str, token: Option<&str>) -> RemoteArgs {
        RemoteArgs {
            project: PID.into(),
            public_key: self.key.public_b64(),
            channel: channel.into(),
            token: token.map(str::to_string),
            system: None,
        }
    }

    fn cdn_requests(&self) -> usize {
        self.cdn_seen.lock().unwrap().len()
    }

    fn cdn_asked(&self, path: &str) -> bool {
        self.cdn_seen.lock().unwrap().iter().any(|(p, _)| p == path)
    }

    fn assert_no_token_on_cdn(&self) {
        for (p, h) in self.cdn_seen.lock().unwrap().iter() {
            assert!(
                !h.contains_key("authorization"),
                "Authorization sent to the CDN: {p}"
            );
            assert!(
                !h.values().any(|v| v.contains(TOKEN)),
                "token sent to the CDN: {p}"
            );
        }
    }

    fn api_requests(&self) -> Vec<FakeRequest> {
        self.play
            .requests()
            .into_iter()
            .filter(|r| r.host == FakeHost::Api)
            .collect()
    }

    fn blob_requests(&self) -> Vec<FakeRequest> {
        self.play
            .requests()
            .into_iter()
            .filter(|r| r.host == FakeHost::Blob)
            .collect()
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.install.path().join(rel)).unwrap()
    }
}

fn channel_list() -> Value {
    json!([
        {"name": "live", "seq": 1, "release_id": "rel_live", "version": "1.0.0", "private": false, "label": null},
        {"name": "beta", "seq": 1, "release_id": "rel_beta", "version": "2.0.0", "private": true, "label": "Beta"},
    ])
}

/// `live` (public) is on the CDN; `beta` (private) only behind `/play/v1`.
async fn world() -> World {
    let public = tempfile::tempdir().unwrap();
    let private = tempfile::tempdir().unwrap();
    let key = SigningKey::from_seed([9; 32]);
    publish_dir(
        public.path(),
        &key,
        PID,
        "live",
        1,
        "1.0.0",
        &[("game.exe", b"public game", Policy::Managed)],
        &[],
    );
    publish_dir(
        private.path(),
        &key,
        PID,
        "beta",
        1,
        "2.0.0",
        &[
            ("game.exe", b"private game", Policy::Managed),
            ("data/level.bin", b"private level data", Policy::Managed),
        ],
        &[],
    );
    let play = FakePlayApi::start(private.path()).await;
    play.set_channel_list(Some((200, channel_list())));
    let (cdn, cdn_seen) = fake_cdn(public.path().to_path_buf());
    World {
        _public: public,
        private,
        install: tempfile::tempdir().unwrap(),
        key,
        play,
        cdn,
        cdn_seen,
    }
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

#[tokio::test]
async fn sync_private_channel_uses_play_api() {
    let w = world().await;
    run_sync_at(
        &w.endpoints(),
        &w.args("beta", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(w.read("game.exe"), b"private game");
    assert_eq!(w.read("data/level.bin"), b"private level data");

    let api = w.api_requests();
    assert!(
        api.iter()
            .any(|r| r.method == "GET" && r.path == format!("/v1/projects/{PID}/channels")),
        "{api:?}"
    );
    let play: Vec<_> = api
        .iter()
        .filter(|r| r.path.starts_with("/play/v1/"))
        .collect();
    assert!(
        play.iter()
            .any(|r| r.path == format!("/play/v1/p/{PID}/channels/beta.json")),
        "{play:?}"
    );
    for r in &api {
        assert_eq!(r.headers.get("authorization"), Some(&bearer()), "{r:?}");
        assert!(!r.headers.contains_key("x-ludix-device"), "{r:?}");
    }
    assert_eq!(w.cdn_requests(), 0, "a private channel never reads the CDN");
}

#[tokio::test]
async fn token_never_sent_to_blob_urls() {
    let w = world().await;
    w.play.presign_vault_urls(true);
    // One blob comes back as a public-CDN style URL, the other as a vault URL.
    w.play
        .make_public(&ludix_core::hash::sha256_bytes(b"private level data"));
    run_sync_at(
        &w.endpoints(),
        &w.args("beta", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await
    .unwrap();
    let blobs = w.blob_requests();
    assert!(blobs.iter().any(|r| r.path.starts_with("/v/")), "{blobs:?}");
    assert!(
        blobs.iter().any(|r| r.path.starts_with("/cdn/")),
        "{blobs:?}"
    );
    for r in &blobs {
        assert!(!r.headers.contains_key("authorization"), "{r:?}");
        assert!(!r.headers.contains_key("x-ludix-device"), "{r:?}");
        assert!(
            !r.headers.values().any(|v| v.contains(TOKEN)),
            "token leaked to {r:?}"
        );
    }
    assert_eq!(w.cdn_requests(), 0);
}

#[tokio::test]
async fn sync_public_channel_reads_cdn_as_before() {
    let w = world().await;
    run_sync_at(
        &w.endpoints(),
        &w.args("live", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(w.read("game.exe"), b"public game");
    let cdn = w.cdn_seen.lock().unwrap().clone();
    assert!(
        cdn.iter()
            .any(|(p, _)| p == &format!("/p/{PID}/channels/live.json")),
        "{cdn:?}"
    );
    for (p, h) in &cdn {
        assert!(
            !h.contains_key("authorization"),
            "token sent to the CDN: {p}"
        );
    }
    // Only the channel list on the API: nothing through /play/v1.
    let api = w.api_requests();
    assert!(api.iter().all(|r| r.path.starts_with("/v1/")), "{api:?}");
    assert!(w.blob_requests().is_empty());
}

#[tokio::test]
async fn sync_without_token_reads_cdn_as_before() {
    let w = world().await;
    run_sync_at(
        &w.endpoints(),
        &w.args("live", None),
        w.install.path(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(w.read("game.exe"), b"public game");
    assert!(w.cdn_requests() > 0);
    assert!(w.play.requests().is_empty(), "no token: no API call at all");
}

#[tokio::test]
async fn sync_private_channel_without_token_fails_like_a_missing_channel() {
    let w = world().await;
    let err = run_sync_at(
        &w.endpoints(),
        &w.args("beta", None),
        w.install.path(),
        false,
    )
    .await
    .unwrap_err();
    assert!(format!("{err:#}").contains("beta"), "{err:#}");
    assert!(w.play.requests().is_empty());
    assert!(w.cdn_asked(&format!("/p/{PID}/channels/beta.json")));
    assert!(!w.install.path().join("game.exe").exists());
}

/// A 403 on the channel list: the token is another project's (say `LUDIX_TOKEN` for A, `--project B`). That is
/// "no credentials for this project", so `ldx` reads the CDN tokenless, as 0.5 did.
#[tokio::test]
async fn sync_with_another_projects_token_reads_cdn_tokenless() {
    let w = world().await;
    w.play.set_channel_list(Some((
        403,
        json!({"detail": "token not valid for this project"}),
    )));
    run_sync_at(
        &w.endpoints(),
        &w.args("live", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(w.read("game.exe"), b"public game");
    assert!(w.cdn_asked(&format!("/p/{PID}/channels/live.json")));
    w.assert_no_token_on_cdn();
    assert!(w.api_requests().iter().all(|r| r.path.starts_with("/v1/")));
}

#[tokio::test]
async fn private_channel_with_another_projects_token_fails_as_missing() {
    let w = world().await;
    w.play.set_channel_list(Some((
        403,
        json!({"detail": "token not valid for this project"}),
    )));
    let err = run_sync_at(
        &w.endpoints(),
        &w.args("beta", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await
    .unwrap_err();
    assert!(format!("{err:#}").contains("beta"), "{err:#}");
    assert!(w.cdn_asked(&format!("/p/{PID}/channels/beta.json")));
    w.assert_no_token_on_cdn();
    assert!(
        w.api_requests()
            .iter()
            .all(|r| !r.path.starts_with("/play/v1/")),
        "no /play/v1 request"
    );
    assert!(w.blob_requests().is_empty());
    assert!(!w.install.path().join("game.exe").exists());
}

#[tokio::test]
async fn sync_fails_when_token_is_refused_401() {
    let w = world().await;
    w.play
        .set_channel_list(Some((401, json!({"detail": "Invalid token"}))));
    let res = run_sync_at(
        &w.endpoints(),
        &w.args("live", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await;
    assert!(res.is_err(), "401 stays fail-closed");
    assert_eq!(w.cdn_requests(), 0);
}

#[tokio::test]
async fn sync_fails_when_channel_list_unreadable() {
    let w = world().await;
    w.play
        .set_channel_list(Some((500, json!({"detail": "Internal Server Error"}))));
    let res = run_sync_at(
        &w.endpoints(),
        &w.args("beta", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await;
    assert!(res.is_err());
    assert_eq!(w.cdn_requests(), 0, "never falls back to the CDN");
    assert!(
        w.api_requests()
            .iter()
            .all(|r| !r.path.starts_with("/play/v1/")),
        "an unclassified channel is not read at all"
    );
    assert!(!w.install.path().join("game.exe").exists());

    // The same for a public channel name: an unreadable list is never a guess.
    let res = run_sync_at(
        &w.endpoints(),
        &w.args("live", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await;
    assert!(res.is_err());
    assert_eq!(w.cdn_requests(), 0);
}

#[tokio::test]
async fn sync_private_channel_checks_the_signature() {
    let w = world().await;
    // The manifest served by /play/v1 carries another key's signature (a bad pointer signature would be refetched
    // for over a minute before failing; the manifest's fails at once).
    let releases = w.private.path().join("p").join(PID).join("releases");
    let manifest = std::fs::read_dir(&releases)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "json"))
        .unwrap();
    let other = SigningKey::from_seed([1; 32]);
    let mut sig = manifest.clone().into_os_string();
    sig.push(".sig");
    std::fs::write(
        &sig,
        other.sign(&std::fs::read(&manifest).unwrap()).as_bytes(),
    )
    .unwrap();
    let res = run_sync_at(
        &w.endpoints(),
        &w.args("beta", Some(TOKEN)),
        w.install.path(),
        false,
    )
    .await;
    let err = res.unwrap_err();
    assert!(
        format!("{err:#}").to_lowercase().contains("signature"),
        "{err:#}"
    );
    assert!(!w.install.path().join("game.exe").exists());
}

#[tokio::test]
async fn verify_private_channel_uses_play_api() {
    let w = world().await;
    let ep = w.endpoints();
    let args = w.args("beta", Some(TOKEN));
    assert_eq!(
        run_verify_at(&ep, &args, w.install.path()).await.unwrap(),
        2
    );
    assert!(
        !w.install.path().join("game.exe").exists(),
        "verify downloads nothing"
    );
    run_sync_at(&ep, &args, w.install.path(), false)
        .await
        .unwrap();
    assert_eq!(
        run_verify_at(&ep, &args, w.install.path()).await.unwrap(),
        0
    );
    std::fs::write(w.install.path().join("game.exe"), b"tampered").unwrap();
    assert_eq!(
        run_verify_at(&ep, &args, w.install.path()).await.unwrap(),
        1
    );
    for r in w.api_requests() {
        assert_eq!(r.headers.get("authorization"), Some(&bearer()), "{r:?}");
        assert!(!r.headers.contains_key("x-ludix-device"), "{r:?}");
    }
    assert_eq!(w.cdn_requests(), 0);
}

/// A private channel's builds for several systems, each read through the API.
#[tokio::test]
async fn a_private_channel_with_several_systems() {
    let w = world().await;
    let win = TestBuild {
        system: "windows",
        version: "3",
        files: &[("game.exe", b"private windows")],
        exec: &[],
        preserve: &[],
        links: &[],
        remove: &[],
    };
    let linux = TestBuild {
        system: "linux",
        files: &[("game", b"private linux")],
        exec: &["game"],
        ..win
    };
    let private = w.private.path();
    publish_systems(private, &w.key, PID, "beta", 2, &[win, linux]);
    let mut args = w.args("beta", Some(TOKEN));
    args.system = Some("linux");
    run_sync_at(&w.endpoints(), &args, w.install.path(), false)
        .await
        .unwrap();
    assert_eq!(w.read("game"), b"private linux");
    args.system = None;
    let bad = run_verify_at(&w.endpoints(), &args, w.install.path()).await;
    assert_eq!(bad.unwrap(), 0);
    assert_eq!(w.cdn_requests(), 0, "a private channel never reads the CDN");
}
