//! `ldx promote`: what it shows, what it sends, and when it changes nothing.

use std::sync::{Arc, Mutex};

use ludix_cli::api::Api;
use ludix_cli::channels::Wait;
use ludix_cli::everyday::Game;
use ludix_cli::promote::{promote, Outcome, Promote};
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

/// `beta` has 2.1.0 for Windows and kept 2.0.9 for Mac; `live` has 2.0.5 for both, and for Linux.
fn channels() -> Value {
    json!([
        {"name": "beta", "seq": 3, "release_id": "rel_b", "version": "2.1.0", "private": true, "everyone": false,
         "builds": [build("windows", "rel_b", "2.1.0"), build("macos", "rel_m", "2.0.9")]},
        {"name": "live", "seq": 7, "release_id": "rel_a", "version": "2.0.5", "private": false, "everyone": true,
         "builds": [build("windows", "rel_a", "2.0.5"), build("macos", "rel_a", "2.0.5"),
                    build("linux", "rel_a", "2.0.5")]},
        {"name": "same", "seq": 1, "release_id": "rel_b", "version": "2.1.0", "private": true, "everyone": true},
    ])
}

fn serve(set: Vec<Answer>, features: Value) -> (Game, Arc<Mutex<Vec<Req>>>) {
    let puts = Mutex::new(0);
    let (base, seen) = fake_server(move |_, req| {
        let json = |v: Value| (200, vec![], v.to_string());
        match (req.method.as_str(), &req.path) {
            ("GET", path) if *path == p("/channels") => json(channels()),
            ("GET", path) if *path == p("") => json(json!({ "features": features })),
            ("GET", path) if *path == p("/releases/rel_b") => json(json!({
                "release_id": "rel_b", "version": "2.1.0", "status": "published", "visibility": "private",
                "systems": ["windows"],
            })),
            ("PUT", _) => {
                let mut n = puts.lock().unwrap();
                *n += 1;
                set[(*n - 1).min(set.len() - 1)].clone()
            }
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

fn done() -> Answer {
    let set = json!({"channel": "live", "seq": 8, "release_id": "rel_b"});
    (200, vec![], set.to_string())
}

fn refused(code: &str, text: &str) -> Answer {
    let body = json!({ "detail": text }).to_string();
    (409, vec![("X-Ludix-Code", code.to_string())], body)
}

async fn run(
    game: &Game,
    (from, to): (&str, &str),
    yes: bool,
    answer: bool,
) -> (Result<Outcome, String>, Vec<String>, Vec<String>) {
    let asked = Mutex::new(Vec::new());
    let ask = |q: &str| {
        asked.lock().unwrap().push(q.to_string());
        Ok(answer)
    };
    let out = Captured::default();
    let r = promote(game, Promote { from, to, yes }, &ask, FAST, &out).await;
    (
        r.map_err(|e| format!("{e:#}")),
        asked.into_inner().unwrap(),
        out.out.into_inner().unwrap(),
    )
}

fn puts(seen: &Mutex<Vec<Req>>) -> Vec<Value> {
    let seen = seen.lock().unwrap();
    let puts = seen.iter().filter(|r| r.method != "GET");
    puts.map(|r| r.body.clone()).collect()
}

#[tokio::test]
async fn shows_everything_then_sets_the_version_it_showed() {
    let (game, seen) = serve(vec![done()], json!(["expected_seq"]));
    let (r, asked, said) = run(&game, ("beta", "live"), false, true).await;
    assert_eq!(r, Ok(Outcome::Done));
    assert_eq!(
        asked,
        ["Aurora Online: 2.1.0 from beta to live\n\
          live has 2.0.5. All players on live get 2.1.0 right away.\n\
          2.1.0 is private now. This makes its files public.\n\
          Mac players stay on 2.0.5. 2.1.0 has no Mac build.\n\
          Linux players stay on 2.0.5. 2.1.0 has no Linux build.\n\
          Not included: Mac, which is on 2.0.9 on beta.\n\
          Continue? [y/N] "]
    );
    assert_eq!(said, ["live has 2.1.0"]);
    let want = json!({"release_id": "rel_b", "only_forward": true, "expected_seq": 7});
    assert_eq!(puts(&seen), [want]);
}

#[tokio::test]
async fn no_changes_nothing_and_yes_doesnt_ask() {
    let (game, seen) = serve(vec![done()], Value::Null);
    let (r, asked, _) = run(&game, ("beta", "live"), false, false).await;
    assert_eq!((r, asked.len()), (Ok(Outcome::Declined), 1));
    assert!(puts(&seen).is_empty());
    let (r, asked, said) = run(&game, ("beta", "live"), true, false).await;
    assert_eq!((r, asked.len(), said.len()), (Ok(Outcome::Done), 0, 7));
    let old_server = json!({"release_id": "rel_b", "only_forward": true});
    assert_eq!(puts(&seen), [old_server]);
}

#[tokio::test]
async fn nothing_to_do_or_no_such_channel() {
    let (game, seen) = serve(vec![done()], json!(["expected_seq"]));
    let (r, asked, said) = run(&game, ("beta", "same"), false, true).await;
    assert_eq!((r, asked.len()), (Ok(Outcome::Nothing), 0));
    assert_eq!(said, ["same already has 2.1.0. Nothing to do."]);
    for (names, want) in [
        (
            ("betta", "live"),
            "has no channel betta. It has: beta, live",
        ),
        (("beta", "lvie"), "has no channel lvie. It has: beta, live"),
        (("beta", "beta"), "name two channels"),
    ] {
        let e = run(&game, names, true, true).await.0.unwrap_err();
        assert!(e.contains(want), "{e}");
    }
    assert!(puts(&seen).is_empty());
}

#[tokio::test]
async fn refusals_are_the_servers_sentence() {
    for code in ["newer_release", "already_replaced", "release_public"] {
        let (game, _) = serve(
            vec![refused(code, "The channel wasn't changed.")],
            json!([]),
        );
        let e = run(&game, ("beta", "live"), true, true).await.0;
        assert_eq!(e, Err("The channel wasn't changed.".into()), "{code}");
    }
    let (game, seen) = serve(
        vec![refused("channel_changed", "It changed.")],
        json!(["expected_seq"]),
    );
    let e = run(&game, ("beta", "live"), true, true).await.0;
    let want = "live changed meanwhile: it has 2.0.5 now. Nothing was promoted. Look at it, then promote again";
    assert_eq!(e, Err(want.into()));
    assert_eq!(puts(&seen).len(), 1);
}

#[test]
fn a_script_must_pass_yes() {
    let out = ldx().args(["promote", "beta", "live"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "error: ldx can't ask here. Pass --yes to promote without asking\n"
    );
}
