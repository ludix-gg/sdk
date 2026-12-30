//! The core's IPC commands on a mock app: the game's argv comes only from the baked options and
//! the saved choices, prefs persist, and a saved install folder is applied on the next start.
//! The "game" is the platform shell, which exits with the code its args name.

use ludix_launcher::spec::BakedConfig;
use ludix_launcher::PluginConfig;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{App, Listener};
use tauri_plugin_ludix::LudixExt;

#[cfg(windows)]
const EXE: &str = "game.exe";
#[cfg(not(windows))]
const EXE: &str = "game";

const COMMANDS: &[&str] = &[
    "config",
    "prefs",
    "set_prefs",
    "play",
    "set_install_dir",
    "open_url",
    "server_status",
    "news",
    "welcome",
    "release_notes",
    "unseen_release_notes",
    "mark_release_notes_seen",
];

fn install_shell(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    #[cfg(windows)]
    let src = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
        .join(r"System32\cmd.exe");
    #[cfg(windows)]
    std::fs::copy(src, dir.join(EXE)).unwrap();
    // A script that becomes the shell: macOS kills copies of its own programs.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dir.join(EXE), "#!/bin/sh\nexec /bin/sh \"$@\"\n").unwrap();
        std::fs::set_permissions(dir.join(EXE), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn pubkey() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut b = [0x66u8; 32];
    b[0] = 0x58;
    STANDARD.encode(b)
}

fn baked(install_dir: &Path) -> BakedConfig {
    let template = if cfg!(windows) {
        json!(["/c", "exit", "{value}"])
    } else {
        json!(["-c", "exit {value}"])
    };
    BakedConfig::parse(
        &json!({
            "template": { "id": "hero", "version": "1.0.0" },
            "values": { "serverName": "Test" },
            "system": {
                "cdn": "https://cdn.invalid",
                "games": [{
                    "id": "main", "project": "prj_main", "publicKey": pubkey(),
                    "channel": "live", "exe": EXE,
                    "installDir": install_dir.to_str().unwrap()
                }],
                "launcher": { "project": "prj_l", "channel": "live" },
                "updaterPubkey": "SECRET-UPDATER-KEY"
            },
            "launchOptions": [{
                "id": "code", "label": "Exit code", "kind": "text",
                "argTemplate": template, "pattern": "[0-9]{1,3}", "maxLength": 3, "default": "5"
            }]
        })
        .to_string(),
    )
    .unwrap()
}

fn app(identifier: &str, baked: BakedConfig) -> App<MockRuntime> {
    let mut ctx = mock_context(noop_assets());
    ctx.config_mut().identifier = identifier.to_string();
    for c in COMMANDS {
        ctx.runtime_authority_mut().__allow_command(
            format!("plugin:ludix-launcher|{c}"),
            tauri::utils::acl::ExecutionContext::Local,
        );
    }
    mock_builder()
        .plugin(tauri_plugin_ludix::init_with_config(baked.plugin_config()))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(ludix_launcher::init_with_options(
            baked,
            ludix_launcher::CoreOptions {
                data_dir: Some(test_data(identifier)),
                ..Default::default()
            },
        ))
        .build(ctx)
        .unwrap()
}

fn ipc(w: &tauri::WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
    tauri::test::get_ipc_response(
        w,
        tauri::webview::InvokeRequest {
            cmd: format!("plugin:ludix-launcher|{cmd}"),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: if cfg!(windows) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .unwrap(),
            body: tauri::ipc::InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
    .map(|b| b.deserialize::<Value>().unwrap())
}

fn exit_codes(app: &App<MockRuntime>) -> Arc<Mutex<Vec<i64>>> {
    let codes: Arc<Mutex<Vec<i64>>> = Default::default();
    let c2 = codes.clone();
    app.listen_any("ludix://game-exited", move |e| {
        let v: Value = serde_json::from_str(e.payload()).unwrap();
        c2.lock().unwrap().push(v["code"].as_i64().unwrap());
    });
    codes
}

fn wait_for_exit(app: &App<MockRuntime>, codes: &Arc<Mutex<Vec<i64>>>, n: usize) -> i64 {
    let start = Instant::now();
    loop {
        if let Some(&c) = codes.lock().unwrap().get(n) {
            // Wait for the state to return to idle before the next launch.
            while app.ludix().status("main", None).unwrap()
                != tauri_plugin_ludix::game::GameState::Idle
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            return c;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no exit #{n}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A mock app's app-data folder: under the temporary folder, never `%APPDATA%`.
fn test_data(identifier: &str) -> PathBuf {
    std::env::temp_dir().join(identifier)
}

/// App-data folder of a mock app, removed when dropped.
struct AppData(PathBuf);
impl Drop for AppData {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn commands_build_argv_natively_and_persist_prefs() {
    let t = tempfile::tempdir().unwrap();
    let (dir_a, dir_b) = (t.path().join("a"), t.path().join("b"));
    install_shell(&dir_a);
    install_shell(&dir_b);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let identifier = format!("gg.ludix.test.core{}x{nanos}", std::process::id());

    let app1 = app(&identifier, baked(&dir_a));
    let _data = AppData(test_data(&app1.config().identifier));
    let codes = exit_codes(&app1);
    let w = tauri::WebviewWindowBuilder::new(&app1, "main", Default::default())
        .data_directory(test_data(&app1.config().identifier).join("webview"))
        .build()
        .unwrap();

    // config: values and definitions, no keys.
    let cfg = ipc(&w, "config", json!({})).unwrap();
    assert_eq!(cfg["values"]["serverName"], "Test");
    assert_eq!(cfg["games"], json!([{ "id": "main" }]));
    assert_eq!(cfg["launchOptions"][0]["id"], "code");
    let text = cfg.to_string();
    assert!(!text.contains("publicKey") && !text.contains("SECRET-UPDATER-KEY"));
    assert!(!text.contains(&pubkey()));

    // Default choice; arguments the page sends are ignored.
    let mut autostart = ipc(&w, "prefs", json!({})).unwrap()["autostart"].clone();
    assert!(autostart.is_boolean());
    let r = ipc(
        &w,
        "play",
        json!({ "extraArgs": ["/c", "exit", "9"], "args": ["x"] }),
    )
    .unwrap();
    assert!(r["pid"].as_u64().unwrap() > 0);
    assert_eq!(wait_for_exit(&app1, &codes, 0), 5);

    // A saved choice is used; invalid ones are refused and change nothing.
    let saved = ipc(
        &w,
        "set_prefs",
        json!({ "prefs": { "choices": { "code": "7" }, "language": "en", "autostart": autostart } }),
    )
    .unwrap();
    // Old-shape `choices` are taken as the first game's; the answer has the new shape.
    assert_eq!(saved["gameChoices"], json!({ "main": { "code": "7" } }));
    assert!(saved.get("choices").is_none(), "{saved}");
    for bad in [
        json!({ "choices": { "code": "7 & exit 9" } }),
        json!({ "choices": { "code": "1234" } }),
        json!({ "choices": { "code": 7 } }),
        json!({ "choices": { "nope": true } }),
        json!({ "language": "<script>" }),
    ] {
        let mut p = bad.clone();
        p["autostart"] = autostart.clone();
        let err = ipc(&w, "set_prefs", json!({ "prefs": p })).unwrap_err();
        assert_eq!(err["kind"], "Invalid", "{bad}");
    }
    assert_eq!(
        ipc(&w, "prefs", json!({})).unwrap()["gameChoices"],
        json!({ "main": { "code": "7" } })
    );
    ipc(&w, "play", json!({ "gameId": "main" })).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 1), 7);
    assert_eq!(
        ipc(&w, "play", json!({ "gameId": "zz" })).unwrap_err()["kind"],
        "NotConfigured"
    );

    // Re-point the game; remembered across starts.
    let info = ipc(
        &w,
        "set_install_dir",
        json!({ "gameId": "main", "path": dir_b.to_str().unwrap() }),
    )
    .unwrap();
    let canon_b = tauri_plugin_ludix::config::canonical_lenient(&dir_b).unwrap();
    assert_eq!(
        tauri_plugin_ludix::config::cmp_key(Path::new(info["installDir"].as_str().unwrap())),
        tauri_plugin_ludix::config::cmp_key(dunce::simplified(&canon_b))
    );
    autostart = ipc(&w, "prefs", json!({})).unwrap()["autostart"].clone();
    w.destroy().unwrap();
    drop(app1);

    let app2 = app(&identifier, baked(&dir_a));
    let games = app2.ludix().games();
    assert_eq!(
        tauri_plugin_ludix::config::cmp_key(Path::new(&games[0].install_dir)),
        tauri_plugin_ludix::config::cmp_key(dunce::simplified(&canon_b))
    );
    let w2 = tauri::WebviewWindowBuilder::new(&app2, "main", Default::default())
        .data_directory(test_data(&app2.config().identifier).join("webview"))
        .build()
        .unwrap();
    let p = ipc(&w2, "prefs", json!({})).unwrap();
    assert_eq!(p["gameChoices"], json!({ "main": { "code": "7" } }));
    assert_eq!(p["language"], "en");
    assert_eq!(p["autostart"], autostart);
    assert!(p["installDirs"]["main"].is_string());
}

#[test]
fn open_url_refuses_non_web_schemes() {
    let t = tempfile::tempdir().unwrap();
    install_shell(&t.path().join("a"));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let identifier = format!("gg.ludix.test.open{}x{nanos}", std::process::id());
    let app = app(&identifier, baked(&t.path().join("a")));
    let _data = AppData(test_data(&app.config().identifier));
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    for bad in [
        "file:///C:/Windows/System32/calc.exe",
        "javascript:alert(1)",
        "ms-settings:privacy",
    ] {
        let err = ipc(&w, "open_url", json!({ "url": bad })).unwrap_err();
        assert_eq!(err["kind"], "Invalid", "{bad}: {err}");
    }
}

/// A one-request-per-connection HTTP server on 127.0.0.1 that answers every request with `body`.
fn serve(body: Vec<u8>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}/status.json")
}

fn status_app(t: &Path, status_url: Option<&str>) -> (App<MockRuntime>, AppData) {
    let mut cfg = serde_json::to_value(baked(&t.join("a"))).unwrap();
    if let Some(u) = status_url {
        cfg["values"]["statusUrl"] = json!(u);
    }
    status_app_with(cfg)
}

fn status_app_with(cfg: Value) -> (App<MockRuntime>, AppData) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let identifier = format!("gg.ludix.test.status{}x{nanos}", std::process::id());
    let app = app(&identifier, BakedConfig::parse(&cfg.to_string()).unwrap());
    let data = AppData(test_data(&app.config().identifier));
    (app, data)
}

#[test]
fn server_status_fetches_the_baked_url() {
    let t = tempfile::tempdir().unwrap();
    install_shell(&t.path().join("a"));

    let url = serve(br#"{"online":true,"players":42}"#.to_vec());
    let (app, _data) = status_app(t.path(), Some(&url));
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    // The page passes nothing; a URL argument would be ignored.
    let got = ipc(&w, "server_status", json!({ "url": "http://evil.invalid" })).unwrap();
    assert_eq!(got, json!({"online": true, "players": 42}));
    drop(w);
    drop(app);

    // Over the 64 KB cap: refused as a network error.
    let big = format!(
        r#"{{"online":true,"pad":"{}"}}"#,
        "x".repeat(ludix_launcher::status::MAX_BYTES)
    );
    let url = serve(big.into_bytes());
    let (app, _data2) = status_app(t.path(), Some(&url));
    let w = tauri::WebviewWindowBuilder::new(&app, "main2", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    let err = ipc(&w, "server_status", json!({})).unwrap_err();
    assert_eq!(err["kind"], "Network", "{err}");
    drop(w);
    drop(app);

    // Another shape: Invalid.
    let url = serve(br#"{"status":"up"}"#.to_vec());
    let (app, _data3) = status_app(t.path(), Some(&url));
    let w = tauri::WebviewWindowBuilder::new(&app, "main3", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    let err = ipc(&w, "server_status", json!({})).unwrap_err();
    assert_eq!(err["kind"], "Invalid", "{err}");
}

#[test]
fn server_status_without_a_url_is_not_configured() {
    let t = tempfile::tempdir().unwrap();
    install_shell(&t.path().join("a"));
    let (app, _data) = status_app(t.path(), None);
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    let err = ipc(&w, "server_status", json!({})).unwrap_err();
    assert_eq!(err["kind"], "NotConfigured", "{err}");
}

/// The Realms shape: no address on the launcher, each game's own under `values.games`.
#[test]
fn server_status_reads_the_named_games_url() {
    let t = tempfile::tempdir().unwrap();
    install_shell(&t.path().join("a"));
    let url = serve(br#"{"online":true,"players":7}"#.to_vec());
    let mut cfg = serde_json::to_value(baked(&t.path().join("a"))).unwrap();
    let mut other = cfg["system"]["games"][0].clone();
    other["id"] = json!("other");
    other["project"] = json!("prj_other");
    other["installDir"] = json!(t.path().join("b").to_str().unwrap());
    cfg["system"]["games"].as_array_mut().unwrap().push(other);
    cfg["values"]["games"] = json!({ "main": {}, "other": { "statusUrl": url } });
    let (app, _data) = status_app_with(cfg);
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    // A URL argument is still ignored.
    let got = ipc(
        &w,
        "server_status",
        json!({ "gameId": "other", "url": "http://evil.invalid" }),
    )
    .unwrap();
    assert_eq!(got, json!({"online": true, "players": 7}));
    // A game without an address, an unknown game, and the launcher itself have none.
    for body in [
        json!({ "gameId": "main" }),
        json!({ "gameId": "nope" }),
        json!({}),
    ] {
        let err = ipc(&w, "server_status", body.clone()).unwrap_err();
        assert_eq!(err["kind"], "NotConfigured", "{body}: {err}");
    }
}

fn notes_app(t: &Path, cdn: &str, tag: &str) -> (App<MockRuntime>, AppData) {
    let mut cfg = serde_json::to_value(baked(&t.join("a"))).unwrap();
    cfg["system"]["cdn"] = json!(cdn);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let identifier = format!("gg.ludix.test.notes{tag}{}x{nanos}", std::process::id());
    let app = app(&identifier, BakedConfig::parse(&cfg.to_string()).unwrap());
    let data = AppData(test_data(&app.config().identifier));
    (app, data)
}

fn install_release(dir: &Path, release_id: &str) {
    std::fs::create_dir_all(dir.join(".ludix")).unwrap();
    std::fs::write(
        dir.join(".ludix").join("state.json"),
        json!({ "release_id": release_id }).to_string(),
    )
    .unwrap();
}

#[test]
fn release_notes_and_the_seen_state() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("a");
    install_shell(&game);
    let body = json!({"version": 1, "updatedAt": "u", "channel": "live", "releases": [
        {"releaseId": "rel_2", "version": "2.0", "publishedAt": "p2", "markdown": "## Two"},
        {"releaseId": "rel_1", "version": "1.0", "publishedAt": "p1", "markdown": "## One"}
    ]});
    let url = serve(body.to_string().into_bytes());
    let cdn = url.trim_end_matches("/status.json").to_string();
    let (app, data) = notes_app(t.path(), &cdn, "a");
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .data_directory(test_data(&app.config().identifier).join("webview"))
        .build()
        .unwrap();
    let seen_file = data.0.join("release-notes-seen.json");

    let got = ipc(&w, "release_notes", json!({})).unwrap();
    assert_eq!(got["channel"], "live");
    assert_eq!(got["releases"][1]["version"], "1.0");
    let err = ipc(&w, "release_notes", json!({"gameId": "nope"})).unwrap_err();
    assert_eq!(err["kind"], "NotConfigured", "{err}");

    // Nothing installed: no notice, nothing recorded.
    assert_eq!(
        ipc(&w, "unseen_release_notes", json!({})).unwrap(),
        Value::Null
    );
    assert!(!seen_file.exists());
    // First install: recorded silently.
    install_release(&game, "rel_1");
    assert_eq!(
        ipc(&w, "unseen_release_notes", json!({})).unwrap(),
        Value::Null
    );
    let seen: Value = serde_json::from_slice(&std::fs::read(&seen_file).unwrap()).unwrap();
    assert_eq!(seen, json!({"prj_main/live": "rel_1"}));
    // Updated to a release with notes: shown until marked seen.
    install_release(&game, "rel_2");
    let got = ipc(&w, "unseen_release_notes", json!({})).unwrap();
    assert_eq!(got["releaseId"], "rel_2");
    assert_eq!(got["markdown"], "## Two");
    assert_eq!(
        ipc(&w, "unseen_release_notes", json!({})).unwrap()["releaseId"],
        "rel_2"
    );
    let err = ipc(&w, "mark_release_notes_seen", json!({"releaseId": "../x"})).unwrap_err();
    assert_eq!(err["kind"], "Invalid", "{err}");
    ipc(&w, "mark_release_notes_seen", json!({"releaseId": "rel_2"})).unwrap();
    assert_eq!(
        ipc(&w, "unseen_release_notes", json!({})).unwrap(),
        Value::Null
    );
    // Updated to a release without notes: no notice, and it stays unrecorded.
    install_release(&game, "rel_3");
    assert_eq!(
        ipc(&w, "unseen_release_notes", json!({})).unwrap(),
        Value::Null
    );
    let seen: Value = serde_json::from_slice(&std::fs::read(&seen_file).unwrap()).unwrap();
    assert_eq!(seen, json!({"prj_main/live": "rel_2"}));
}

/// A one-request-per-connection HTTP server on 127.0.0.1: `routes` maps a path to its body, any
/// other path is 404. Returns the base URL.
fn serve_paths(routes: Vec<(&'static str, Vec<u8>)>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            let (status, body) = match routes.iter().find(|(p, _)| *p == path) {
                Some((_, b)) => ("200 OK", b.clone()),
                None => ("404 Not Found", Vec::new()),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}")
}

/// Two games, each with its own launch option (the exit code) and its own project.
fn two_games(dir_a: &Path, dir_b: &Path, cdn: &str) -> BakedConfig {
    let template = if cfg!(windows) {
        json!(["/c", "exit", "{value}"])
    } else {
        json!(["-c", "exit {value}"])
    };
    let code = |default: &str| {
        json!([{
            "id": "code", "label": "Exit code", "kind": "text",
            "argTemplate": template, "pattern": "[0-9]{1,3}", "maxLength": 3, "default": default
        }])
    };
    BakedConfig::parse(
        &json!({
            "template": { "id": "realms", "version": "1.0.0" },
            "values": { "serverName": "Test" },
            "system": {
                "cdn": cdn,
                "games": [
                    { "id": "main", "project": "prj_main", "publicKey": pubkey(), "channel": "live",
                      "exe": EXE, "installDir": dir_a.to_str().unwrap() },
                    { "id": "two", "project": "prj_two", "publicKey": pubkey(), "channel": "live",
                      "exe": EXE, "installDir": dir_b.to_str().unwrap() }
                ],
                "launcher": { "project": "prj_l", "channel": "live" }
            },
            "gameLaunchOptions": { "main": code("5"), "two": code("6") }
        })
        .to_string(),
    )
    .unwrap()
}

#[test]
fn several_games_have_their_own_launch_options_and_content() {
    let t = tempfile::tempdir().unwrap();
    let (dir_a, dir_b) = (t.path().join("a"), t.path().join("b"));
    install_shell(&dir_a);
    install_shell(&dir_b);
    let news = |title: &str| {
        json!({"version": 1, "updatedAt": "u", "posts": [{"id": "p1", "title": title, "date": "2026-12-01T00:00:00Z"}]})
            .to_string()
            .into_bytes()
    };
    let welcome = |md: &str| {
        json!({"version": 1, "updatedAt": "u", "markdown": md})
            .to_string()
            .into_bytes()
    };
    let cdn = serve_paths(vec![
        ("/p/prj_main/news.json", news("Main news")),
        ("/p/prj_two/news.json", news("Two news")),
        ("/p/prj_two/welcome.json", welcome("Hi from two")),
        ("/p/prj_l/welcome.json", welcome("Launcher welcome")),
    ]);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let identifier = format!("gg.ludix.test.games{}x{nanos}", std::process::id());
    let app1 = app(&identifier, two_games(&dir_a, &dir_b, &cdn));
    let _data = AppData(test_data(&app1.config().identifier));
    let codes = exit_codes(&app1);
    let w = tauri::WebviewWindowBuilder::new(&app1, "main", Default::default())
        .data_directory(test_data(&app1.config().identifier).join("webview"))
        .build()
        .unwrap();

    let cfg = ipc(&w, "config", json!({})).unwrap();
    assert_eq!(cfg["gameLaunchOptions"]["two"][0]["default"], "6");
    assert_eq!(cfg["launchOptions"], json!([]));

    // Each game's own default.
    ipc(&w, "play", json!({ "gameId": "two" })).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 0), 6);
    while app1.ludix().status("two", None).unwrap() != tauri_plugin_ludix::game::GameState::Idle {
        std::thread::sleep(Duration::from_millis(5));
    }
    ipc(&w, "play", json!({})).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 1), 5);

    // Choices per game, checked against that game's options.
    let autostart = ipc(&w, "prefs", json!({})).unwrap()["autostart"].clone();
    let saved = ipc(
        &w,
        "set_prefs",
        json!({ "prefs": { "gameChoices": { "two": { "code": "8" } }, "autostart": autostart } }),
    )
    .unwrap();
    assert_eq!(saved["gameChoices"], json!({ "two": { "code": "8" } }));
    for bad in [
        json!({ "gameChoices": { "ghost": { "code": "8" } } }),
        json!({ "gameChoices": { "two": { "code": "x" } } }),
        json!({ "gameChoices": { "two": { "nope": true } } }),
    ] {
        let mut p = bad.clone();
        p["autostart"] = autostart.clone();
        let err = ipc(&w, "set_prefs", json!({ "prefs": p })).unwrap_err();
        assert_eq!(err["kind"], "Invalid", "{bad}");
    }
    ipc(&w, "play", json!({ "gameId": "two" })).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 2), 8);
    while app1.ludix().status("two", None).unwrap() != tauri_plugin_ludix::game::GameState::Idle {
        std::thread::sleep(Duration::from_millis(5));
    }
    ipc(&w, "play", json!({ "gameId": "main" })).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 3), 5);

    // News and welcome: the launcher's project without a game id, the game's with one.
    assert_eq!(
        ipc(&w, "news", json!({})).unwrap_err()["kind"],
        "NotConfigured"
    );
    assert_eq!(
        ipc(&w, "news", json!({ "gameId": "main" })).unwrap()["posts"][0]["title"],
        "Main news"
    );
    assert_eq!(
        ipc(&w, "news", json!({ "gameId": "two" })).unwrap()["posts"][0]["title"],
        "Two news"
    );
    assert_eq!(
        ipc(&w, "news", json!({ "gameId": "ghost" })).unwrap_err()["kind"],
        "NotConfigured"
    );
    assert_eq!(
        ipc(&w, "welcome", json!({})).unwrap()["markdown"],
        "Launcher welcome"
    );
    assert_eq!(
        ipc(&w, "welcome", json!({ "gameId": "two" })).unwrap()["markdown"],
        "Hi from two"
    );
    assert_eq!(
        ipc(&w, "welcome", json!({ "gameId": "main" })).unwrap_err()["kind"],
        "NotConfigured"
    );
}

/// One game whose fixed args take the exit code from a text setting ({code}); the setting and a
/// checkbox also write to files in the install dir.
fn targets_baked(install_dir: &Path, code_file: &str) -> BakedConfig {
    let fixed = if cfg!(windows) {
        json!(["/c", "exit", "{code}"])
    } else {
        json!(["-c", "exit {code}"])
    };
    BakedConfig::parse(
        &json!({
            "template": { "id": "hero", "version": "1.0.0" },
            "values": { "serverName": "Test" },
            "system": {
                "cdn": "https://cdn.invalid",
                "games": [{
                    "id": "main", "project": "prj_main", "publicKey": pubkey(),
                    "channel": "live", "exe": EXE, "args": fixed,
                    "installDir": install_dir.to_str().unwrap()
                }],
                "launcher": { "project": "prj_l", "channel": "live" }
            },
            "launchOptions": [
                { "id": "code", "label": "Exit code", "kind": "text", "argTemplate": [],
                  "pattern": "[0-9]{1,3}", "maxLength": 3, "default": "7",
                  "target": { "kind": "ini", "file": code_file, "section": "Game", "key": "Code" } },
                { "id": "windowed", "label": "Windowed", "kind": "checkbox", "argsOn": [], "default": true,
                  "valueOn": "yes", "valueOff": "no",
                  "target": { "kind": "json", "file": "settings.json", "pointer": "/video/windowed" } }
            ]
        })
        .to_string(),
    )
    .unwrap()
}

fn unique(tag: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("gg.ludix.test.{tag}{}x{nanos}", std::process::id())
}

#[test]
fn play_fills_args_and_writes_targets() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("g");
    install_shell(&dir);
    std::fs::create_dir_all(dir.join("cfg")).unwrap();
    std::fs::write(dir.join("cfg/game.ini"), "; keep\r\n[Game]\r\nCode=1\r\n").unwrap();
    let app1 = app(&unique("targets"), targets_baked(&dir, "cfg/game.ini"));
    let _data = AppData(test_data(&app1.config().identifier));
    let codes = exit_codes(&app1);
    let w = tauri::WebviewWindowBuilder::new(&app1, "main", Default::default())
        .data_directory(test_data(&app1.config().identifier).join("webview"))
        .build()
        .unwrap();

    // Page script sees the options but not where they are written.
    let cfg = ipc(&w, "config", json!({})).unwrap();
    assert_eq!(cfg["launchOptions"][0].get("target"), None);

    ipc(&w, "play", json!({})).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 0), 7);
    assert_eq!(
        std::fs::read_to_string(dir.join("cfg/game.ini")).unwrap(),
        "; keep\r\n[Game]\r\nCode=7\r\n"
    );
    let s: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(s, json!({ "video": { "windowed": "yes" } }));

    let autostart = ipc(&w, "prefs", json!({})).unwrap()["autostart"].clone();
    ipc(
        &w,
        "set_prefs",
        json!({ "prefs": { "gameChoices": { "main": { "code": "42", "windowed": false } }, "autostart": autostart } }),
    )
    .unwrap();
    ipc(&w, "play", json!({})).unwrap();
    assert_eq!(wait_for_exit(&app1, &codes, 1), 42);
    assert!(std::fs::read_to_string(dir.join("cfg/game.ini"))
        .unwrap()
        .contains("Code=42"));
    let s: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(s["video"]["windowed"], "no");
}

#[test]
fn play_with_a_failing_target_does_not_launch() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("g");
    install_shell(&dir);
    // The INI target's path is a folder: the write fails, so the game must not start.
    std::fs::create_dir_all(dir.join("cfg/game.ini")).unwrap();
    let app1 = app(&unique("targetfail"), targets_baked(&dir, "cfg/game.ini"));
    let _data = AppData(test_data(&app1.config().identifier));
    let codes = exit_codes(&app1);
    let w = tauri::WebviewWindowBuilder::new(&app1, "main", Default::default())
        .data_directory(test_data(&app1.config().identifier).join("webview"))
        .build()
        .unwrap();
    let err = ipc(&w, "play", json!({})).unwrap_err();
    assert_eq!(err["kind"], "Invalid", "{err}");
    assert!(
        err["message"].as_str().unwrap().contains("Exit code"),
        "{err}"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(codes.lock().unwrap().is_empty());
    assert_eq!(
        app1.ludix().status("main", None).unwrap(),
        tauri_plugin_ludix::game::GameState::Idle
    );
}

#[test]
fn play_that_launch_refuses_writes_nothing() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("g");
    // The install folder exists but the exe doesn't: launch refuses, so no setting is written.
    std::fs::create_dir_all(&dir).unwrap();
    let app1 = app(
        &unique("targetrefused"),
        targets_baked(&dir, "cfg/game.ini"),
    );
    let _data = AppData(test_data(&app1.config().identifier));
    let w = tauri::WebviewWindowBuilder::new(&app1, "main", Default::default())
        .data_directory(test_data(&app1.config().identifier).join("webview"))
        .build()
        .unwrap();
    ipc(&w, "play", json!({})).unwrap_err();
    assert!(!dir.join("cfg").exists());
    assert!(!dir.join("settings.json").exists());
}
