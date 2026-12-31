//! A version pushed in parts from several machines, and `ldx releases finish`, against a small fake `/v1`.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ludix_cli::api::{Api, OpenVersion, Refused};
use ludix_cli::channels::Wait;
use ludix_cli::finish::{finish, open_line, FinishArgs};
use ludix_cli::game_build::{system_of_flag, Input};
use ludix_cli::push::{push_with, PushArgs};
use serde_json::{json, Value};

mod fake;
use fake::*;

const WAIT: Wait = Wait {
    interval: Duration::from_millis(5),
    timeout: Duration::from_secs(20),
};

fn refusal(status: u16, code: &str, detail: Value) -> Answer {
    let body = json!({ "detail": detail }).to_string();
    (status, vec![("X-Ludix-Code", code.to_string())], body)
}

fn ok(v: Value) -> Answer {
    (200, vec![], v.to_string())
}

/// `parts` are the answers of `GET .../parts`, the last one again and again; `finish` answers `POST /releases/finish`.
fn server(parts: Vec<Value>, finish: Answer) -> (Api, Arc<Mutex<Vec<Req>>>) {
    let parts = Mutex::new(parts);
    let (base, seen) = fake_server(move |base, req| {
        let path = req.path.strip_prefix(&p("")).unwrap_or(&req.path);
        match (req.method.as_str(), path) {
            ("POST", "/releases/parts") => {
                let missing: Vec<&Value> = (req.body["builds"].as_array().unwrap().iter())
                    .flat_map(|b| b["files"].as_array().unwrap())
                    .map(|f| &f["sha256"])
                    .collect();
                ok(json!({"release_id": "rel_1", "push_id": "prt_mine", "missing": missing}))
            }
            ("POST", path) if path.ends_with("/upload") => {
                ok(json!({"kind": "single", "url": format!("{base}/storage/x")}))
            }
            ("PUT", "/storage/x") => (200, vec![("ETag", "\"e\"".into())], String::new()),
            ("POST", "/releases/rel_1/parts/prt_mine/finalize") => {
                ok(json!({"status": "verifying"}))
            }
            ("GET", "/releases/rel_1/parts") => {
                let mut parts = parts.lock().unwrap();
                if parts[0].is_null() {
                    return refusal(404, "not_found", json!("release not found"));
                }
                ok(if parts.len() > 1 {
                    parts.remove(0)
                } else {
                    parts[0].clone()
                })
            }
            ("POST", "/releases/finish") => finish.clone(),
            ("GET", "/channels") => ok(json!([])),
            ("GET", "/releases/rel_1") => {
                ok(json!({"release_id": "rel_1", "version": "1.0.0", "status": "published"}))
            }
            ("PUT", "/channels/live") => {
                ok(json!({"channel": "live", "seq": 5, "release_id": "rel_1"}))
            }
            _ => (404, vec![], json!({"detail": "Not Found"}).to_string()),
        }
    });
    (Api::with_base(&base, PID, "ldx_test"), seen)
}

fn state(open: bool, parts: &[(&str, &str, &str)]) -> Value {
    let parts: Vec<Value> = (parts.iter())
        .map(|(system, push, status)| {
            let error =
                (*status == "failed").then_some("Game: the content isn't what was announced");
            json!({"system": system, "push_id": push, "status": status, "error": error})
        })
        .collect();
    json!({"release_id": "rel_1", "open": open, "parts": parts})
}

fn text(e: anyhow::Error) -> String {
    match e.downcast_ref::<Refused>() {
        Some(r) => format!("refused: {r}"),
        None => format!("{e:#}"),
    }
}

/// `ldx push --part` of a Linux build: how it ends, what it printed, and what was sent.
async fn part(api: &Api, private: bool) -> (Result<(), String>, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Game"), b"\x7fELF the game").unwrap();
    let args = PushArgs {
        input: Input::Systems {
            builds: vec![("linux", dir.path().to_path_buf())],
            common: None,
        },
        version: "1.0.0".into(),
        channel: None,
        private,
        part: true,
        config: None,
        notes: None,
        hash_cache: None,
    };
    let out = Captured::default();
    let end = push_with(api, args, WAIT, &out).await.map_err(text);
    let lines = out.out.lock().unwrap().clone();
    (end, lines)
}

fn requests(seen: &Mutex<Vec<Req>>) -> Vec<String> {
    (seen.lock().unwrap().iter())
        .filter(|r| !r.path.ends_with("/progress"))
        .map(|r| format!("{} {}", r.method, r.path.replace(&p(""), "")))
        .collect()
}

fn unused() -> Answer {
    ok(json!({}))
}

#[tokio::test]
async fn a_part_waits_until_it_is_checked() {
    let (api, seen) = server(
        vec![
            state(
                true,
                &[
                    ("linux", "prt_mine", "verifying"),
                    ("macos", "prt_other", "failed"),
                ],
            ),
            state(
                true,
                &[
                    ("linux", "prt_mine", "checked"),
                    ("macos", "prt_other", "failed"),
                ],
            ),
        ],
        unused(),
    );
    let (end, lines) = part(&api, false).await;
    assert_eq!(end, Ok(()), "another machine's failure is its own");
    assert!(
        lines
            .last()
            .unwrap()
            .ends_with("publish it with `ldx releases finish 1.0.0`"),
        "{lines:?}"
    );
    let sent = requests(&seen);
    assert!(
        !sent
            .iter()
            .any(|r| r.contains("/channels") || r.ends_with("rel_1/finalize")),
        "{sent:?}"
    );
    assert_eq!(
        sent.iter()
            .filter(|r| r.as_str() == "GET /releases/rel_1/parts")
            .count(),
        2
    );
    let seen = seen.lock().unwrap();
    let body = &seen
        .iter()
        .find(|r| r.path == p("/releases/parts"))
        .unwrap()
        .body;
    assert_eq!(body["version"], "1.0.0");
    assert_eq!(
        body["private"],
        json!(false),
        "always said: without it the server takes ldx for an old one"
    );
    assert_eq!(body["builds"][0]["system"], "linux");
    assert_eq!(body["builds"][0]["files"][0]["exec"], json!(true));
}

#[tokio::test]
async fn a_part_that_fails_or_is_replaced() {
    let failed = state(true, &[("linux", "prt_mine", "failed")]);
    let (end, _) = part(&server(vec![failed], unused()).0, true).await;
    assert_eq!(
        end.unwrap_err(),
        "the Linux build failed its check: Game: the content isn't what was announced"
    );
    // Replaced: before the version was finished, or by a part it was finished with.
    for open in [true, false] {
        let replaced = state(open, &[("linux", "prt_newer", "checked")]);
        let (end, _) = part(&server(vec![replaced], unused()).0, false).await;
        assert!(end
            .unwrap_err()
            .starts_with("another machine has pushed this part"));
    }
    // A finished version for Windows alone keeps no list of parts, so this Linux build isn't in it.
    let (end, _) = part(&server(vec![state(false, &[])], unused()).0, false).await;
    assert!(end.is_err());
    let finished = state(false, &[("linux", "prt_mine", "checked")]);
    let (end, lines) = part(&server(vec![finished], unused()).0, false).await;
    assert_eq!(end, Ok(()));
    assert_eq!(
        lines.last().unwrap(),
        "added to version 1.0.0, which is finished now"
    );
    let (api, seen) = server(vec![Value::Null], unused());
    let (end, _) = part(&api, false).await;
    assert!(end.unwrap_err().starts_with("version 1.0.0 was deleted"));
    let asked = requests(&seen)
        .iter()
        .filter(|r| r.as_str() == "GET /releases/rel_1/parts")
        .count();
    assert_eq!(asked, 1, "a deleted version doesn't come back");
}

/// The server takes no more files of a part that was replaced or deleted while it was being uploaded.
#[tokio::test]
async fn a_part_that_is_replaced_during_its_upload() {
    let newer = state(true, &[("linux", "prt_newer", "uploading")]);
    let mine = state(true, &[("linux", "prt_mine", "uploading")]);
    for (now, want) in [
        (Some(newer), "another machine has pushed this part"),
        (None, "version 1.0.0 was deleted"),
        (Some(mine), "could not upload Game"),
    ] {
        let (base, _) = fake_server(move |_, req| {
            let path = req.path.strip_prefix(&p("")).unwrap();
            match (req.method.as_str(), path) {
                ("POST", "/releases/parts") => {
                    let missing = &req.body["builds"][0]["files"][0]["sha256"];
                    ok(json!({"release_id": "rel_1", "push_id": "prt_mine", "missing": [missing]}))
                }
                ("GET", "/releases/rel_1/parts") => match &now {
                    Some(state) => ok(state.clone()),
                    None => refusal(404, "not_found", json!("release not found")),
                },
                _ => refusal(
                    422,
                    "not_in_release",
                    json!("blob 12ab is not listed by release rel_1"),
                ),
            }
        });
        let (end, _) = part(&Api::with_base(&base, PID, "t"), false).await;
        let end = end.unwrap_err();
        assert!(end.starts_with(want), "{end}");
    }
}

/// A CI job that runs again: it waits for the version and asks the server to move the channel only forward.
#[tokio::test]
async fn finish_again() {
    let polls = Mutex::new(0);
    let (base, seen) = fake_server(move |_, req| match req.path.strip_prefix(&p("")).unwrap() {
        "/channels" => ok(json!([])),
        "/releases/finish" => {
            ok(json!({"release_id": "rel_1", "status": "verifying", "already_finished": true}))
        }
        "/releases/rel_1" => {
            let mut polls = polls.lock().unwrap();
            *polls += 1;
            let status = if *polls < 3 { "verifying" } else { "published" };
            ok(json!({"release_id": "rel_1", "version": "1.0.0", "status": status}))
        }
        "/channels/live" => refusal(
            409,
            "newer_release",
            json!("The channel live has version 1.5.0."),
        ),
        other => panic!("{other}"),
    });
    let api = Api::with_base(&base, PID, "t");
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "# New").unwrap();
    let args = FinishArgs {
        notes: Some(notes),
        ..finishing(Some("live"))
    };
    let out = Captured::default();
    let end = finish(&api, args, WAIT, &out).await;
    assert_eq!(
        text(end.unwrap_err()),
        "refused: The channel live has version 1.5.0."
    );
    let warned = out.warned.lock().unwrap().join("\n");
    assert!(
        warned.contains("already finished, so its notes weren't changed"),
        "{warned}"
    );
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.iter()
            .filter(|r| r.path == p("/releases/rel_1"))
            .count(),
        3
    );
    let set = seen.last().unwrap();
    assert_eq!(
        set.body,
        json!({"release_id": "rel_1", "only_forward": true})
    );
}

fn finishing(channel: Option<&str>) -> FinishArgs {
    FinishArgs {
        version: "1.0.0".into(),
        require: vec!["windows", "macos"],
        channel: channel.map(str::to_string),
        private: false,
        notes: None,
    }
}

#[tokio::test]
async fn finish_publishes_and_sets_the_channel() {
    let (api, seen) = server(
        vec![],
        ok(json!({"release_id": "rel_1", "status": "verifying"})),
    );
    let out = Captured::default();
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "# New").unwrap();
    let args = FinishArgs {
        notes: Some(notes),
        ..finishing(Some("live"))
    };
    finish(&api, args, WAIT, &out).await.unwrap();
    assert_eq!(
        requests(&seen),
        [
            "GET /channels",
            "POST /releases/finish",
            "GET /releases/rel_1",
            "PUT /channels/live"
        ]
    );
    assert_eq!(
        seen.lock().unwrap()[1].body,
        json!({"version": "1.0.0", "require": ["windows", "macos"], "notes": "# New", "private": false,
               "channel": "live"})
    );
    let lines = out.out.lock().unwrap();
    assert_eq!(
        lines[lines.len() - 2..],
        ["channel live -> seq 5", "release rel_1 version 1.0.0"]
    );
}

#[tokio::test]
async fn the_servers_sentences_are_printed_alone() {
    for (status, code, sentence) in [
        (
            409,
            "parts_missing",
            "Version 1.0.0 has no build for Mac yet.",
        ),
        (
            409,
            "parts_unchecked",
            "The Mac build isn't checked yet. Wait for it, then finish again.",
        ),
        (
            404,
            "not_found",
            "There is no version 1.0.0. Push its parts first.",
        ),
        (
            409,
            "public_channel",
            "The channel live is public, so version 1.0.0 can't be private there.",
        ),
        (409, "game_stopped", "Ludix stopped this game."),
    ] {
        let (api, seen) = server(vec![], refusal(status, code, json!(sentence)));
        let e = finish(&api, finishing(Some("live")), WAIT, &Captured::default()).await;
        assert_eq!(text(e.unwrap_err()), format!("refused: {sentence}"));
        let sent = requests(&seen);
        assert_eq!(
            sent,
            ["GET /channels", "POST /releases/finish"],
            "nothing goes live"
        );
    }
}

#[tokio::test]
async fn refused_names_come_one_a_line() {
    let detail = json!([
        {"system": "macos", "path": "a/b", "error": "a is both a file and a folder"},
        {"path": "x", "error": "trailing slash"},
        {"system": "linux", "path": "", "error": "more than 10,000 links"},
    ]);
    let (base, _) = fake_server(move |_, _| refusal(422, "invalid_paths", detail.clone()));
    let (end, _) = part(&Api::with_base(&base, PID, "t"), false).await;
    assert_eq!(
        end.unwrap_err(),
        "refused: Some file names can't be published:\n  Mac: a/b: a is both a file and a folder\n  \
         x: trailing slash\n  Linux: more than 10,000 links"
    );
}

/// As `ldx push` does: only when the project has private channels and the version goes public.
#[tokio::test]
async fn finish_says_when_a_version_goes_public() {
    for (visibility, channel, private, hint) in [
        ("public", None, false, true),
        ("public", Some("live"), false, true),
        ("public", Some("beta"), false, false),
        ("public", None, true, false),
        ("private", None, false, false),
    ] {
        let (base, _) = fake_server(move |_, req| match req.path.strip_prefix(&p("")).unwrap() {
            "/channels" => ok(json!([
                {"name": "beta", "seq": 1, "release_id": "rel_0", "private": true},
                {"name": "live", "seq": 1, "release_id": "rel_0", "private": false},
            ])),
            "/releases/open" => ok(json!([
                {"release_id": "rel_1", "version": "1.0.0", "visibility": visibility,
                 "open_until": "2027-01-14T10:00:00Z"},
            ])),
            "/releases/finish" => refusal(409, "game_stopped", json!("far enough")),
            other => panic!("{other}"),
        });
        let out = Captured::default();
        let args = FinishArgs {
            private,
            ..finishing(channel)
        };
        let end = finish(&Api::with_base(&base, PID, "t"), args, WAIT, &out).await;
        assert_eq!(text(end.unwrap_err()), "refused: far enough");
        let warned = !out.warned.lock().unwrap().is_empty();
        assert_eq!(warned, hint, "{visibility} {channel:?} {private}");
    }
}

/// A server from before parts: said plainly, and `releases list` and `delete` go on as before.
#[tokio::test]
async fn an_older_server() {
    for status in [404, 405] {
        let (base, _) = fake_server(move |_, req| match req.path.ends_with("/channels") {
            true => ok(json!([])),
            false => (status, vec![], r#"{"detail":"x"}"#.into()),
        });
        let api = Api::with_base(&base, PID, "t");
        let want = Err("this server can't take a version in parts yet".to_string());
        assert_eq!(part(&api, false).await.0, want);
        let end = finish(&api, finishing(None), WAIT, &Captured::default()).await;
        assert_eq!(end.map_err(text), want);
        assert!(api.list_open().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn open_versions_are_listed() {
    let (base, _) = fake_server(|_, req| {
        assert_eq!(req.path, p("/releases/open"));
        ok(
            json!([{"release_id": "rel_1", "version": "1.4.0", "visibility": "public", "total_size": 1610612736,
                   "systems": ["windows", "macos-arm64"], "created_at": "2026-12-31T00:00:00Z",
                   "open_until": "2027-01-14T10:00:00Z"}]),
        )
    });
    let open: Vec<OpenVersion> = Api::with_base(&base, PID, "t").list_open().await.unwrap();
    assert_eq!(
        open_line(&open[0]),
        "rel_1  1.4.0  unfinished  Windows, Mac (Apple silicon)  1.6 GB  deleted on 2027-01-14 unless it is finished"
    );
}

#[test]
fn arguments() {
    assert_eq!(system_of_flag("mac-intel").unwrap(), "macos-x64");
    let run = |args: &[&str]| {
        let out = assert_cmd::Command::cargo_bin("ldx")
            .unwrap()
            .args(args)
            .env("LUDIX_CONFIG_DIR", Path::new("no-such-folder"))
            .env_remove("LUDIX_TOKEN")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let finish = ["releases", "finish", "1"];
    for bad in [
        &["push", "--version", "1", "a", "--part", "--channel", "live"][..],
        &["push", "--version", "1", "a", "--part", "--notes", "n"],
        &[&finish[..], &["--private", "--channel", "live"]].concat(),
        &[&finish[..], &["--require", "windows,macos"]].concat(),
    ] {
        assert_eq!(run(bad).0, Some(2), "{bad:?}: {}", run(bad).1);
    }
    for good in [
        &["push", "--version", "1", "a", "--part", "--private"][..],
        &[
            &finish[..],
            &["--require", "windows,mac,linux", "--channel", "live"],
        ]
        .concat(),
    ] {
        assert!(
            run(good).1.contains("not logged in"),
            "{good:?}: {}",
            run(good).1
        );
    }
}

#[tokio::test]
async fn a_channel_that_isnt_moved_back_says_why() {
    for code in ["newer_release", "already_replaced"] {
        let (base, _) =
            fake_server(move |_, _| refusal(409, code, json!("The channel wasn't changed.")));
        let end = Api::with_base(&base, PID, "t")
            .set_channel("live", "rel_1", true)
            .await;
        assert_eq!(
            text(end.unwrap_err()),
            "refused: The channel wasn't changed."
        );
    }
}
