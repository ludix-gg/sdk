//! Update commands end to end through the plugin's Rust API, against releases published by
//! the core testkit and read through a (gated) `DirFetcher`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use common::*;
use ludix_core::fetch::Fetcher;
use ludix_core::model::Policy;
use ludix_core::CoreError;
use serde_json::{json, Value};
use tauri::async_runtime::{block_on, spawn};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri_plugin_ludix::config::Config;
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::game::GameState;
use tauri_plugin_ludix::LudixExt;

#[test]
fn update_emits_checking_planned_progress_done_and_returns_to_idle() {
    let env = Env::new();
    let files = many_files(200);
    env.publish("prj_a", 1, "1.0.0", &as_refs(&files));
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let states = state_events(&app);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);

    let (events, on_event) = sink();
    let started = Instant::now();
    let outcome = block_on(app.ludix().update("a", None, on_event)).unwrap();
    let elapsed = started.elapsed();
    let outcome = serde_json::to_value(outcome).unwrap();
    assert_eq!(outcome["status"], "updated");
    assert_eq!(outcome["version"], "1.0.0");
    assert!(outcome["releaseId"].as_str().unwrap().starts_with("rel_"));

    let ev = events.lock().unwrap().clone();
    let names: Vec<&str> = ev.iter().map(|e| e["event"].as_str().unwrap()).collect();
    assert_eq!(names[0], "checking");
    assert_eq!(names[1], "planned");
    assert_eq!(*names.last().unwrap(), "done");
    assert!(
        names[2..names.len() - 1].iter().all(|n| *n == "progress"),
        "{names:?}"
    );
    let planned = &ev[1]["data"];
    assert_eq!(planned["downloadFiles"], 200);
    assert_eq!(planned["delete"], 0);
    let total = planned["downloadBytes"].as_u64().unwrap();
    // Final progress is always delivered, before done.
    let last_progress = &ev[ev.len() - 2];
    assert_eq!(last_progress["event"], "progress");
    assert_eq!(
        last_progress["data"],
        json!({ "doneBytes": total, "totalBytes": total })
    );
    // Throttled: 200 blobs, at most 10 per second (+ first and final).
    let progress = names.iter().filter(|n| **n == "progress").count();
    assert!(
        progress as f64 <= elapsed.as_secs_f64() * 10.0 + 2.0,
        "{progress} progress events in {elapsed:?}"
    );
    assert_eq!(ev.last().unwrap()["data"]["outcome"], outcome);

    assert_eq!(
        std::fs::read(env.dir("a").join("data/f0007.bin")).unwrap(),
        files[7].1
    );
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    wait_until("idle state event", || states.lock().unwrap().len() >= 2);
    assert_eq!(
        *states.lock().unwrap(),
        vec![
            json!({ "gameId": "a", "state": "updating" }),
            json!({ "gameId": "a", "state": "idle" })
        ]
    );

    // Second run: nothing to do.
    let (events, on_event) = sink();
    let outcome =
        serde_json::to_value(block_on(app.ludix().update("a", None, on_event)).unwrap()).unwrap();
    assert_eq!(outcome, json!({ "status": "upToDate" }));
    let names: Vec<Value> = events
        .lock()
        .unwrap()
        .iter()
        .map(|e| e["event"].clone())
        .collect();
    assert_eq!(names, [json!("checking"), json!("done")]);
}

#[test]
fn check_reports_available_then_up_to_date() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let states = state_events(&app);
    let r = serde_json::to_value(block_on(app.ludix().check("a", None)).unwrap()).unwrap();
    assert_eq!(
        r,
        json!({ "status": "updateAvailable", "version": "1.0.0", "downloadFiles": 1, "downloadBytes": r["downloadBytes"], "delete": 0 })
    );
    assert!(!env.dir("a").join("a.txt").exists());
    block_on(app.ludix().update("a", None, |_| {})).unwrap();
    let r = serde_json::to_value(block_on(app.ludix().check("a", None)).unwrap()).unwrap();
    assert_eq!(r, json!({ "status": "upToDate" }));
    wait_until("state events", || states.lock().unwrap().len() >= 6);
    let s: Vec<Value> = states
        .lock()
        .unwrap()
        .iter()
        .map(|e| e["state"].clone())
        .collect();
    assert_eq!(
        s,
        ["checking", "idle", "updating", "idle", "checking", "idle"]
    );
}

/// A check against a server that never answers gives up at the limit with `Network`, and the
/// game's slot is free at once: the state is idle and an update is not refused `Busy`.
#[test]
fn bounded_check_times_out_with_network_and_frees_the_slot() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let hold = env.gate_on("prj_a", "");
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let states = state_events(&app);
    let started = Instant::now();
    let err = block_on(
        app.ludix()
            .check_within("a", None, Duration::from_millis(200)),
    )
    .unwrap_err();
    let elapsed = started.elapsed();
    assert_eq!(err.kind, ErrorKind::Network, "{err}");
    assert_eq!(err.message, "check timed out");
    assert!(elapsed >= Duration::from_millis(150), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
    assert!(hold.seen.load(Ordering::SeqCst) > 0, "the server was asked");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    wait_until("state events", || states.lock().unwrap().len() >= 2);
    let s: Vec<Value> = states
        .lock()
        .unwrap()
        .iter()
        .map(|e| e["state"].clone())
        .collect();
    assert_eq!(s, ["checking", "idle"]);
    // Free: an update is admitted (not Busy) and finishes once the server answers.
    hold.release();
    let r = block_on(app.ludix().update("a", None, |_| {})).unwrap();
    assert_eq!(serde_json::to_value(r).unwrap()["status"], "updated");
}

/// The slot is free the moment the timeout fires: a launch right after is not refused `Busy`.
#[test]
fn launch_after_a_timed_out_check_is_not_busy() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let _hold = env.gate_on("prj_a", "");
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let err = block_on(
        app.ludix()
            .check_within("a", None, Duration::from_millis(100)),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Network);
    // Nothing installed / no launch spec: refused for that, never for Busy.
    let err = app.ludix().launch("a", None, vec![]).unwrap_err();
    assert_ne!(err.kind, ErrorKind::Busy, "{err}");
}

#[test]
fn bounded_check_that_answers_in_time_matches_the_unbounded_one() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let plain = serde_json::to_value(block_on(app.ludix().check("a", None)).unwrap()).unwrap();
    let bounded = serde_json::to_value(
        block_on(app.ludix().check_within("a", None, Duration::from_secs(30))).unwrap(),
    )
    .unwrap();
    assert_eq!(plain["status"], "updateAvailable");
    assert_eq!(bounded, plain);
}

#[test]
fn ipc_check_takes_timeout_ms() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let hold = env.gate_on("prj_a", "");
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .data_directory(env.webview.path().to_path_buf())
        .build()
        .unwrap();
    let started = Instant::now();
    let err = ipc(&w, "check", json!({ "gameId": "a", "timeoutMs": 150 })).unwrap_err();
    assert_eq!(err["kind"], "Network", "{err}");
    assert!(started.elapsed() < Duration::from_secs(3));
    // Omitted: no extra limit; it answers once the server does.
    hold.release();
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "a" })).unwrap()["status"],
        "updateAvailable"
    );
}

#[test]
fn cancel_mid_update_returns_cancelled_and_idle() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &as_refs(&many_files(20)));
    let gate = env.gate("prj_a");
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    // Nothing running: cancel is a no-op.
    app.ludix().cancel("a", None).unwrap();
    assert_eq!(
        app.ludix().cancel("nope", None).unwrap_err().kind,
        ErrorKind::NotConfigured
    );

    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().update("a", None, |_| {}).await });
    wait_until("blob download", || gate.seen.load(Ordering::SeqCst) > 0);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Updating);
    app.ludix().cancel("a", None).unwrap();
    gate.release();
    let err = block_on(task).unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert_eq!(serde_json::to_value(&err).unwrap()["kind"], "Cancelled");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);

    // The next update starts clean (the token is per operation) and completes.
    let outcome =
        serde_json::to_value(block_on(app.ludix().update("a", None, |_| {})).unwrap()).unwrap();
    assert_eq!(outcome["status"], "updated");
}

#[test]
fn two_games_update_concurrently() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    env.publish("prj_b", 1, "2.0.0", &[("b.txt", b"bbb", Policy::Managed)]);
    let (ga, gb) = (env.gate("prj_a"), env.gate("prj_b"));
    let app = env.app(vec![
        env.game("a", "prj_a", "a"),
        env.game("b", "prj_b", "b"),
    ]);
    let (h1, h2) = (app.handle().clone(), app.handle().clone());
    let t1 = spawn(async move { h1.ludix().update("a", None, |_| {}).await });
    let t2 = spawn(async move { h2.ludix().update("b", None, |_| {}).await });
    // Both are mid-download at the same time.
    wait_until("both downloading", || {
        ga.seen.load(Ordering::SeqCst) > 0 && gb.seen.load(Ordering::SeqCst) > 0
    });
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Updating);
    assert_eq!(app.ludix().status("b", None).unwrap(), GameState::Updating);
    ga.release();
    gb.release();
    assert!(block_on(t1).unwrap().is_ok());
    assert!(block_on(t2).unwrap().is_ok());
    assert!(env.dir("a").join("a.txt").exists() && env.dir("b").join("b.txt").exists());
}

#[test]
fn same_or_nested_install_dirs_are_busy() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let gate = env.gate("prj_a");
    let app = env.app(vec![
        env.game("a", "prj_a", "shared"),
        env.game("same", "prj_a", "shared"),
        env.game("child", "prj_a", "shared/sub"),
        env.game("apart", "prj_a", "elsewhere"),
    ]);
    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().update("a", None, |_| {}).await });
    wait_until("blob download", || gate.seen.load(Ordering::SeqCst) > 0);

    let busy =
        |r: Result<Value, tauri_plugin_ludix::error::Error>| r.unwrap_err().kind == ErrorKind::Busy;
    let upd = |id: &str| {
        block_on(app.ludix().update(id, None, |_| {})).map(|o| serde_json::to_value(o).unwrap())
    };
    assert!(busy(upd("a")), "same game twice");
    assert!(busy(upd("same")), "same install dir");
    assert!(busy(upd("child")), "nested install dir");
    assert!(busy(
        block_on(app.ludix().check("child", None)).map(|o| serde_json::to_value(o).unwrap())
    ));
    assert!(busy(
        block_on(app.ludix().verify("same", None)).map(|o| serde_json::to_value(o).unwrap())
    ));
    // A parent dir registered at runtime, after the op started, still conflicts.
    app.ludix()
        .register(env.game("parent", "prj_a", ""))
        .unwrap();
    assert!(busy(upd("parent")), "parent registered later");
    // A refused op leaves the other game's state alone.
    assert_eq!(app.ludix().status("same", None).unwrap(), GameState::Idle);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Updating);
    // Unrelated dir: not blocked (it runs; it is gated too, so cancel it).
    let h = app.handle().clone();
    let apart = spawn(async move { h.ludix().update("apart", None, |_| {}).await });
    wait_until("apart updating", || {
        app.ludix().status("apart", None).unwrap() == GameState::Updating
    });

    gate.release();
    assert!(block_on(task).unwrap().is_ok());
    assert!(block_on(apart).unwrap().is_ok());
    assert!(upd("same").is_ok());
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let data = std::fs::read(&p).unwrap();
                out.push((p, data));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn verify_reports_mismatches_without_writing_and_repair_fixes() {
    let env = Env::new();
    env.publish(
        "prj_a",
        1,
        "1.0.0",
        &[
            ("a.txt", b"aaa", Policy::Managed),
            ("b.txt", b"bbb", Policy::Managed),
            ("c.txt", b"ccc", Policy::Managed),
        ],
    );
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    block_on(app.ludix().update("a", None, |_| {})).unwrap();
    let ok = serde_json::to_value(block_on(app.ludix().verify("a", None)).unwrap()).unwrap();
    assert_eq!(ok["status"], "verified");
    assert_eq!(ok["ok"], true);

    std::fs::write(env.dir("a").join("a.txt"), b"tampered").unwrap();
    std::fs::remove_file(env.dir("a").join("b.txt")).unwrap();
    let before = snapshot(&env.dir("a"));
    let r = serde_json::to_value(block_on(app.ludix().verify("a", None)).unwrap()).unwrap();
    assert_eq!(
        r,
        json!({ "status": "verified", "releaseId": ok["releaseId"], "version": "1.0.0", "ok": false,
                "missing": ["b.txt"], "mismatched": ["a.txt"], "extra": [] })
    );
    assert_eq!(snapshot(&env.dir("a")), before, "verify must not write");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);

    // A plain update trusts size+mtime and the missing file; repair hashes everything.
    let (events, on_event) = sink();
    let outcome =
        serde_json::to_value(block_on(app.ludix().repair("a", None, on_event)).unwrap()).unwrap();
    assert_eq!(outcome["status"], "updated");
    let planned = events
        .lock()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "planned")
        .cloned()
        .unwrap();
    assert_eq!(planned["data"]["downloadFiles"], 2);
    assert_eq!(std::fs::read(env.dir("a").join("a.txt")).unwrap(), b"aaa");
    assert_eq!(std::fs::read(env.dir("a").join("b.txt")).unwrap(), b"bbb");
    let r = serde_json::to_value(block_on(app.ludix().verify("a", None)).unwrap()).unwrap();
    assert_eq!(r["ok"], true);
}

#[test]
fn unknown_game_is_not_configured_everywhere() {
    let env = Env::new();
    let app = env.app(vec![]);
    let l = app.ludix();
    assert_eq!(
        l.status("x", None).unwrap_err().kind,
        ErrorKind::NotConfigured
    );
    assert_eq!(
        block_on(l.check("x", None)).unwrap_err().kind,
        ErrorKind::NotConfigured
    );
    assert_eq!(
        block_on(l.update("x", None, |_| {})).unwrap_err().kind,
        ErrorKind::NotConfigured
    );
    assert_eq!(
        block_on(l.repair("x", None, |_| {})).unwrap_err().kind,
        ErrorKind::NotConfigured
    );
    assert_eq!(
        block_on(l.verify("x", None)).unwrap_err().kind,
        ErrorKind::NotConfigured
    );
}

#[test]
fn errors_return_to_idle() {
    let env = Env::new();
    // Nothing published: the pointer is missing → Network (NotFound), and state goes back to idle.
    let app = env.app(vec![env.game("a", "prj_none", "a")]);
    let err = block_on(app.ludix().update("a", None, |_| {})).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Network);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    assert_eq!(
        block_on(app.ludix().check("a", None)).unwrap_err().kind,
        ErrorKind::Network
    );
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
}

struct PanicFetcher;

#[async_trait]
impl Fetcher for PanicFetcher {
    async fn get(&self, _rel: &str) -> Result<Bytes, CoreError> {
        panic!("fetcher exploded");
    }
}

#[test]
fn panic_mid_operation_returns_to_idle() {
    let env = Env::new();
    let cfg: Config = serde_json::from_value(json!({ "cdn": "https://cdn.invalid" })).unwrap();
    let cfg = Config {
        games: vec![env.game("a", "prj_a", "a")],
        ..cfg
    };
    let plugin = tauri_plugin_ludix::init_with_config_and_fetcher::<MockRuntime>(
        cfg,
        |_: &url::Url, _: &str| Arc::new(PanicFetcher) as Arc<dyn Fetcher>,
    );
    let app = mock_builder()
        .plugin(plugin)
        .build(mock_context(noop_assets()))
        .unwrap();
    let states = state_events(&app);
    let h = app.handle().clone();
    let res = block_on(spawn(
        async move { h.ludix().update("a", None, |_| {}).await },
    ));
    assert!(res.is_err(), "the task panicked");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    wait_until("idle event", || states.lock().unwrap().len() >= 2);
    assert_eq!(states.lock().unwrap()[1]["state"], "idle");
}

/// Commands are wired to IPC under the documented names and camelCase arguments.
#[test]
fn ipc_commands_take_game_id() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        // The webview data folder: this test's own temporary folder, not the app-local-data one.
        .data_directory(env.webview.path().to_path_buf())
        .build()
        .unwrap();
    let call = |cmd: &str, body: Value| ipc(&w, cmd, body);
    assert_eq!(call("status", json!({ "gameId": "a" })), Ok(json!("idle")));
    assert_eq!(call("cancel", json!({ "gameId": "a" })), Ok(Value::Null));
    assert_eq!(
        call("check", json!({ "gameId": "a" })).unwrap()["status"],
        "updateAvailable"
    );
    assert_eq!(
        call("verify", json!({ "gameId": "a" })).unwrap()["missing"],
        json!(["a.txt"])
    );
    // The channel argument is a JS channel id; events go to the (mock) webview.
    let upd = call(
        "update",
        json!({ "gameId": "a", "onEvent": "__CHANNEL__:7" }),
    )
    .unwrap();
    assert_eq!(upd["status"], "updated");
    let rep = call(
        "repair",
        json!({ "gameId": "a", "onEvent": "__CHANNEL__:8" }),
    )
    .unwrap();
    assert_eq!(rep["status"], "updated"); // repair always re-applies the release
    let err = call("status", json!({ "gameId": "zz" })).unwrap_err();
    assert_eq!(err["kind"], "NotConfigured");
}
