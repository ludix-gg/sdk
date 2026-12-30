//! Games with builds for several systems, and games with none for this computer.

mod common;

use std::sync::Arc;

use common::*;
use ludix_core::fetch::DirFetcher;
use ludix_core::sign::PublicKey;
use ludix_core::state::LocalState;
use ludix_core::sync::{sync, Remote, SyncOptions};
use ludix_core::system::{LINUX, MACOS, WINDOWS};
use ludix_core::testkit::{publish_systems, TestBuild};
use serde_json::{json, Value};
use tauri::async_runtime::block_on;
use tauri::test::MockRuntime;
use tauri::App;
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::LudixExt;

/// The build this computer installs, and another system's.
fn systems() -> (&'static str, &'static str) {
    let own = own_system();
    (own, if own == LINUX { MACOS } else { LINUX })
}

fn publish(env: &Env, seq: u64, builds: &[(&str, &str)]) {
    let files: Vec<[(&str, &[u8]); 1]> = builds
        .iter()
        .map(|(system, _)| [("built-for.txt", system.as_bytes())])
        .collect();
    let builds: Vec<TestBuild> = builds
        .iter()
        .zip(&files)
        .map(|((system, version), files)| TestBuild {
            system,
            version,
            files,
            ..Default::default()
        })
        .collect();
    publish_systems(env.cdn.path(), &key(), "prj_a", CH, seq, &builds);
}

fn update(app: &App<MockRuntime>) -> Value {
    serde_json::to_value(block_on(app.ludix().update("a", None, |_| {})).unwrap()).unwrap()
}

#[test]
fn installs_the_build_for_this_computer() {
    let (own, other) = systems();
    let env = Env::new();
    publish(&env, 1, &[(other, "2.0.0"), (own, "1.0.0")]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    assert_eq!(update(&app)["version"], "1.0.0");
    let text = std::fs::read_to_string(env.dir("a").join("built-for.txt")).unwrap();
    assert_eq!(text, own);
}

#[test]
fn without_a_build_everything_answers_no_build_and_changes_nothing() {
    let (own, other) = systems();
    let env = Env::new();
    publish(&env, 1, &[(own, "1.0.0")]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    update(&app);
    let installed = env.dir("a").join("built-for.txt");
    std::fs::write(&installed, "changed").unwrap();

    publish(&env, 2, &[(other, "2.0.0")]);
    let none =
        json!({ "status": "noBuild", "reason": "notOffered", "system": own, "installed": true });
    let ludix = app.ludix();
    let check = block_on(ludix.check("a", None)).unwrap();
    assert_eq!(serde_json::to_value(check).unwrap(), none);
    let verify = block_on(ludix.verify("a", None)).unwrap();
    assert_eq!(serde_json::to_value(verify).unwrap(), none);
    let (events, on_event) = sink();
    let repair = block_on(ludix.repair("a", None, on_event)).unwrap();
    assert_eq!(serde_json::to_value(repair).unwrap(), none);
    assert_eq!(
        events.lock().unwrap().last().unwrap(),
        &json!({ "event": "done", "data": { "outcome": none } })
    );
    assert_eq!(update(&app), none);
    let elsewhere = env.app(vec![env.game("a", "prj_a", "b")]);
    assert_eq!(update(&elsewhere)["installed"], false);
    assert_eq!(std::fs::read_to_string(installed).unwrap(), "changed");
}

#[test]
fn a_game_can_ask_for_the_windows_build_everywhere() {
    let env = Env::new();
    publish(
        &env,
        1,
        &[
            ("windows", "1.0.0"),
            ("macos", "2.0.0"),
            ("linux-x64", "2.0.0"),
        ],
    );
    let mut game = env.game("a", "prj_a", "a");
    game.system = Some(WINDOWS.into());
    let app = env.app(vec![game]);
    assert_eq!(update(&app)["version"], "1.0.0");
}

#[test]
fn another_systems_folder_is_refused_in_the_players_words() {
    let (own, other) = systems();
    let title = if other == LINUX { "Linux" } else { "Mac" };
    let env = Env::new();
    publish(&env, 1, &[(other, "1.0.0")]);
    let fetcher = Arc::new(DirFetcher::new(env.cdn.path().to_path_buf()));
    let key = PublicKey::from_base64(&key().public_b64()).unwrap();
    let remote = Remote::new(fetcher, "prj_a".into(), key);
    let mut opts = SyncOptions::new(CH);
    opts.system = Some(other.into());
    block_on(sync(&remote, &env.dir("a"), &opts, |_| {})).unwrap();

    publish(&env, 2, &[(own, "2.0.0")]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let e = block_on(app.ludix().update("a", None, |_| {})).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    assert_eq!(
        e.message,
        format!("This folder holds the {title} version of the game. Choose another folder.")
    );
}

#[test]
fn a_copy_this_computer_cannot_run_does_not_count_as_installed() {
    let (own, other) = systems();
    let env = Env::new();
    publish(&env, 1, &[(own, "1.0.0")]);
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    update(&app);
    publish(&env, 2, &[(other, "2.0.0")]);
    assert_eq!(update(&app)["installed"], true);

    let mut state = LocalState::load(&env.dir("a")).unwrap();
    state.system = Some(other.into());
    state.save(&env.dir("a")).unwrap();
    assert_eq!(update(&app)["installed"], false);
    // The Windows build on another system, asked for on purpose.
    state.system = None;
    state.save(&env.dir("a")).unwrap();
    assert_eq!(update(&app)["installed"], true);
}

#[test]
fn only_windows_can_be_asked_for() {
    let env = Env::new();
    let app = env.app(vec![]);
    let mut game = env.game("a", "prj_a", "a");
    game.system = Some(LINUX.into());
    let e = app.ludix().register(game).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
}
