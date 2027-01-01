//! `ldx patch`: the lists it sends, what it refuses, and what happens when someone else sets the channel meanwhile.

use std::path::Path;
use std::sync::{Arc, Mutex};

use ludix_cli::api::Api;
use ludix_cli::channels::Wait;
use ludix_cli::everyday::Game;
use ludix_cli::patch::{prepare, send, Patch, PatchArgs};
use ludix_cli::syncing::Endpoints;
use ludix_core::hash::sha256_bytes;
use ludix_core::sign::SigningKey;
use ludix_core::testkit::{publish_systems, TestBuild};
use serde_json::{json, Value};

mod fake;
use fake::*;
mod ldx;
use ldx::ldx;

const FAST: Wait = Wait {
    interval: std::time::Duration::from_millis(5),
    timeout: std::time::Duration::from_secs(10),
};

const WIN: TestBuild = TestBuild {
    system: "windows",
    version: "2.0.5",
    files: &[
        ("Game.exe", b"win"),
        ("data/levels.pak", b"levels"),
        ("settings.ini", b"defaults"),
    ],
    exec: &[],
    preserve: &["settings.ini"],
    links: &[],
    remove: &["old.dll"],
};
const LINUX: TestBuild = TestBuild {
    system: "linux",
    version: "2.0.5",
    files: &[
        ("Game.x86_64", b"linux"),
        ("data/levels.pak", b"levels"),
        ("run.sh", b"#!/bin/sh"),
    ],
    exec: &["Game.x86_64", "run.sh"],
    preserve: &[],
    links: &[("latest.pak", "data/levels.pak")],
    remove: &[],
};
const MAC: TestBuild = TestBuild {
    system: "macos",
    version: "2.0.4",
    files: &[
        ("Game.app/Contents/Resources/levels.pak", b"levels"),
        ("Tool.bundle/Contents/_CodeSignature/CodeResources", b"sig"),
        ("Tool.bundle/Contents/data", b"d"),
        ("readme.txt", b"read me"),
    ],
    exec: &[],
    preserve: &[],
    links: &[],
    remove: &[],
};

/// What the server answers beside the files of the releases.
#[derive(Clone)]
struct Answers {
    features: Value,
    set: Answer,
    /// Contents it lacks, whatever was sent; by default, everything it is asked about that isn't in the releases.
    lacks: Vec<String>,
    delete: u16,
}

struct World {
    tmp: tempfile::TempDir,
    game: Game,
    ep: Endpoints,
    seen: Arc<Mutex<Vec<Req>>>,
    answers: Arc<Mutex<Answers>>,
}

fn world(builds: &[TestBuild]) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let key = SigningKey::from_seed([5; 32]);
    let cdn = tmp.path().join("cdn");
    publish_systems(&cdn, &key, PID, "live", 7, builds);
    let held: Vec<String> = (builds.iter())
        .flat_map(|b| b.files.iter().map(|(_, data)| sha256_bytes(data)))
        .collect();
    let served: Vec<Value> = (builds.iter())
        .map(|b| json!({"system": b.system, "release_id": format!("rel_{}", b.version), "version": b.version}))
        .collect();
    let set = json!({"channel": "live", "seq": 8, "release_id": "rel_new"});
    let answers = Arc::new(Mutex::new(Answers {
        features: json!(["expected_seq"]),
        set: (200, vec![], set.to_string()),
        lacks: Vec::new(),
        delete: 204,
    }));
    let (a, root) = (answers.clone(), cdn.clone());
    let (base, seen) = fake_server(move |base, req| {
        let a = a.lock().unwrap().clone();
        let json = |v: Value| (200, vec![], v.to_string());
        let path = req.path.as_str();
        let api = path.strip_prefix(&p("")).unwrap_or(path);
        match (req.method.as_str(), api) {
            ("GET", "") => json(json!({"public_key": key.public_b64(), "features": a.features})),
            ("GET", "/channels") => json(json!([
                {"name": "live", "seq": 7, "release_id": served[0]["release_id"], "version": served[0]["version"],
                 "private": false, "everyone": true, "builds": served}
            ])),
            ("GET", "/releases") => json(json!([])),
            ("GET", "/releases/rel_new") => {
                json(json!({"release_id": "rel_new", "version": "2.0.6", "status": "published"}))
            }
            ("GET", _) if api.starts_with("/releases/rel_") => {
                let rid = api.rsplit('/').next().unwrap();
                json(
                    json!({"release_id": rid, "version": &rid[4..], "status": "published", "visibility": "public"}),
                )
            }
            ("POST", "/releases") => {
                let builds = req.body["builds"].as_array().cloned();
                let sent = builds.unwrap_or_else(|| vec![req.body.clone()]);
                let mut missing: Vec<Value> = (sent.iter())
                    .flat_map(|b| b["files"].as_array().unwrap().clone())
                    .map(|f| f["sha256"].clone())
                    .filter(|sha| !held.iter().any(|h| sha == h))
                    .collect();
                missing.extend(a.lacks.iter().map(|s| json!(s)));
                json(json!({"release_id": "rel_new", "missing": missing}))
            }
            ("POST", _) if api.ends_with("/upload") => {
                let sha = api.split('/').nth(2).unwrap();
                json(json!({"kind": "single", "url": format!("{base}/storage/{sha}")}))
            }
            ("PUT", _) if path.starts_with("/storage/") => {
                (200, vec![("ETag", "\"e\"".into())], String::new())
            }
            ("POST", "/releases/rel_new/finalize") => json(json!({})),
            ("PUT", "/channels/live") => a.set,
            ("DELETE", "/releases/rel_new") => (
                a.delete,
                vec![],
                json!({"detail": "it is used"}).to_string(),
            ),
            ("GET", _) if path.starts_with("/p/") => {
                match std::fs::read_to_string(root.join(path.trim_start_matches('/'))) {
                    Ok(text) => (200, vec![], text),
                    Err(_) => (404, vec![], String::new()),
                }
            }
            _ => (404, vec![], json!({"detail": "not found"}).to_string()),
        }
    });
    World {
        game: Game {
            api: Api::with_base(&base, PID, "ldx_test"),
            token: "ldx_test".into(),
            id: PID.into(),
            name: "Aurora Online".into(),
            flag: String::new(),
        },
        ep: Endpoints {
            api: base.clone(),
            cdn: base,
        },
        tmp,
        seen,
        answers,
    }
}

impl World {
    fn write(&self, path: &str, data: &[u8]) {
        let path = self.tmp.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    /// `ldx patch live --version 2.0.6 <files>` in `win/`, or with `builds` named.
    fn args(&self, files: &[&str], builds: &[(&'static str, &str)]) -> PatchArgs {
        std::fs::create_dir_all(self.tmp.path().join("win")).unwrap();
        PatchArgs {
            channel: "live".into(),
            version: "2.0.6".into(),
            files: files.iter().map(|f| f.to_string()).collect(),
            builds: (builds.iter())
                .map(|(s, p)| (*s, self.tmp.path().join(p)))
                .collect(),
            common: None,
            here: self.tmp.path().join("win"),
            notes: None,
        }
    }

    async fn prepare(&self, args: &PatchArgs) -> Result<Option<Patch>, String> {
        let r = prepare(&self.ep, &self.game, args).await;
        r.map_err(|e| format!("{e:#}"))
    }

    async fn ready(&self, args: &PatchArgs) -> Patch {
        self.prepare(args)
            .await
            .unwrap()
            .expect("something to patch")
    }

    async fn refused(&self, args: &PatchArgs) -> String {
        let e = self.prepare(args).await.expect_err("refused");
        assert!(self.sent("").is_empty(), "nothing was sent");
        e
    }

    async fn send(&self, patch: Patch) -> Result<Vec<String>, String> {
        let out = Captured::default();
        let r = send(&self.game, patch, FAST, &out).await;
        r.map_err(|e| format!("{e:#}"))?;
        Ok(out.out.into_inner().unwrap())
    }

    /// The requests that aren't reads, whose path ends with `end`.
    fn sent(&self, end: &str) -> Vec<(String, String, Value)> {
        let seen = self.seen.lock().unwrap();
        (seen.iter())
            .filter(|r| r.method != "GET" && r.path.ends_with(end))
            .map(|r| (r.method.clone(), r.path.clone(), r.body.clone()))
            .collect()
    }
}

fn file(path: &str, data: &[u8], policy: &str) -> Value {
    json!({"path": path, "size": data.len(), "sha256": sha256_bytes(data), "policy": policy})
}

#[tokio::test]
async fn one_file_is_replaced_and_the_rest_sent_as_it_was() {
    let w = world(&[WIN]);
    w.write("win/data/levels.pak", b"new levels");
    w.write("win/Game.exe", b"changed, but not named");
    w.write(
        "win/ludix.toml",
        b"ignore = [\"data/\"]\nremove = [\"logs/\"]",
    );
    let patch = w.ready(&w.args(&["DATA/levels.pak"], &[])).await;
    assert_eq!(
        patch.lines,
        [
            "Aurora Online: 2.0.6 is 2.0.5 from live with 1 file replaced",
            "  ~ data/levels.pak  10 B (was 6 B)",
            "The other 2 files stay as they are in 2.0.5.",
        ]
    );
    assert_eq!(
        patch.question,
        "Publish 2.0.6 and give it to all players on live? [y/N] "
    );
    assert!(w.sent("").is_empty(), "nothing is sent before the answer");

    let said = w.send(patch).await.unwrap();
    assert_eq!(said.last().unwrap(), "live has 2.0.6");
    let (_, _, body) = w.sent("/releases").remove(0);
    let want = json!([
        file("Game.exe", b"win", "managed"),
        file("data/levels.pak", b"new levels", "managed"),
        file("settings.ini", b"defaults", "preserve"),
    ]);
    assert_eq!(body["files"], want);
    assert_eq!(
        body["remove"],
        json!(["old.dll"]),
        "the version's, not the folder's"
    );
    assert_eq!(body["private"], json!(false));
    assert_eq!(w.sent("/upload").len(), 1);
    let (_, _, set) = w.sent("/channels/live").remove(0);
    assert_eq!(set, json!({"release_id": "rel_new", "expected_seq": 7}));
}

#[tokio::test]
async fn every_build_of_the_version_is_in_the_new_one() {
    let w = world(&[WIN, LINUX]);
    w.write("lin/data/levels.pak", b"new levels");
    w.write("lin/run.sh", b"#!/bin/bash");
    let args = w.args(&["data/levels.pak", "run.sh"], &[("linux", "lin")]);
    let patch = w.ready(&args).await;
    assert_eq!(
        patch.lines,
        [
            "Aurora Online: 2.0.6 is 2.0.5 from live with 2 files replaced",
            "  ~ data/levels.pak  10 B (was 6 B)  Linux",
            "  ~ run.sh  11 B (was 9 B)  Linux",
            "The other 4 files stay as they are in 2.0.5.",
            "Windows has the same data/levels.pak, and it isn't changed.",
        ]
    );
    w.send(patch).await.unwrap();
    let (_, _, body) = w.sent("/releases").remove(0);
    let (win, lin) = (&body["builds"][0], &body["builds"][1]);
    assert_eq!(win["system"], "windows");
    assert_eq!(
        win["files"][1],
        file("data/levels.pak", b"levels", "managed")
    );
    assert_eq!(win["remove"], json!(["old.dll"]));
    let mut run = file("run.sh", b"#!/bin/bash", "managed");
    run["exec"] = json!(true);
    assert_eq!(lin["files"][2], run, "run permission is kept");
    assert_eq!(
        lin["links"],
        json!([{"path": "latest.pak", "target": "data/levels.pak"}])
    );
    assert_eq!(lin["remove"], json!([]), "sent, though empty");
}

#[tokio::test]
async fn common_files_go_into_every_build_that_has_them() {
    let w = world(&[WIN, LINUX]);
    w.write("shared/data/levels.pak", b"new levels");
    let mut args = w.args(&["data/levels.pak"], &[]);
    args.common = Some(w.tmp.path().join("shared"));
    let patch = w.ready(&args).await;
    assert_eq!(
        patch.lines[1],
        "  ~ data/levels.pak  10 B (was 6 B)  Windows, Linux"
    );
    assert_eq!(patch.lines.len(), 3, "{:?}", patch.lines);
    w.send(patch).await.unwrap();
    assert_eq!(w.sent("/upload").len(), 1, "the same content is sent once");
}

#[tokio::test]
async fn systems_on_different_versions() {
    let w = world(&[WIN, MAC]);
    w.write("mac/readme.txt", b"new text");
    w.write("win/data/levels.pak", b"new levels");
    let e = w.refused(&w.args(&["readme.txt"], &[])).await;
    assert_eq!(
        e,
        "live has builds for Windows and Mac, from different versions. Say which one, for example --windows build/game"
    );
    let both = [("windows", "win"), ("macos", "mac")];
    let e = w.refused(&w.args(&["readme.txt"], &both)).await;
    assert_eq!(
        e,
        "on live, Windows is on 2.0.5 and Mac is on 2.0.4. Patch one version at a time"
    );
    let e = w
        .refused(&w.args(&["readme.txt"], &[("linux", "mac")]))
        .await;
    assert_eq!(e, "live has no Linux build");

    let patch = w.ready(&w.args(&["readme.txt"], &[("macos", "mac")])).await;
    assert_eq!(
        patch.lines[0],
        "Aurora Online: 2.0.6 is 2.0.4 from live with 1 file replaced"
    );
    assert_eq!(
        patch.lines.last().unwrap(),
        "Windows players stay on 2.0.5. This patch has no Windows build."
    );
    w.send(patch).await.unwrap();
    let (_, _, body) = w.sent("/releases").remove(0);
    let builds = body["builds"].as_array().unwrap();
    assert_eq!((builds.len(), &builds[0]["system"]), (1, &json!("macos")));
}

#[tokio::test]
async fn signed_files_of_a_mac_build_are_refused() {
    let w = world(&[MAC]);
    w.write("mac/Game.app/Contents/Resources/levels.pak", b"new");
    w.write("mac/Tool.bundle/Contents/data", b"new");
    for path in [
        "Game.app/Contents/Resources/levels.pak",
        "Tool.bundle/Contents/data",
    ] {
        let e = w.refused(&w.args(&[path], &[("macos", "mac")])).await;
        assert!(
            e.starts_with(&format!("{path} is inside a Mac app\n")),
            "{e}"
        );
    }
    let app = [("macos", "mac/Game.app")];
    let e = w
        .refused(&w.args(&["Contents/Resources/levels.pak"], &app))
        .await;
    assert!(e.contains("is inside a Mac app"), "{e}");
}

#[tokio::test]
async fn files_that_cant_be_replaced() {
    let w = world(&[WIN]);
    w.write("win/data/levls.pak", b"x");
    w.write("win/new.txt", b"x");
    let only = "\npatch only replaces files. To add files, use ldx push";
    for (path, want) in [
        (
            "data/levls.pak",
            format!("data/levls.pak isn't in 2.0.5. Did you mean data/levels.pak?{only}"),
        ),
        ("new.txt", format!("new.txt isn't in 2.0.5{only}")),
        ("data", "data is a folder. Name the files in it".into()),
    ] {
        assert_eq!(w.refused(&w.args(&[path], &[])).await, want);
    }
    let e = w.refused(&w.args(&["Game.exe"], &[])).await;
    assert!(e.starts_with("there is no Game.exe in "), "{e}");
    let e = w.refused(&w.args(&["../win/new.txt"], &[])).await;
    assert!(e.contains("by its path in the game"), "{e}");
}

#[tokio::test]
async fn secrets_are_refused_as_in_a_push() {
    let env = TestBuild {
        files: &[("Game.exe", b"win"), (".env", b"A=1")],
        preserve: &[],
        ..WIN
    };
    let w = world(&[env]);
    w.write("win/.env", b"A=2");
    let e = w.refused(&w.args(&[".env"], &[])).await;
    assert!(e.contains("left out of every push"), "{e}");
    w.write("win/ludix.toml", b"include = [\".env\"]");
    w.ready(&w.args(&[".env"], &[])).await;
}

#[tokio::test]
async fn the_same_content_is_nothing_to_patch() {
    let w = world(&[WIN]);
    w.write("win/data/levels.pak", b"levels");
    let args = w.args(&["data/levels.pak"], &[]);
    assert!(w.prepare(&args).await.unwrap().is_none());
    w.write("win/settings.ini", b"new");
    let patch = w
        .ready(&w.args(&["data/levels.pak", "settings.ini"], &[]))
        .await;
    assert_eq!(
        patch.lines[1..],
        [
            "  ~ settings.ini  3 B (was 8 B)",
            "The other 2 files stay as they are in 2.0.5.",
            "settings.ini is preserved: only new installs get this one.",
        ]
    );
}

#[tokio::test]
async fn an_older_server_is_refused_first() {
    let w = world(&[WIN]);
    w.answers.lock().unwrap().features = Value::Null;
    let e = w.refused(&w.args(&["Game.exe"], &[])).await;
    assert_eq!(
        e,
        "Ludix can't do this yet. Try again later, or use ldx push"
    );
    assert_eq!(w.seen.lock().unwrap().len(), 1);
}

fn changed() -> Answer {
    let body = json!({"detail": "The channel live changed after you looked."}).to_string();
    (409, vec![("X-Ludix-Code", "channel_changed".into())], body)
}

#[tokio::test]
async fn a_change_meanwhile_deletes_the_patch() {
    for (delete, want) in [
        (204, "2.0.6 was not given to anyone and has been deleted."),
        (409, "To delete it: ldx releases delete 2.0.6"),
    ] {
        let w = world(&[WIN]);
        w.write("win/Game.exe", b"new");
        let patch = w.ready(&w.args(&["Game.exe"], &[])).await;
        {
            let mut a = w.answers.lock().unwrap();
            (a.set, a.delete) = (changed(), delete);
        }
        let e = w.send(patch).await.unwrap_err();
        assert!(
            e.starts_with("live changed while you were patching: it has 2.0.5 now."),
            "{e}"
        );
        assert!(e.contains(want), "{e}");
        let deleted = w.sent("/releases/rel_new");
        assert_eq!((deleted.len(), deleted[0].0.as_str()), (1, "DELETE"));
    }
}

#[tokio::test]
async fn a_version_that_was_deleted_meanwhile_publishes_nothing() {
    let w = world(&[WIN]);
    w.write("win/Game.exe", b"new");
    let patch = w.ready(&w.args(&["Game.exe"], &[])).await;
    w.answers.lock().unwrap().lacks = vec![sha256_bytes(b"levels")];
    let e = w.send(patch).await.unwrap_err();
    assert!(
        e.starts_with("2.0.5 was deleted while you were patching it."),
        "{e}"
    );
    assert!(w.sent("/upload").is_empty() && w.sent("/finalize").is_empty());
}

#[test]
fn a_script_must_pass_yes() {
    let args = ["patch", "live", "--version", "2.0.6", "a.txt"];
    let out = ldx()
        .current_dir(Path::new("."))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "error: ldx can't ask here. Pass --yes to patch without asking\n"
    );
}
