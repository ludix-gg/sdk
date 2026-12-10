//! `Ludix::set_install_dir`: re-pointing a registered game at another folder.

mod common;

use std::sync::atomic::Ordering;

use common::*;
use ludix_core::model::Policy;
use serde_json::json;
use tauri::async_runtime::{block_on, spawn};
use tauri::test::MockRuntime;
use tauri::App;
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::LudixExt;

fn dir_of(app: &App<MockRuntime>, id: &str) -> String {
    app.ludix()
        .games()
        .into_iter()
        .find(|g| g.id == id)
        .unwrap()
        .install_dir
}

#[test]
fn set_install_dir_replaces_dir() {
    let env = Env::new();
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let new = env.dir("elsewhere");
    let info = app
        .ludix()
        .set_install_dir("a", &new.to_string_lossy())
        .unwrap();
    assert_eq!(info.id, "a");
    assert!(info.install_dir.ends_with("elsewhere"));
    assert_eq!(dir_of(&app, "a"), info.install_dir);
    assert_eq!(app.ludix().games().len(), 1);
}

#[test]
fn set_install_dir_unknown_game() {
    let env = Env::new();
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let e = app.ludix().set_install_dir("zz", "x").unwrap_err();
    assert_eq!(e.kind, ErrorKind::NotConfigured);
}

#[test]
fn set_install_dir_refused_while_busy() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let gate = env.gate("prj_a");
    let app = env.app(vec![env.game("a", "prj_a", "a")]);
    let before = dir_of(&app, "a");
    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().update("a", None, |_| {}).await });
    wait_until("blob download", || gate.seen.load(Ordering::SeqCst) > 0);
    let e = app
        .ludix()
        .set_install_dir("a", &env.dir("b").to_string_lossy())
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Busy);
    assert_eq!(dir_of(&app, "a"), before);
    gate.release();
    block_on(task).unwrap().unwrap();
    app.ludix()
        .set_install_dir("a", &env.dir("b").to_string_lossy())
        .unwrap();
}

#[test]
fn set_install_dir_refused_while_running() {
    let env = Env::new();
    #[cfg(windows)]
    let (exe, args, src) = (
        "game.exe",
        json!(["/c", "ping", "-n", "30", "127.0.0.1", ">nul"]),
        std::path::PathBuf::from(
            std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()),
        )
        .join(r"System32\cmd.exe"),
    );
    #[cfg(not(windows))]
    let (exe, args, src) = (
        "game",
        json!(["-c", "sleep 30"]),
        std::path::PathBuf::from("/bin/sh"),
    );
    std::fs::create_dir_all(env.dir("a")).unwrap();
    std::fs::copy(src, env.dir("a").join(exe)).unwrap();
    let g = env.launchable("a", "prj_a", "a", json!({ "exe": exe, "args": args }));
    let app = env.app(vec![g]);
    let before = dir_of(&app, "a");
    let pid = app.ludix().launch("a", None, vec![]).unwrap().pid;
    let e = app
        .ludix()
        .set_install_dir("a", &env.dir("b").to_string_lossy())
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::GameRunning);
    assert_eq!(dir_of(&app, "a"), before);
    #[cfg(windows)]
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .output();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("kill")
        .arg(pid.to_string())
        .output();
}

#[test]
fn set_install_dir_invalid_keeps_old() {
    let env = Env::new();
    let g = env.launchable("a", "prj_a", "a", json!({ "exe": "main.exe" }));
    let app = env.app(vec![g]);
    let before = app.ludix().games();
    let e = app.ludix().set_install_dir("a", "").unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    assert_eq!(app.ludix().games(), before);
}
