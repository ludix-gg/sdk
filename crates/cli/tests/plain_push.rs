//! `ldx push` without `--channel`: to the folder's channel when a person runs it, and exactly as before in a script.

use std::path::Path;
use std::sync::{Arc, Mutex};

use ludix_cli::api::Api;
use ludix_cli::channels::Wait;
use ludix_cli::everyday::Game;
use ludix_cli::folders::{key_of, remember_sent, Entry, Folders, Sent};
use ludix_cli::game_build::Input;
use ludix_cli::plain_push::{agree, Plan};
use ludix_cli::push::{push_agreed, Agreed, PushArgs};
use serde_json::{json, Value};

mod fake;
use fake::*;
mod ldx;
use ldx::ldx;

const FAST: Wait = Wait {
    interval: std::time::Duration::from_millis(5),
    timeout: std::time::Duration::from_secs(10),
};

fn build(system: &str, release_id: &str, version: &str) -> Value {
    json!({"system": system, "release_id": release_id, "version": version})
}

/// `live` has 2.0.5 for Windows and Mac, `beta` needs an invite.
fn channels() -> Value {
    json!([
        {"name": "beta", "seq": 3, "release_id": "rel_b", "version": "2.1.0", "private": true, "everyone": false},
        {"name": "live", "seq": 7, "release_id": "rel_a", "version": "2.0.5", "private": false, "everyone": true,
         "builds": [build("windows", "rel_a", "2.0.5"), build("macos", "rel_a", "2.0.5")]},
    ])
}

/// What changes between two requests for the channel list, and the answer to `PUT /channels/live`.
struct Server {
    lists: Vec<Value>,
    set: Answer,
    features: Value,
}

impl Default for Server {
    fn default() -> Server {
        let set = json!({"channel": "live", "seq": 8, "release_id": "rel_1"});
        Server {
            lists: vec![channels()],
            set: (200, vec![], set.to_string()),
            features: json!(["expected_seq"]),
        }
    }
}

fn serve(s: Server) -> (Game, Arc<Mutex<Vec<Req>>>) {
    let asked = Mutex::new(0);
    let (base, seen) = fake_server(move |_, req| {
        let json = |v: Value| (200, vec![], v.to_string());
        match (req.method.as_str(), &req.path) {
            ("GET", path) if *path == p("/channels") => {
                let mut n = asked.lock().unwrap();
                let list = s.lists[(*n).min(s.lists.len() - 1)].clone();
                *n += 1;
                json(list)
            }
            ("GET", path) if *path == p("") => json(json!({"features": s.features})),
            ("GET", path) if *path == p("/releases") => json(json!([
                {"release_id": "rel_a", "version": "2.0.5", "status": "published"}
            ])),
            ("POST", path) if *path == p("/releases") => {
                json(json!({"release_id": "rel_1", "missing": []}))
            }
            ("POST", path) if *path == p("/releases/rel_1/finalize") => json(json!({})),
            ("GET", path) if *path == p("/releases/rel_1") => {
                json(json!({"release_id": "rel_1", "version": "2.1.0", "status": "published"}))
            }
            ("PUT", path) if *path == p("/channels/live") => s.set.clone(),
            _ => (404, vec![], json!({"detail": "not found"}).to_string()),
        }
    });
    let game = Game {
        api: Api::with_base(&base, PID, "ldx_test"),
        token: "ldx_test".into(),
        id: PID.into(),
        name: "Aurora Online".into(),
        flag: String::new(),
    };
    (game, seen)
}

/// What [`agree`] answers, what it asked, and what it printed.
async fn agreed(
    game: &Game,
    channel: &str,
    version: &str,
    yes: bool,
    answer: bool,
) -> (Result<Option<Agreed>, String>, Vec<String>, Vec<String>) {
    let asked = Mutex::new(Vec::new());
    let ask = |q: &str| {
        asked.lock().unwrap().push(q.to_string());
        Ok(answer)
    };
    let input = Input::Plain("Game".into());
    let plan = Plan {
        channel,
        version,
        input: &input,
        yes,
    };
    let out = Captured::default();
    let r = agree(game, plan, &ask, &out).await;
    (
        r.map_err(|e| format!("{e:#}")),
        asked.into_inner().unwrap(),
        out.out.into_inner().unwrap(),
    )
}

#[tokio::test]
async fn all_players_ask_first() {
    let (game, seen) = serve(Server::default());
    let text = "Aurora Online, channel live\n\
                live has 2.0.5. All players on live get 2.1.0 as soon as it is ready.\n\
                Mac players stay on 2.0.5. This push has no Mac build.\n\
                Continue? [y/N] ";
    let (r, asked, said) = agreed(&game, "live", "2.1.0", false, true).await;
    let want = Agreed {
        seq: 7,
        checked: true,
        flag: String::new(),
    };
    assert_eq!(r, Ok(Some(want.clone())));
    assert_eq!((asked, said), (vec![text.to_string()], vec![]));
    let (r, asked, _) = agreed(&game, "live", "2.1.0", false, false).await;
    assert_eq!((r, asked.len()), (Ok(None), 1), "no");
    let (r, asked, said) = agreed(&game, "live", "2.1.0", true, false).await;
    assert_eq!(
        (r, asked.len(), said.len()),
        (Ok(Some(want)), 0, 3),
        "--yes"
    );
    assert!(seen.lock().unwrap().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn testers_with_an_invite_are_named_without_a_question() {
    let (game, _) = serve(Server::default());
    let (r, asked, said) = agreed(&game, "beta", "2.2.0", false, false).await;
    assert_eq!(r.unwrap().unwrap().seq, 3);
    assert_eq!(asked, [""; 0]);
    assert_eq!(
        said,
        [
            "Aurora Online, channel beta",
            "beta has 2.1.0. Testers with an invite to beta get 2.2.0 as soon as it is ready.",
        ]
    );
}

#[tokio::test]
async fn an_older_server_asks_for_every_channel() {
    let (game, _) = serve(Server {
        lists: vec![json!([
            {"name": "beta", "seq": 3, "release_id": "rel_b", "version": "2.1.0", "private": true}
        ])],
        features: Value::Null,
        ..Server::default()
    });
    let (r, asked, _) = agreed(&game, "beta", "2.2.0", false, true).await;
    assert!(!r.unwrap().unwrap().checked);
    assert!(
        asked[0].contains("Players on the private channel beta get 2.2.0"),
        "{asked:?}"
    );
}

#[tokio::test]
async fn refused_before_the_question() {
    let (game, _) = serve(Server::default());
    for (channel, version, want) in [
        ("gone", "2.1.0", "has no channel gone any more"),
        ("live", "2.0.5", "version 2.0.5 is published already"),
    ] {
        let (r, asked, _) = agreed(&game, channel, version, false, true).await;
        let e = r.unwrap_err();
        assert!(e.contains(want) && asked.is_empty(), "{e}");
    }
}

/// Pushes 2.1.0 to live, agreed to at seq 7.
async fn push(game: &Game, checked: bool) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.exe"), b"game").unwrap();
    let args = PushArgs {
        input: dir.path().into(),
        version: "2.1.0".into(),
        channel: Some("live".into()),
        private: false,
        part: false,
        config: None,
        notes: None,
        hash_cache: None,
    };
    let agreed = Agreed {
        seq: 7,
        checked,
        flag: " --project prj_test".into(),
    };
    let out = Captured::default();
    let r = push_agreed(&game.api, args, &agreed, FAST, &out).await;
    let warned = out.warned.into_inner().unwrap();
    assert!(warned.is_empty(), "who gets it was said before: {warned:?}");
    r.map_err(|e| format!("{e:#}"))
}

fn writes(seen: &Mutex<Vec<Req>>) -> Vec<(String, Value)> {
    let seen = seen.lock().unwrap();
    let writes = seen.iter().filter(|r| r.method == "PUT");
    writes.map(|r| (r.path.clone(), r.body.clone())).collect()
}

#[tokio::test]
async fn the_channel_is_set_only_as_it_was_shown() {
    let (game, seen) = serve(Server::default());
    push(&game, true).await.unwrap();
    let with = json!({"release_id": "rel_1", "expected_seq": 7});
    assert_eq!(writes(&seen), [(p("/channels/live"), with)]);

    let (game, seen) = serve(Server::default());
    push(&game, false).await.unwrap();
    let without = json!({"release_id": "rel_1"});
    assert_eq!(
        writes(&seen),
        [(p("/channels/live"), without)],
        "old server"
    );
}

fn moved() -> Value {
    json!([{"name": "live", "seq": 8, "release_id": "rel_c", "version": "2.0.6", "everyone": true}])
}

#[tokio::test]
async fn a_change_during_the_upload_leaves_the_channel_alone() {
    let (game, seen) = serve(Server {
        lists: vec![channels(), moved()],
        set: (
            409,
            vec![("X-Ludix-Code", "channel_changed".into())],
            json!({"detail": "The channel live changed after you looked."}).to_string(),
        ),
        ..Server::default()
    });
    assert_eq!(
        push(&game, true).await.unwrap_err(),
        "live changed while this was uploading: it has 2.0.6 now. 2.1.0 is published, but on no channel.\n\
         To put it on live anyway: ldx channels set live rel_1 --project prj_test"
    );
    assert_eq!(writes(&seen).len(), 1, "not tried again");
}

#[tokio::test]
async fn a_change_during_the_scan_pushes_nothing() {
    for list in [moved(), json!([])] {
        let (game, seen) = serve(Server {
            lists: vec![list],
            ..Server::default()
        });
        let e = push(&game, true).await.unwrap_err();
        assert!(e.contains("Nothing was pushed"), "{e}");
        assert!(seen.lock().unwrap().iter().all(|r| r.method == "GET"));
    }
}

#[test]
fn what_was_sent_is_kept_for_status() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("aurora/Game");
    std::fs::create_dir_all(&game).unwrap();
    let (file, folder) = (
        tmp.path().join("folders.toml"),
        key_of(&tmp.path().join("aurora")).unwrap(),
    );
    let mut f = Folders::default();
    let entry = Entry {
        project: PID.into(),
        channel: "beta".into(),
        sent: None,
    };
    f.folders.insert(folder.clone(), entry);
    f.save(&file).unwrap();
    let sent = || Folders::load(&file).unwrap().folders[&folder].sent.clone();
    let input = Input::Plain(game);
    remember_sent(&file, &folder, "prj_other", &input, None).unwrap();
    assert_eq!(sent(), None, "the folder is another game's now");
    remember_sent(&file, &folder, PID, &input, None).unwrap();
    let want = Sent {
        game: Some("Game".into()),
        ..Sent::default()
    };
    assert_eq!(sent(), Some(want));
}

/// A script's run of `ldx` in `dir`: exit code, stdout and stderr.
fn script(dir: &Path, config: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = ldx()
        .current_dir(dir)
        .env("LUDIX_CONFIG_DIR", config)
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// The binary can't reach a server from a test, so this compares how far each run gets: the same output, requests (the
/// failing one is named in the error) and exit code, whether the folder has a channel, has none, or can't be read.
#[test]
fn a_script_never_uses_the_folders_channel() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("aurora");
    std::fs::create_dir_all(dir.join("Game")).unwrap();
    std::fs::write(dir.join("Game/game.exe"), b"game").unwrap();
    let login =
        format!("default = \"{PID}\"\n[projects.{PID}]\nname = \"Aurora\"\ntoken = \"ldx_test\"\n");
    let config = |name: &str, folders: Option<String>| {
        let c = tmp.path().join(name);
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("credentials.toml"), &login).unwrap();
        if let Some(text) = folders {
            std::fs::write(c.join("folders.toml"), text).unwrap();
        }
        c
    };
    let mut f = Folders::default();
    let entry = Entry {
        project: PID.into(),
        channel: "live".into(),
        sent: None,
    };
    f.folders.insert(key_of(&dir).unwrap(), entry);
    let saved = tmp.path().join("saved.toml");
    f.save(&saved).unwrap();
    let none = config("none", None);
    let with = config("with", Some(std::fs::read_to_string(&saved).unwrap()));
    let damaged = config("damaged", Some("not toml [".into()));

    let push = ["push", "Game", "--version", "2.1.0"];
    for extra in [
        &[][..],
        &["--channel", "live"],
        &["--channel", "beta", "--yes"],
        &["--no-channel"],
        &["--private"],
        &["--part"],
    ] {
        let args: Vec<&str> = push.iter().chain(extra).copied().collect();
        let before = script(&dir, &none, &args);
        assert_eq!(before.0, Some(1), "{before:?}");
        assert!(before.1.contains("scanned 1 files"), "{before:?}");
        assert_eq!(script(&dir, &damaged, &args), before, "{extra:?}");
        let (code, stdout, stderr) = script(&dir, &with, &args);
        assert_eq!((code, &stdout), (before.0, &before.1), "{extra:?}");
        let note = match extra.is_empty() {
            true => "note: this folder's channel live is not used in a script. To push to it: --channel live\n",
            false => "",
        };
        assert_eq!(stderr, format!("{note}{}", before.2), "{extra:?}");
    }
    let unread = script(&dir, &with, &["push", "Game", "--version", "1", "--yes"]);
    assert!(!unread.2.contains("Continue?"), "never asks: {unread:?}");
}
