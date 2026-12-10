//! `launch` and the Running state, end to end through the plugin's Rust API and IPC.
//!
//! The "game" is a copy of the platform shell placed inside the temp install dir
//! (`cmd.exe` on Windows, `/bin/sh` elsewhere), so it passes the inside-the-install-dir rule
//! and its exit code and lifetime are scriptable through the configured args.

mod common;

use std::path::Path;
use std::sync::atomic::Ordering;

use common::*;
use ludix_core::model::Policy;
use serde_json::{json, Value};
use tauri::async_runtime::{block_on, spawn};
use tauri::test::MockRuntime;
use tauri::App;
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::game::GameState;
use tauri_plugin_ludix::LudixExt;

#[cfg(windows)]
const EXE: &str = "game.exe";
#[cfg(not(windows))]
const EXE: &str = "game";

/// Copy the platform shell to `dir/rel` (creating folders) to act as the game executable.
fn install_shell(dir: &Path, rel: &str) {
    let dest = dir.join(rel);
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    #[cfg(windows)]
    let src = std::path::PathBuf::from(
        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()),
    )
    .join(r"System32\cmd.exe");
    #[cfg(not(windows))]
    let src = std::path::PathBuf::from("/bin/sh");
    std::fs::copy(src, dest).unwrap();
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Shell args that exit with `code` straight away.
fn exit_args(code: i32) -> Vec<String> {
    if cfg!(windows) {
        strs(&["/c", "exit", &code.to_string()])
    } else {
        vec!["-c".into(), format!("exit {code}")]
    }
}

/// Shell args that keep running until a file named `stop` appears in the working dir, then
/// exit with 7.
fn wait_args() -> Vec<String> {
    if cfg!(windows) {
        // No spaces in any arg, so Rust passes them unquoted and cmd sees one plain command line.
        strs(&[
            "/c",
            "for",
            "/l",
            "%i",
            "in",
            "(0,0,1)",
            "do",
            "@if",
            "exist",
            "stop",
            "(exit",
            "7)",
            "else",
            "ping",
            "-n",
            "2",
            "127.0.0.1",
            ">nul",
        ])
    } else {
        strs(&["-c", "while [ ! -e stop ]; do sleep 0.05; done; exit 7"])
    }
}

/// Shell args that exit 4 if `marker` exists in the working dir, else 9.
fn marker_args() -> Vec<String> {
    if cfg!(windows) {
        strs(&[
            "/c", "if", "exist", "marker", "(exit", "4)", "else", "exit", "9",
        ])
    } else {
        strs(&["-c", "[ -e marker ] && exit 4 || exit 9"])
    }
}

/// A launchable game whose exe (a shell copy at `<dir>/<EXE>`) is run with `args`.
fn shell_game(
    env: &Env,
    id: &str,
    dir: &str,
    args: Vec<String>,
) -> tauri_plugin_ludix::config::GameConfig {
    install_shell(&env.dir(dir), EXE);
    env.launchable(id, "prj_a", dir, json!({ "exe": EXE, "args": args }))
}

fn state(id: &str, s: &str) -> Value {
    json!({ "event": "ludix://game-state", "payload": { "gameId": id, "state": s } })
}

fn exited(id: &str, code: i32) -> Value {
    json!({ "event": "ludix://game-exited", "payload": { "gameId": id, "code": code } })
}

fn events_of(events: &Events, id: &str) -> Vec<Value> {
    events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e["payload"]["gameId"] == id)
        .cloned()
        .collect()
}

fn wait_exited(events: &Events, id: &str) {
    wait_until("game exit and idle", || {
        let ev = events_of(events, id);
        ev.iter().any(|e| e["event"] == "ludix://game-exited")
            && ev.last() == Some(&state(id, "idle"))
    });
}

fn stop(env: &Env, dir: &str) {
    std::fs::write(env.dir(dir).join("stop"), b"").unwrap();
}

fn launch(
    app: &App<MockRuntime>,
    id: &str,
    extra: &[&str],
) -> Result<Value, tauri_plugin_ludix::error::Error> {
    app.ludix()
        .launch(id, None, strs(extra))
        .map(|r| serde_json::to_value(r).unwrap())
}

#[test]
fn launch_runs_reports_exit_code_and_returns_to_idle() {
    let env = Env::new();
    let app = env.app(vec![shell_game(&env, "a", "a", exit_args(3))]);
    let events = app_events(&app);
    let r = launch(&app, "a", &[]).unwrap();
    assert!(r["pid"].as_u64().unwrap() > 0, "{r}");
    assert_eq!(
        r.as_object().unwrap().len(),
        1,
        "launch returns {{ pid }}: {r}"
    );
    wait_exited(&events, "a");
    assert_eq!(
        events_of(&events, "a"),
        vec![state("a", "running"), exited("a", 3), state("a", "idle")]
    );
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    // It can be launched again once it has exited.
    launch(&app, "a", &[]).unwrap();
    wait_until("second exit", || events_of(&events, "a").len() == 6);
}

#[test]
fn running_game_refuses_update_and_launch_but_allows_check_and_verify() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let app = env.app(vec![shell_game(&env, "a", "a", wait_args())]);
    let events = app_events(&app);
    launch(&app, "a", &[]).unwrap();
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);

    assert_eq!(
        block_on(app.ludix().update("a", None, |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::GameRunning
    );
    assert_eq!(
        block_on(app.ludix().repair("a", None, |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::GameRunning
    );
    assert_eq!(launch(&app, "a", &[]).unwrap_err().kind, ErrorKind::Busy);
    assert!(
        !env.dir("a").join("a.txt").exists(),
        "nothing was written while running"
    );

    // Read-only operations are allowed, and the visible state stays `running` throughout.
    let c = serde_json::to_value(block_on(app.ludix().check("a", None)).unwrap()).unwrap();
    assert_eq!(c["status"], "updateAvailable");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);
    let v = serde_json::to_value(block_on(app.ludix().verify("a", None)).unwrap()).unwrap();
    assert_eq!(v["missing"], json!(["a.txt"]));
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);

    stop(&env, "a");
    wait_exited(&events, "a");
    assert_eq!(
        events_of(&events, "a"),
        vec![state("a", "running"), exited("a", 7), state("a", "idle")]
    );
    // Updates work again once it has exited.
    assert_eq!(
        serde_json::to_value(block_on(app.ludix().update("a", None, |_| {})).unwrap()).unwrap()
            ["status"],
        "updated"
    );
}

#[test]
fn launch_while_updating_is_busy() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &as_refs(&many_files(5)));
    let gate = env.gate("prj_a");
    let app = env.app(vec![shell_game(&env, "a", "a", exit_args(3))]);
    let events = app_events(&app);
    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().update("a", None, |_| {}).await });
    wait_until("blob download", || gate.seen.load(Ordering::SeqCst) > 0);
    assert_eq!(launch(&app, "a", &[]).unwrap_err().kind, ErrorKind::Busy);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Updating);
    gate.release();
    assert!(block_on(task).unwrap().is_ok());
    launch(&app, "a", &[]).unwrap();
    wait_exited(&events, "a");
    // The refused launch left no trace.
    assert_eq!(
        events_of(&events, "a"),
        vec![
            state("a", "updating"),
            state("a", "idle"),
            state("a", "running"),
            exited("a", 3),
            state("a", "idle")
        ]
    );
}

/// A check in flight (e.g. a launcher's background check) does not hold Play back: the game
/// starts, shows `running`, and stays `running` when the check ends.
#[test]
fn launch_while_checking_is_admitted_and_stays_running() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let gate = env.gate_on("prj_a", "");
    let app = env.app(vec![shell_game(&env, "a", "a", wait_args())]);
    let events = app_events(&app);
    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().check("a", None).await });
    wait_until("check fetching", || gate.seen.load(Ordering::SeqCst) > 0);
    launch(&app, "a", &[]).unwrap();
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);
    // Still no update while the game runs.
    assert_eq!(
        block_on(app.ludix().update("a", None, |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::GameRunning
    );
    gate.release();
    assert!(block_on(task).unwrap().is_ok());
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);
    stop(&env, "a");
    wait_exited(&events, "a");
    wait_until("idle", || {
        events_of(&events, "a").last() == Some(&state("a", "idle"))
    });
    assert_eq!(
        events_of(&events, "a"),
        vec![
            state("a", "checking"),
            state("a", "running"),
            exited("a", 7),
            state("a", "idle")
        ]
    );
}

/// The game exits while a check started during play is still in flight: the state goes
/// running → checking (after the exit event) → idle, never straight to idle while busy.
#[test]
fn game_exit_during_check_shows_the_check_then_idle() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let app = env.app(vec![shell_game(&env, "a", "a", wait_args())]);
    let events = app_events(&app);
    launch(&app, "a", &[]).unwrap();
    let gate = env.gate_on("prj_a", "");
    let h = app.handle().clone();
    let task = spawn(async move { h.ludix().check("a", None).await });
    wait_until("check fetching", || gate.seen.load(Ordering::SeqCst) > 0);
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);

    stop(&env, "a");
    wait_until("exit", || {
        events_of(&events, "a")
            .iter()
            .any(|e| e["event"] == "ludix://game-exited")
    });
    wait_until("checking", || {
        app.ludix().status("a", None).unwrap() == GameState::Checking
    });
    // The check still holds the game: no update until it ends.
    assert_eq!(
        block_on(app.ludix().update("a", None, |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::Busy
    );
    gate.release();
    assert!(block_on(task).unwrap().is_ok());
    wait_until("idle", || {
        events_of(&events, "a").last() == Some(&state("a", "idle"))
    });
    assert_eq!(
        events_of(&events, "a"),
        vec![
            state("a", "running"),
            exited("a", 7),
            state("a", "checking"),
            state("a", "idle")
        ]
    );
}

/// A running game counts as active for the shared-folder rule: an update of an overlapping
/// game is refused with `GameRunning`, a launch with `Busy`; read-only checks pass.
#[test]
fn running_game_blocks_overlapping_games() {
    let env = Env::new();
    env.publish("prj_a", 1, "1.0.0", &[("a.txt", b"aaa", Policy::Managed)]);
    let app = env.app(vec![
        shell_game(&env, "a", "shared", wait_args()),
        shell_game(&env, "same", "shared", exit_args(3)),
        env.game("child", "prj_a", "shared/sub"),
        env.game("parent", "prj_a", ""),
        shell_game(&env, "apart", "apart", exit_args(3)),
    ]);
    let events = app_events(&app);
    launch(&app, "a", &[]).unwrap();
    assert_eq!(
        block_on(app.ludix().update("child", None, |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::GameRunning
    );
    assert_eq!(
        block_on(app.ludix().repair("parent", None, |_| {}))
            .unwrap_err()
            .kind,
        ErrorKind::GameRunning
    );
    assert_eq!(launch(&app, "same", &[]).unwrap_err().kind, ErrorKind::Busy);
    assert!(block_on(app.ludix().check("child", None)).is_ok());
    assert_eq!(app.ludix().status("child", None).unwrap(), GameState::Idle);
    // A game in an unrelated folder launches while `a` runs.
    launch(&app, "apart", &[]).unwrap();
    wait_exited(&events, "apart");
    stop(&env, "shared");
    wait_exited(&events, "a");
    assert!(block_on(app.ludix().update("child", None, |_| {})).is_ok());
}

#[test]
fn extra_args_need_allow_extra_args() {
    let env = Env::new();
    install_shell(&env.dir("b"), EXE);
    let (prefix, extra): (Vec<String>, Vec<&str>) = if cfg!(windows) {
        (strs(&["/c"]), vec!["exit", "5"])
    } else {
        (strs(&["-c"]), vec!["exit 5"])
    };
    let app = env.app(vec![
        shell_game(&env, "a", "a", exit_args(3)),
        env.launchable(
            "b",
            "prj_a",
            "b",
            json!({ "exe": EXE, "args": prefix, "allowExtraArgs": true }),
        ),
    ]);
    let events = app_events(&app);
    let err = launch(&app, "a", &["x"]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid, "{err:?}");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    launch(&app, "a", &[]).unwrap();
    wait_exited(&events, "a");
    assert_eq!(
        events_of(&events, "a"),
        vec![state("a", "running"), exited("a", 3), state("a", "idle")]
    );

    // Allowed: appended after the configured args (here they complete the command).
    launch(&app, "b", &extra).unwrap();
    wait_exited(&events, "b");
    assert_eq!(events_of(&events, "b")[1], exited("b", 5));
}

/// Make `link` point at the directory `target` (a junction on Windows, a symlink elsewhere).
fn link_dir(target: &Path, link: &Path) {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                target.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(out.status.success(), "mklink /J failed: {out:?}");
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// The exe and cwd checks run again at launch, after canonicalisation: whatever passed at
/// registration may have been swapped for a link to outside the install dir since.
#[test]
fn launch_rechecks_exe_and_cwd() {
    let env = Env::new();
    let outside = env.dir("outside");
    install_shell(&outside, &format!("bin/{EXE}"));
    std::fs::create_dir_all(outside.join("data")).unwrap();

    let exe_in = |dir: &str, exe: &str| {
        install_shell(&env.dir(dir), &format!("bin/{EXE}"));
        std::fs::write(env.dir(dir).join("file.txt"), b"x").unwrap();
        std::fs::create_dir_all(env.dir(dir).join("data")).unwrap();
        env.launchable(
            dir,
            "prj_a",
            dir,
            json!({ "exe": exe, "args": exit_args(3) }),
        )
    };
    let with_cwd = |dir: &str, cwd: &str| {
        let mut g = exe_in(dir, &format!("bin/{EXE}"));
        g.launch.as_mut().unwrap().cwd = Some(cwd.into());
        g
    };
    let app = env.app(vec![
        env.game("nolaunch", "prj_a", "nolaunch"),
        exe_in("root", "."),
        exe_in("dir", "bin"),
        exe_in("missing", "bin/nope.exe"),
        exe_in("swapexe", &format!("bin/{EXE}")),
        exe_in("swaproot", &format!("bin/{EXE}")),
        with_cwd("cwdmissing", "nope"),
        with_cwd("cwdfile", "file.txt"),
        with_cwd("cwdswap", "data"),
    ]);
    let events = app_events(&app);

    // Swap folders for links to outside the install dir after registration.
    std::fs::remove_dir_all(env.dir("swapexe").join("bin")).unwrap();
    link_dir(&outside.join("bin"), &env.dir("swapexe").join("bin"));
    std::fs::rename(env.dir("swaproot"), env.dir("swaproot-old")).unwrap();
    link_dir(&outside, &env.dir("swaproot"));
    std::fs::remove_dir_all(env.dir("cwdswap").join("data")).unwrap();
    link_dir(&outside.join("data"), &env.dir("cwdswap").join("data"));

    for id in [
        "nolaunch",
        "root",
        "dir",
        "missing",
        "swapexe",
        "swaproot",
        "cwdmissing",
        "cwdfile",
        "cwdswap",
    ] {
        let err = launch(&app, id, &[]).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{id}: {err:?}");
        assert_eq!(
            app.ludix().status(id, None).unwrap(),
            GameState::Idle,
            "{id}"
        );
    }
    assert_eq!(
        launch(&app, "nope", &[]).unwrap_err().kind,
        ErrorKind::NotConfigured
    );
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        events.lock().unwrap().is_empty(),
        "refused launches emit nothing: {:?}",
        events.lock().unwrap()
    );
}

/// The default cwd is the exe's folder; a configured cwd (inside the install dir) is used.
#[test]
fn cwd_defaults_to_exe_folder() {
    let env = Env::new();
    install_shell(&env.dir("a"), &format!("bin/{EXE}"));
    std::fs::write(env.dir("a").join("bin/marker"), b"").unwrap();
    std::fs::create_dir_all(env.dir("a").join("data")).unwrap();
    let app = env.app(vec![
        env.launchable(
            "dflt",
            "prj_a",
            "a",
            json!({ "exe": format!("bin/{EXE}"), "args": marker_args() }),
        ),
        env.launchable(
            "cwd",
            "prj_a",
            "a",
            json!({ "exe": format!("bin/{EXE}"), "args": marker_args(), "cwd": "data" }),
        ),
    ]);
    let events = app_events(&app);
    launch(&app, "dflt", &[]).unwrap();
    wait_exited(&events, "dflt");
    assert_eq!(events_of(&events, "dflt")[1], exited("dflt", 4));
    launch(&app, "cwd", &[]).unwrap();
    wait_exited(&events, "cwd");
    assert_eq!(events_of(&events, "cwd")[1], exited("cwd", 9));
}

#[test]
fn spawn_failure_is_an_error_and_stays_idle() {
    let env = Env::new();
    std::fs::create_dir_all(env.dir("a")).unwrap();
    // A regular file inside the install dir that is not a program.
    std::fs::write(env.dir("a").join(EXE), b"definitely not a program").unwrap();
    let app = env.app(vec![env.launchable(
        "a",
        "prj_a",
        "a",
        json!({ "exe": EXE }),
    )]);
    let events = app_events(&app);
    let err = launch(&app, "a", &[]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io, "{err:?}");
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        events.lock().unwrap().is_empty(),
        "{:?}",
        events.lock().unwrap()
    );
}

/// IPC shape: `launch({ gameId, extraArgs? })` → `{ pid }`. The child is watched independently
/// of the webview: closing it does not stop the exit event or the return to idle.
#[test]
fn ipc_launch_and_webview_independent_wait() {
    let env = Env::new();
    let app = env.app(vec![
        shell_game(&env, "a", "a", wait_args()),
        shell_game(&env, "b", "b", exit_args(3)),
    ]);
    let events = app_events(&app);
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        // The webview data folder: this test's own temporary folder, not the app-local-data one.
        .data_directory(env.webview.path().to_path_buf())
        .build()
        .unwrap();
    let r = ipc(&w, "launch", json!({ "gameId": "a" })).unwrap();
    assert!(r["pid"].as_u64().unwrap() > 0);
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "a" })),
        Ok(json!("running"))
    );
    let err = ipc(&w, "launch", json!({ "gameId": "b", "extraArgs": ["x"] })).unwrap_err();
    assert_eq!(err["kind"], "Invalid");
    assert!(ipc(&w, "launch", json!({ "gameId": "b", "extraArgs": [] })).is_ok());
    assert_eq!(
        ipc(&w, "launch", json!({ "gameId": "zz" })).unwrap_err()["kind"],
        "NotConfigured"
    );

    w.destroy().unwrap();
    stop(&env, "a");
    wait_exited(&events, "a");
    assert_eq!(events_of(&events, "a")[1], exited("a", 7));
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Idle);
}

/// Windows `Command` appends `.exe` to a program path without that extension and runs the
/// sibling if it exists, so only `.exe` targets are accepted: the validated file is the one run.
#[cfg(windows)]
#[test]
fn windows_only_launches_exe_files() {
    let env = Env::new();
    install_shell(&env.dir("a"), "bin/game.exe");
    std::fs::write(
        env.dir("a").join("bin/game"),
        b"validated, but not what would run",
    )
    .unwrap();
    install_shell(&env.dir("a"), "bin/game.com.exe");
    std::fs::write(env.dir("a").join("bin/game.com"), b"x").unwrap();
    std::fs::write(env.dir("a").join("bin/run.bat"), b"exit 3").unwrap();
    let app = env.app(vec![
        env.launchable(
            "noext",
            "prj_a",
            "a",
            json!({ "exe": "bin/game", "args": exit_args(3) }),
        ),
        env.launchable(
            "com",
            "prj_a",
            "a",
            json!({ "exe": "bin/game.com", "args": exit_args(3) }),
        ),
        env.launchable("bat", "prj_a", "a", json!({ "exe": "bin/run.bat" })),
        env.launchable(
            "upper",
            "prj_a",
            "a",
            json!({ "exe": "bin/GAME.EXE", "args": exit_args(3) }),
        ),
    ]);
    let events = app_events(&app);
    for id in ["noext", "com", "bat"] {
        let err = launch(&app, id, &[]).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{id}: {err:?}");
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        events.lock().unwrap().is_empty(),
        "{:?}",
        events.lock().unwrap()
    );
    // The extension check is case-insensitive.
    launch(&app, "upper", &[]).unwrap();
    wait_exited(&events, "upper");
}

/// A channel runs its own copy of the exe, from its own folder, alongside the default channel;
/// its events name the channel.
#[test]
fn channel_launch_runs_its_copy_alongside_live() {
    let env = Env::new();
    let app = env.app(vec![shell_game(&env, "a", "a", wait_args())]);
    install_shell(&env.dir("a (beta)"), EXE);
    let events = app_events(&app);
    launch(&app, "a", &[]).unwrap();
    app.ludix().launch("a", Some("beta"), vec![]).unwrap();
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);
    assert_eq!(
        app.ludix().status("a", Some("beta")).unwrap(),
        GameState::Running
    );
    assert_eq!(
        app.ludix()
            .launch("a", Some("beta"), vec![])
            .unwrap_err()
            .kind,
        ErrorKind::Busy
    );
    stop(&env, "a (beta)");
    let beta = |e: &Value| e["payload"]["channel"] == "beta";
    wait_until("beta exit", || {
        events.lock().unwrap().iter().filter(|e| beta(e)).count() == 3
    });
    let ev: Vec<Value> = events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| beta(e))
        .cloned()
        .collect();
    assert_eq!(
        ev,
        [
            json!({ "event": "ludix://game-state", "payload": { "gameId": "a", "channel": "beta", "state": "running" } }),
            json!({ "event": "ludix://game-exited", "payload": { "gameId": "a", "channel": "beta", "code": 7 } }),
            json!({ "event": "ludix://game-state", "payload": { "gameId": "a", "channel": "beta", "state": "idle" } }),
        ]
    );
    assert_eq!(app.ludix().status("a", None).unwrap(), GameState::Running);
    stop(&env, "a");
    wait_exited(&events, "a");
}
