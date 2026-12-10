//! Per-channel operations: a game's live channel and another channel (Beta) side by side, each in
//! its own folder (`<live> (<label>)` by default, or the folder set with `set_channel_dir`).

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use common::*;
use ludix_core::fetch::{DirFetcher, Fetcher};
use ludix_core::model::Policy;
use ludix_core::sync::Remote;
use ludix_core::testkit::publish_dir;
use ludix_core::CoreError;
use serde_json::{json, Value};
use tauri::async_runtime::{block_on, spawn};
use tauri::test::MockRuntime;
use tauri::App;
use tauri_plugin_ludix::config::cmp_key;
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::game::GameState;
use tauri_plugin_ludix::LudixExt;

const BETA: &str = "beta";

fn publish_beta(env: &Env, seq: u64, version: &str, files: &[(&str, &[u8], Policy)]) {
    publish_dir(
        env.cdn.path(),
        &key(),
        "prj_a",
        BETA,
        seq,
        version,
        files,
        &[],
    );
}

fn pubkey() -> ludix_core::sign::PublicKey {
    ludix_core::sign::PublicKey::from_base64(&key().public_b64()).unwrap()
}

fn same(a: &Path, b: &Path) -> bool {
    cmp_key(dunce::simplified(a)) == cmp_key(dunce::simplified(b))
}

/// Live gets 1.0.0, Beta 2.0.0 of the same project.
fn two_channels(env: &Env) -> App<MockRuntime> {
    env.publish(
        "prj_a",
        1,
        "1.0.0",
        &[
            ("shared.dat", b"same in both", Policy::Managed),
            ("v.txt", b"live", Policy::Managed),
        ],
    );
    publish_beta(
        env,
        1,
        "2.0.0",
        &[
            ("shared.dat", b"same in both", Policy::Managed),
            ("v.txt", b"beta", Policy::Managed),
        ],
    );
    env.app(vec![env.game("a", "prj_a", "Aurora")])
}

fn ok(r: Result<impl serde::Serialize, tauri_plugin_ludix::error::Error>) -> Value {
    serde_json::to_value(r.unwrap()).unwrap()
}

#[test]
fn default_channel_when_omitted() {
    let env = Env::new();
    let app = two_channels(&env);
    let states = state_events(&app);
    let out = ok(block_on(app.ludix().update("a", None, |_| {})));
    assert_eq!(out["version"], "1.0.0");
    assert_eq!(
        std::fs::read(env.dir("Aurora").join("v.txt")).unwrap(),
        b"live"
    );
    // Naming the baked channel is the same as omitting it.
    let again = ok(block_on(app.ludix().check("a", Some("live"))));
    assert_eq!(again, json!({ "status": "upToDate" }));
    assert_eq!(
        app.ludix().status("a", Some("live")).unwrap(),
        app.ludix().status("a", None).unwrap()
    );
    assert_eq!(
        app.ludix().installed_release("a", Some("live")).unwrap(),
        app.ludix().installed_release("a", None).unwrap()
    );
    assert!(same(
        &app.ludix().channel_install_dir("a", None).unwrap().unwrap(),
        &env.dir("Aurora")
    ));
    wait_until("state events", || states.lock().unwrap().len() >= 4);
    // Event payloads for the default channel are exactly today's: no channel field.
    for e in states.lock().unwrap().iter() {
        assert_eq!(e["gameId"], "a");
        assert!(e.get("channel").is_none(), "{e}");
    }

    // Through IPC: no channel, the baked one, and another channel are all accepted.
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        // The webview data folder: this test's own temporary folder, not the app-local-data one.
        .data_directory(env.webview.path().to_path_buf())
        .build()
        .unwrap();
    assert_eq!(ipc(&w, "status", json!({ "gameId": "a" })).unwrap(), "idle");
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "a", "channel": "live" })).unwrap(),
        "idle"
    );
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "a" })).unwrap(),
        json!({ "status": "upToDate" })
    );
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "a", "channel": BETA })).unwrap()["version"],
        "2.0.0"
    );
    assert_eq!(
        ipc(&w, "cancel", json!({ "gameId": "a", "channel": BETA })).unwrap(),
        Value::Null
    );
}

#[test]
fn channel_installs_in_sibling_folder_and_events_name_it() {
    let env = Env::new();
    let app = two_channels(&env);
    let states = state_events(&app);
    let beta_dir = env.dir("Aurora (beta)");
    assert!(same(
        &app.ludix()
            .channel_install_dir("a", Some(BETA))
            .unwrap()
            .unwrap(),
        &beta_dir
    ));

    ok(block_on(app.ludix().update("a", None, |_| {})));
    let (events, on_event) = sink();
    let out = ok(block_on(app.ludix().update("a", Some(BETA), on_event)));
    assert_eq!(out["version"], "2.0.0");
    assert_eq!(events.lock().unwrap().last().unwrap()["event"], "done");
    assert_eq!(std::fs::read(beta_dir.join("v.txt")).unwrap(), b"beta");
    assert_eq!(
        std::fs::read(env.dir("Aurora").join("v.txt")).unwrap(),
        b"live"
    );
    assert_ne!(
        app.ludix().installed_release("a", Some(BETA)).unwrap(),
        app.ludix().installed_release("a", None).unwrap()
    );
    let v = ok(block_on(app.ludix().verify("a", Some(BETA))));
    assert_eq!(
        (v["version"].clone(), v["ok"].clone()),
        (json!("2.0.0"), json!(true))
    );
    let r = ok(block_on(app.ludix().repair("a", Some(BETA), |_| {})));
    assert_eq!(r["version"], "2.0.0");

    wait_until("state events", || states.lock().unwrap().len() >= 8);
    let ev = states.lock().unwrap().clone();
    assert_eq!(
        ev[..4],
        [
            json!({ "gameId": "a", "state": "updating" }),
            json!({ "gameId": "a", "state": "idle" }),
            json!({ "gameId": "a", "channel": BETA, "state": "updating" }),
            json!({ "gameId": "a", "channel": BETA, "state": "idle" }),
        ]
    );
    // The game's info still describes live.
    let info = &app.ludix().games()[0];
    assert_eq!(info.channel, "live");
    assert!(same(Path::new(&info.install_dir), &env.dir("Aurora")));
}

#[test]
fn live_and_beta_ops_run_concurrently() {
    let env = Env::new();
    let app = two_channels(&env);
    let gate = env.gate("prj_a");
    let (h1, h2) = (app.handle().clone(), app.handle().clone());
    let live = spawn(async move { h1.ludix().update("a", None, |_| {}).await });
    let beta = spawn(async move { h2.ludix().update("a", Some(BETA), |_| {}).await });
    wait_until("both downloading", || gate.seen.load(Ordering::SeqCst) >= 4);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Updating);
    assert_eq!(
        app.ludix().status("a", Some(BETA)).unwrap(),
        GameState::Updating
    );
    // Each channel's slot is busy on its own.
    assert_eq!(
        block_on(app.ludix().check("a", Some(BETA)))
            .unwrap_err()
            .kind,
        ErrorKind::Busy
    );
    app.ludix().cancel("a", Some(BETA)).unwrap();
    gate.release();
    assert_eq!(
        block_on(beta).unwrap().unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert_eq!(ok(block_on(live).unwrap())["version"], "1.0.0");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    assert_eq!(
        app.ludix().status("a", Some(BETA)).unwrap(),
        GameState::Idle
    );
}

#[test]
fn overlapping_channel_dirs_conflict() {
    let env = Env::new();
    let app = two_channels(&env);
    let l = app.ludix();
    // A Beta folder nesting with live, either way, is refused, as is the live folder itself.
    for bad in [
        env.dir("Aurora"),
        env.dir("Aurora").join("beta"),
        env.dir(""),
    ] {
        let e = l
            .set_channel_dir("a", BETA, &bad.to_string_lossy())
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid, "{}", bad.display());
    }
    // The default channel's folder is set with set_install_dir.
    let e = l
        .set_channel_dir("a", "live", &env.dir("x").to_string_lossy())
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    assert_eq!(
        l.set_channel_dir("zz", BETA, "x").unwrap_err().kind,
        ErrorKind::NotConfigured
    );
    // Two channels of one game must not nest either.
    l.set_channel_dir("a", BETA, &env.dir("B").to_string_lossy())
        .unwrap();
    let e = l
        .set_channel_dir("a", "alpha", &env.dir("B").join("alpha").to_string_lossy())
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    // Moving live into a channel's folder is refused too.
    let e = l
        .set_install_dir("a", &env.dir("B").join("live").to_string_lossy())
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);

    // Another game whose folder is inside this game's Beta folder is busy while Beta updates.
    drop(app);
    let app = env.app(vec![
        env.game("a", "prj_a", "Aurora"),
        env.game("b", "prj_a", "Aurora (beta)/b"),
    ]);
    let gate = env.gate("prj_a");
    let h = app.handle().clone();
    let beta = spawn(async move { h.ludix().update("a", Some(BETA), |_| {}).await });
    wait_until("beta downloading", || gate.seen.load(Ordering::SeqCst) > 0);
    assert_eq!(
        block_on(app.ludix().check("b", None)).unwrap_err().kind,
        ErrorKind::Busy
    );
    gate.release();
    block_on(beta).unwrap().unwrap();
}

#[test]
fn set_channel_dir_override_wins() {
    let env = Env::new();
    let app = two_channels(&env);
    let picked = env.dir("Elsewhere/Beta files");
    let dir = app
        .ludix()
        .set_channel_dir("a", BETA, &picked.to_string_lossy())
        .unwrap();
    assert!(same(&dir, &picked));
    assert!(same(
        &app.ludix()
            .channel_install_dir("a", Some(BETA))
            .unwrap()
            .unwrap(),
        &picked
    ));
    ok(block_on(app.ludix().update("a", Some(BETA), |_| {})));
    assert_eq!(std::fs::read(picked.join("v.txt")).unwrap(), b"beta");
    assert!(!env.dir("Aurora (beta)").exists());
    // Live is untouched.
    assert!(!env.dir("Aurora").join("v.txt").exists());
}

/// Counts blob fetches; everything else is read from the published folder.
struct Counting {
    inner: DirFetcher,
    blobs: Arc<AtomicUsize>,
    all: Arc<AtomicUsize>,
}

#[async_trait]
impl Fetcher for Counting {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        self.all.fetch_add(1, Ordering::SeqCst);
        if rel.contains("/blobs/") {
            self.blobs.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.get(rel).await
    }
}

#[test]
fn set_remote_serves_the_channel_and_it_seeds_from_live() {
    let env = Env::new();
    let app = two_channels(&env);
    let (blobs, all) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let fetcher = Arc::new(Counting {
        inner: DirFetcher::new(env.cdn.path().to_path_buf()),
        blobs: blobs.clone(),
        all: all.clone(),
    });
    let remote = Remote::new(fetcher, "prj_a".into(), pubkey());
    app.ludix().set_remote("a", BETA, remote).unwrap();
    assert_eq!(
        app.ludix()
            .set_remote(
                "zz",
                BETA,
                Remote::new(
                    Arc::new(DirFetcher::new(env.cdn.path().to_path_buf())),
                    "prj_a".into(),
                    pubkey()
                )
            )
            .unwrap_err()
            .kind,
        ErrorKind::NotConfigured
    );

    // Live does not use Beta's remote.
    ok(block_on(app.ludix().update("a", None, |_| {})));
    assert_eq!(all.load(Ordering::SeqCst), 0);

    // Beta does; the file it shares with live is copied from live's folder, not downloaded.
    ok(block_on(app.ludix().update("a", Some(BETA), |_| {})));
    assert!(all.load(Ordering::SeqCst) > 0);
    assert_eq!(blobs.load(Ordering::SeqCst), 1, "only v.txt is downloaded");
    assert_eq!(
        std::fs::read(env.dir("Aurora (beta)").join("shared.dat")).unwrap(),
        b"same in both"
    );
}

#[test]
fn computed_sibling_nesting_another_channels_folder_is_refused() {
    let env = Env::new();
    let app = two_channels(&env);
    let l = app.ludix();
    // Alpha chose Beta's sibling folder (Beta had no slot or remote then): Beta must not use it.
    for alpha in [
        env.dir("Aurora (beta)"),
        env.dir("Aurora (beta)").join("alpha"),
    ] {
        l.set_channel_dir("a", "alpha", &alpha.to_string_lossy())
            .unwrap();
        assert_eq!(
            l.channel_install_dir("a", Some(BETA)).unwrap_err().kind,
            ErrorKind::Invalid
        );
        assert_eq!(
            block_on(l.update("a", Some(BETA), |_| {}))
                .unwrap_err()
                .kind,
            ErrorKind::Invalid
        );
        l.clear_channel("a", "alpha").unwrap();
    }
    assert!(!env.dir("Aurora (beta)").join(".ludix").exists());

    // Once Beta has a remote, a folder nesting with its sibling is refused up front.
    let remote = Remote::new(
        Arc::new(DirFetcher::new(env.cdn.path().to_path_buf())),
        "prj_a".into(),
        pubkey(),
    );
    l.set_remote("a", BETA, remote).unwrap();
    let e = l
        .set_channel_dir(
            "a",
            "alpha",
            &env.dir("Aurora (beta)").join("x").to_string_lossy(),
        )
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    l.clear_channel("a", BETA).unwrap();

    // Likewise while Beta has an operation in flight (it has a slot).
    let gate = env.gate("prj_a");
    let h = app.handle().clone();
    let beta = spawn(async move { h.ludix().update("a", Some(BETA), |_| {}).await });
    wait_until("beta downloading", || gate.seen.load(Ordering::SeqCst) > 0);
    let e = app
        .ludix()
        .set_channel_dir("a", "alpha", &env.dir("Aurora (beta)").to_string_lossy())
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    gate.release();
    block_on(beta).unwrap().unwrap();
    // A folder apart from every channel is fine.
    app.ludix()
        .set_channel_dir("a", "alpha", &env.dir("Alpha").to_string_lossy())
        .unwrap();
}

#[test]
fn clear_channel_never_touches_live_or_unmanaged() {
    let env = Env::new();
    let app = two_channels(&env);
    let l = app.ludix();
    ok(block_on(l.update("a", None, |_| {})));
    ok(block_on(l.update("a", Some(BETA), |_| {})));
    let (live, beta) = (env.dir("Aurora"), env.dir("Aurora (beta)"));
    std::fs::create_dir_all(beta.join("saves")).unwrap();
    std::fs::write(beta.join("saves/slot.sav"), b"mine").unwrap();
    std::fs::write(live.join("live-only.txt"), b"mine").unwrap();

    // The default channel can't be cleared, by name or otherwise.
    assert_eq!(
        l.clear_channel("a", "live").unwrap_err().kind,
        ErrorKind::Invalid
    );
    assert_eq!(
        l.clear_channel("zz", BETA).unwrap_err().kind,
        ErrorKind::NotConfigured
    );

    let r = serde_json::to_value(l.clear_channel("a", BETA).unwrap()).unwrap();
    assert_eq!(r, json!({ "leftFiles": 1 }));
    assert!(!beta.join("v.txt").exists() && !beta.join("shared.dat").exists());
    assert!(!beta.join(".ludix").exists());
    assert_eq!(std::fs::read(beta.join("saves/slot.sav")).unwrap(), b"mine");
    // Live is exactly as it was.
    assert_eq!(std::fs::read(live.join("v.txt")).unwrap(), b"live");
    assert!(live.join("shared.dat").exists() && live.join("live-only.txt").exists());
    assert!(live.join(".ludix").exists());
    assert_eq!(l.installed_release("a", Some(BETA)).unwrap(), None);
    ok(block_on(l.verify("a", None)));

    // An emptied folder is removed; a chosen folder and remote are dropped.
    let picked = env.dir("Picked");
    l.set_channel_dir("a", BETA, &picked.to_string_lossy())
        .unwrap();
    ok(block_on(l.update("a", Some(BETA), |_| {})));
    assert!(picked.join("v.txt").exists());
    let r = serde_json::to_value(l.clear_channel("a", BETA).unwrap()).unwrap();
    assert_eq!(r, json!({ "leftFiles": 0 }));
    assert!(!picked.exists());
    assert!(same(
        &l.channel_install_dir("a", Some(BETA)).unwrap().unwrap(),
        &beta
    ));
    // Clearing a channel that was never installed is fine.
    assert_eq!(
        serde_json::to_value(l.clear_channel("a", "alpha").unwrap()).unwrap(),
        json!({ "leftFiles": 0 })
    );
}

#[test]
fn clear_channel_refused_while_that_channel_is_busy() {
    let env = Env::new();
    let app = two_channels(&env);
    ok(block_on(app.ludix().update("a", Some(BETA), |_| {})));
    // A newer Beta, so the next update downloads (and waits at the gate).
    publish_beta(&env, 2, "2.1.0", &[("v.txt", b"beta 2", Policy::Managed)]);
    let gate = env.gate("prj_a");
    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().update("a", Some(BETA), |_| {}).await });
    wait_until("beta downloading", || gate.seen.load(Ordering::SeqCst) > 0);
    assert_eq!(
        app.ludix().clear_channel("a", BETA).unwrap_err().kind,
        ErrorKind::Busy
    );
    assert!(env.dir("Aurora (beta)").join("v.txt").exists());
    // Live's ops are unaffected by Beta's.
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    gate.release();
    block_on(task).unwrap().unwrap();
    app.ludix().clear_channel("a", BETA).unwrap();
    assert!(!env.dir("Aurora (beta)").exists());
}

#[test]
fn channel_names_must_be_slugs() {
    let env = Env::new();
    let app = two_channels(&env);
    let l = app.ludix();
    let long = "a".repeat(33);
    for bad in [
        "Beta",
        "",
        " beta",
        "-beta",
        "be/ta",
        "be_ta",
        "..",
        "beta ",
        long.as_str(),
    ] {
        assert_eq!(
            l.status("a", Some(bad)).unwrap_err().kind,
            ErrorKind::Invalid,
            "{bad:?}"
        );
        assert_eq!(
            l.set_channel_dir("a", bad, &env.dir("x").to_string_lossy())
                .unwrap_err()
                .kind,
            ErrorKind::Invalid,
            "{bad:?}"
        );
    }
    for good in ["beta", "beta-2", "0", &"a".repeat(32)] {
        assert_eq!(
            l.status("a", Some(good)).unwrap(),
            GameState::Idle,
            "{good}"
        );
    }
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        // The webview data folder: this test's own temporary folder, not the app-local-data one.
        .data_directory(env.webview.path().to_path_buf())
        .build()
        .unwrap();
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "a", "channel": "../x" })).unwrap_err()["kind"],
        "Invalid"
    );
}

#[test]
fn channels_needing_a_remote_never_fall_back_to_the_cdn() {
    let env = Env::new();
    // Counts every fetch of the project (released at once, so nothing is held).
    let fetches = env.gate_on("prj_a", "");
    fetches.release();
    let app = two_channels(&env);
    let ludix = app.ludix();
    ludix.set_channels_need_remote(true);
    // Beta has no remote: refused before any request, with the player text.
    let err = block_on(ludix.check("a", Some(BETA))).unwrap_err();
    assert_eq!(err.kind, ErrorKind::AccessEnded, "{err}");
    assert_eq!(err.message, "Your Beta access has ended.");
    assert_eq!(
        block_on(ludix.update("a", Some(BETA), |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::AccessEnded
    );
    assert_eq!(
        block_on(ludix.repair("a", Some(BETA), |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::AccessEnded
    );
    assert_eq!(
        block_on(ludix.verify("a", Some(BETA))).unwrap_err().kind,
        ErrorKind::AccessEnded
    );
    assert_eq!(fetches.seen.load(Ordering::SeqCst), 0, "no request made");
    assert_eq!(ludix.status("a", Some(BETA)).unwrap(), GameState::Idle);
    assert!(!env.dir("Aurora (beta)").exists());
    // The default channel is unaffected.
    assert_eq!(
        ok(block_on(ludix.update("a", None, |_| {})))["version"],
        "1.0.0"
    );
    // With an explicit remote Beta works.
    let remote = Remote::new(
        Arc::new(DirFetcher::new(env.cdn.path().to_path_buf())),
        "prj_a".into(),
        pubkey(),
    );
    ludix.set_remote("a", BETA, remote).unwrap();
    assert_eq!(
        ok(block_on(ludix.update("a", Some(BETA), |_| {})))["version"],
        "2.0.0"
    );
    // Off (the default): the plugin's fetcher serves a channel without a remote.
    let env2 = Env::new();
    let app2 = two_channels(&env2);
    assert_eq!(
        ok(block_on(app2.ludix().check("a", Some(BETA))))["version"],
        "2.0.0"
    );
}

/// With the launcher's private-channel policy on, a channel can be made to wait for the player's
/// folder, and technical failures of a channel's operations show the our-fault text; the default
/// channel and the policy-off behaviour keep their messages.
#[test]
fn private_channel_failures_show_the_our_fault_text() {
    let env = Env::new();
    let app = two_channels(&env);
    let ludix = app.ludix();
    ludix.set_channels_need_remote(true);
    let remote = Remote::new(
        Arc::new(DirFetcher::new(env.cdn.path().to_path_buf())),
        "prj_a".into(),
        pubkey(),
    );
    ludix.set_remote("a", BETA, remote).unwrap();
    ludix.require_channel_dir_choice("a", BETA).unwrap();
    assert_eq!(ludix.channel_install_dir("a", Some(BETA)).unwrap(), None);
    for err in [
        block_on(ludix.check("a", Some(BETA))).unwrap_err(),
        block_on(ludix.update("a", Some(BETA), |_| {})).unwrap_err(),
        block_on(ludix.verify("a", Some(BETA))).unwrap_err(),
        ludix.launch("a", Some(BETA), vec![]).unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::Invalid, "{err}");
        assert_eq!(err.message, tauri_plugin_ludix::error::OUR_FAULT);
    }
    assert!(
        !env.dir("Aurora (beta)").exists(),
        "never the sibling folder"
    );
    // The default channel: unchanged.
    let err = block_on(ludix.check("nope", None)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotConfigured);
    assert_ne!(err.message, tauri_plugin_ludix::error::OUR_FAULT);
    // Choosing a folder ends the wait.
    let chosen = env.dir("Beta Here");
    ludix
        .set_channel_dir("a", BETA, chosen.to_str().unwrap())
        .unwrap();
    assert_eq!(
        ok(block_on(ludix.update("a", Some(BETA), |_| {})))["version"],
        "2.0.0"
    );
    // clear_channel forgets the wait too: the sibling again.
    ludix.require_channel_dir_choice("a", BETA).unwrap();
    ludix.clear_channel("a", BETA).unwrap();
    assert!(ludix
        .channel_install_dir("a", Some(BETA))
        .unwrap()
        .is_some());

    // Policy off (other hosts): the old messages.
    let env2 = Env::new();
    let app2 = two_channels(&env2);
    app2.ludix().require_channel_dir_choice("a", BETA).unwrap();
    let err = block_on(app2.ludix().check("a", Some(BETA))).unwrap_err();
    assert_ne!(err.message, tauri_plugin_ludix::error::OUR_FAULT, "{err}");
}

/// A private channel's bounded check goes through the channel's own remote (the `/play/v1`
/// fetcher the host set), not the plugin's fetcher, and gives up at the limit.
#[test]
fn bounded_check_on_a_private_channel_uses_its_remote_and_times_out() {
    struct Silent(Arc<AtomicUsize>);
    #[async_trait]
    impl Fetcher for Silent {
        async fn get(&self, _rel: &str) -> Result<Bytes, CoreError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            std::future::pending().await
        }
    }
    let env = Env::new();
    // Counts anything the plugin's own fetcher is asked for: must stay zero for Beta.
    let own = env.gate_on("prj_a", "");
    own.release();
    let app = two_channels(&env);
    let ludix = app.ludix();
    ludix.set_channels_need_remote(true);
    let asked = Arc::new(AtomicUsize::new(0));
    let silent = Remote::new(Arc::new(Silent(asked.clone())), "prj_a".into(), pubkey());
    ludix.set_remote("a", BETA, silent).unwrap();
    let started = std::time::Instant::now();
    let err = block_on(ludix.check_within("a", Some(BETA), std::time::Duration::from_millis(150)))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Network, "{err}");
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    assert!(asked.load(Ordering::SeqCst) > 0, "the remote was asked");
    assert_eq!(
        own.seen.load(Ordering::SeqCst),
        0,
        "never the plugin's fetcher"
    );
    assert_eq!(ludix.status("a", Some(BETA)).unwrap(), GameState::Idle);
    // The slot is free and a working remote answers a bounded check.
    let good = Remote::new(
        Arc::new(DirFetcher::new(env.cdn.path().to_path_buf())),
        "prj_a".into(),
        pubkey(),
    );
    ludix.set_remote("a", BETA, good).unwrap();
    let r = ok(block_on(ludix.check_within(
        "a",
        Some(BETA),
        std::time::Duration::from_secs(30),
    )));
    assert_eq!(r["version"], "2.0.0");
}
