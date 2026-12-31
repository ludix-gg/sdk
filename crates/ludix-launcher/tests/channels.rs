//! Private channels on a mock app against a fake `/play/v1`: the channel commands, the unlock URI,
//! `--channel`/`--game`, access checks (on start, on `access_status` and before each update or
//! check of a private channel), losing access and offline use.

mod common;

use common::{fake_api, Req};
use ludix_launcher::access::{AccessStore, ChannelAccess, KnownAccess, StoredCredential};
use ludix_launcher::channels;
use ludix_launcher::spec::BakedConfig;
use ludix_launcher::{CoreOptions, PluginConfig};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{App, Listener, Manager};
use tauri_plugin_ludix::ludix_core::state::{FileRecord, LocalState, STATE_DIR};
use tauri_plugin_ludix::LudixExt;
use url::Url;

const COMMANDS: &[&str] = &[
    "prefs",
    "set_prefs",
    "play",
    "access_status",
    "forget_access",
    "set_channel",
    "channel_install_info",
    "set_channel_dir",
    "remove_channel",
    "create_channel_shortcut",
    "take_channel_notices",
    "set_ui_language",
];

const LAUNCHER: &str = "prj_launcher";
const SCHEME: &str = "ludix-prj-launcher";
const TICKET: &str = "TICKET_0123456789abcdef";
const OUR_FAULT: &str = "Something went wrong on our side. Try again.";

// ---------------------------------------------------------------------------------------------
// Fake server
// ---------------------------------------------------------------------------------------------

/// How the fake answers `/access`.
#[derive(Debug, Clone, PartialEq)]
enum Access {
    /// `{ok: true}` with these channels.
    Granted(Vec<(&'static str, &'static str)>),
    /// `{ok: false, code}`.
    Denied(&'static str),
    /// 503 for every request.
    Down,
}

struct Server {
    api: Url,
    mode: Arc<Mutex<Access>>,
    /// `/redeem`'s answer: `(status, body)`.
    redeem: Arc<Mutex<(u16, String)>>,
    seen: Arc<Mutex<Vec<Req>>>,
    /// `private` per channel name in `/access` answers; a channel not listed gets no `private`
    /// field (an older server).
    privacy: Arc<Mutex<BTreeMap<&'static str, bool>>>,
    /// Runs once when the next `/access` arrives, before it is answered.
    on_access: Hook,
}

type Hook = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

impl Server {
    fn start() -> Server {
        let mode = Arc::new(Mutex::new(Access::Granted(vec![("beta", "Beta")])));
        let redeem = Arc::new(Mutex::new((200, String::new())));
        let on_access: Hook = Default::default();
        let privacy: Arc<Mutex<BTreeMap<&'static str, bool>>> = Default::default();
        let (m, r, hook, pv) = (
            mode.clone(),
            redeem.clone(),
            on_access.clone(),
            privacy.clone(),
        );
        let (api, seen) = fake_api(move |req| {
            let mode = m.lock().unwrap().clone();
            if mode == Access::Down {
                return (503, String::new());
            }
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/play/v1/redeem") => r.lock().unwrap().clone(),
                ("POST", "/play/v1/access") => {
                    if let Some(run) = hook.lock().unwrap().take() {
                        run();
                    }
                    let n = req.body["credentials"].as_array().map_or(0, Vec::len);
                    let one = match &mode {
                        Access::Granted(chs) => json!({
                            "ok": true, "project": "prj_main",
                            "channels": chs.iter().map(|(n, l)| {
                                let mut c = json!({"name": n, "label": l});
                                if let Some(p) = pv.lock().unwrap().get(n) {
                                    c["private"] = json!(p);
                                }
                                c
                            }).collect::<Vec<_>>(),
                            "access_ends_at": null
                        }),
                        Access::Denied(code) => json!({ "ok": false, "code": code }),
                        Access::Down => unreachable!(),
                    };
                    (200, json!({ "results": vec![one; n] }).to_string())
                }
                ("DELETE", "/play/v1/device") => (204, String::new()),
                _ => match &mode {
                    Access::Denied(code) => (401, json!({ "code": code }).to_string()),
                    _ => (
                        404,
                        json!({ "code": "not_found", "message": "" }).to_string(),
                    ),
                },
            }
        });
        Server {
            api,
            mode,
            redeem,
            seen,
            on_access,
            privacy,
        }
    }

    /// From now on `/access` lists `channel` with `private`.
    fn set_private(&self, channel: &'static str, private: bool) {
        self.privacy.lock().unwrap().insert(channel, private);
    }

    fn set(&self, mode: Access) {
        *self.mode.lock().unwrap() = mode;
    }

    fn requests(&self) -> Vec<Req> {
        self.seen.lock().unwrap().clone()
    }
}

// ---------------------------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------------------------

fn pubkey() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut b = [0x66u8; 32];
    b[0] = 0x58;
    STANDARD.encode(b)
}

fn baked_with(live: &Path, api: Option<&Url>, games: usize) -> BakedConfig {
    let mut list = vec![json!({
        "id": "main", "project": "prj_main", "publicKey": pubkey(),
        "channel": "live", "exe": "game.exe", "installDir": live.to_str().unwrap()
    })];
    if games > 1 {
        list.push(json!({
            "id": "second", "project": "prj_second", "publicKey": pubkey(),
            "channel": "live", "exe": "game.exe",
            "installDir": live.with_file_name("Second").to_str().unwrap()
        }));
    }
    let mut system = json!({
        "cdn": "https://cdn.invalid",
        "games": list,
        "launcher": { "project": LAUNCHER, "channel": "live" }
    });
    if let Some(api) = api {
        system["api"] = json!(api.as_str());
    }
    let values = if games > 1 {
        json!({
            "serverName": "Northgate Games",
            "games": { "main": { "name": "Aurora Online" }, "second": { "name": "Vega Rift" } }
        })
    } else {
        json!({ "serverName": "Aurora Online" })
    };
    BakedConfig::parse(&json!({ "values": values, "system": system }).to_string()).unwrap()
}

struct Fixture {
    app: App<MockRuntime>,
    /// The app-data folder (`prefs.json`, `access.bin`): a temporary folder, never `%APPDATA%`.
    data: tempfile::TempDir,
    _tmp: tempfile::TempDir,
    live: PathBuf,
    events: Arc<Mutex<Vec<(String, Value)>>>,
    /// What the player was asked before an invite link was redeemed, and their answer (`true`: join).
    asked: Arc<Mutex<Vec<channels::InviteQuestion>>>,
    join: Arc<AtomicBool>,
    /// While set, the question stays open (the stub waits), as a player who hasn't answered yet.
    hold: Arc<AtomicBool>,
    /// How many questions the stub has answered (returned from).
    answered: Arc<AtomicUsize>,
}

/// What a [`Fixture`] starts with; a restart keeps the folders.
struct Start<'a> {
    tag: &'a str,
    api: Option<&'a Url>,
    args: &'a [&'a str],
    games: usize,
    cdn: Option<&'a Url>,
}

impl Fixture {
    fn new(tag: &str, api: Option<&Url>, args: &[&str]) -> Fixture {
        Fixture::with_games(tag, api, args, 1)
    }

    fn with_games(tag: &str, api: Option<&Url>, args: &[&str], games: usize) -> Fixture {
        let start = Start {
            tag,
            api,
            args,
            games,
            cdn: None,
        };
        Fixture::start(
            &start,
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        )
    }

    /// Quit and start again on the same app-data and game folders.
    fn restart(self, start: &Start) -> Fixture {
        let Fixture {
            app, data, _tmp, ..
        } = self;
        drop(app);
        Fixture::start(start, data, _tmp)
    }

    fn start(s: &Start, data: tempfile::TempDir, tmp: tempfile::TempDir) -> Fixture {
        let live = dunce::canonicalize(tmp.path())
            .unwrap()
            .join("Aurora Online");
        std::fs::create_dir_all(&live).unwrap();
        let mut baked = baked_with(&live, s.api, s.games);
        if let Some(cdn) = s.cdn {
            let mut v = serde_json::to_value(&baked).unwrap();
            v["system"]["cdn"] = json!(cdn.as_str());
            baked = BakedConfig::parse(&v.to_string()).unwrap();
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let mut ctx = mock_context(noop_assets());
        ctx.config_mut().identifier =
            format!("gg.ludix.test.ch{}{}x{nanos}", s.tag, std::process::id());
        for c in COMMANDS {
            ctx.runtime_authority_mut().__allow_command(
                format!("plugin:ludix-launcher|{c}"),
                tauri::utils::acl::ExecutionContext::Local,
            );
        }
        let events: Arc<Mutex<Vec<(String, Value)>>> = Default::default();
        let asked: Arc<Mutex<Vec<channels::InviteQuestion>>> = Default::default();
        let join = Arc::new(AtomicBool::new(true));
        let hold = Arc::new(AtomicBool::new(false));
        let answered = Arc::new(AtomicUsize::new(0));
        let (asked2, join2, hold2, answered2) =
            (asked.clone(), join.clone(), hold.clone(), answered.clone());
        let confirm = channels::InviteConfirm(Arc::new(move |q: &channels::InviteQuestion| {
            asked2.lock().unwrap().push(q.clone());
            while hold2.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let join = join2.load(Ordering::SeqCst);
            answered2.fetch_add(1, Ordering::SeqCst);
            join
        }));
        let app = mock_builder()
            .plugin(tauri_plugin_ludix::init_with_config(baked.plugin_config()))
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                None,
            ))
            .plugin(ludix_launcher::init_with_options(
                baked,
                CoreOptions {
                    args: s.args.iter().map(|s| s.to_string()).collect(),
                    data_dir: Some(data.path().to_path_buf()),
                    confirm_invite: Some(confirm),
                },
            ))
            .build(ctx)
            .unwrap();
        for name in [
            channels::UNLOCKED_EVENT,
            channels::UNLOCK_FAILED_EVENT,
            channels::ACCESS_ENDED_EVENT,
            channels::CHANNEL_LOCKED_EVENT,
            channels::CHANNEL_SELECTED_EVENT,
        ] {
            let ev = events.clone();
            app.listen_any(name, move |e| {
                let v: Value = serde_json::from_str(e.payload()).unwrap();
                ev.lock().unwrap().push((name.to_string(), v));
            });
        }
        let f = Fixture {
            app,
            data,
            _tmp: tmp,
            live,
            events,
            asked,
            join,
            hold,
            answered,
        };
        f.wait_startup();
        f
    }

    /// Waits for the start-up access check (and any unlock URI) to finish. Until then it can
    /// record the server's answer over what a test stores, or land after the test switched the
    /// fake's answer, so every fixture waits before a test changes anything.
    fn wait_startup(&self) {
        let start = Instant::now();
        while !channels::startup_finished(self.app.handle()) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "start-up access check never finished"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What the kit does on mount: from now on channel events are emitted.
    fn page_ready(&self) {
        self.ipc("take_channel_notices", json!({})).unwrap();
    }

    /// A notice of `kind`, whether it was kept for the page or emitted as `event`.
    fn wait_notice(&self, kind: &str, event: &str) -> Value {
        let start = Instant::now();
        loop {
            let kept = self.ipc("take_channel_notices", json!({})).unwrap();
            if let Some(n) = kept.as_array().unwrap().iter().find(|n| n["type"] == kind) {
                return n.clone();
            }
            if let Some(mut v) = self.events_named(event).pop() {
                v["type"] = json!(kind);
                return v;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no {kind} notice"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn window(&self) -> tauri::WebviewWindow<MockRuntime> {
        match self.app.get_webview_window("main") {
            Some(w) => w,
            None => tauri::WebviewWindowBuilder::new(&self.app, "main", Default::default())
                .data_directory(self.data.path().join("webview"))
                .build()
                .unwrap(),
        }
    }

    fn ipc(&self, cmd: &str, body: Value) -> Result<Value, Value> {
        tauri::test::get_ipc_response(
            &self.window(),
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

    fn store(&self) -> AccessStore {
        AccessStore::new(self.data.path().to_path_buf())
    }

    /// Stores invite `inv_1` opening `beta` ("Beta") of prj_main, as a redeem would.
    fn seed_beta(&self) {
        let store = self.store();
        store
            .upsert(StoredCredential {
                invite_id: "inv_1".into(),
                project: "prj_main".into(),
                credential: "ldd_one".into(),
            })
            .unwrap();
        store
            .set_known(
                "inv_1",
                KnownAccess {
                    project: "prj_main".into(),
                    channels: vec![ChannelAccess {
                        name: "beta".into(),
                        label: "Beta".into(),
                        private: true,
                        launch_values: Default::default(),
                    }],
                    access_ends_at: None,
                    game: None,
                },
            )
            .unwrap();
    }

    fn status(&self) -> Value {
        self.ipc("access_status", json!({})).unwrap()
    }

    fn game_status(&self, game: &str) -> Value {
        self.status()
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["game"] == game)
            .cloned()
            .unwrap_or_else(|| panic!("no {game} in access_status"))
    }

    fn events_named(&self, name: &str) -> Vec<Value> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    fn wait_event(&self, name: &str) -> Value {
        let start = Instant::now();
        loop {
            if let Some(v) = self.events_named(name).pop() {
                return v;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no {name} event");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Sends the invite link `uri` until the player has been asked `n` times in all, then answers (with `join`).
    /// Right after an answer the previous link can still be finishing, and a link that comes meanwhile is ignored on
    /// purpose, so one send can be lost on a slow machine: it is sent again until asked. The question stays open
    /// until then, so a send still on its way is ignored too and the player is asked exactly once more.
    fn send_until_asked(&self, uri: &str, n: usize) {
        let start = Instant::now();
        // Every earlier question answered first (`hold` may have been cleared just now), then this one held open.
        while self.answered.load(Ordering::SeqCst) < n - 1 {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "the earlier question was never answered"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        self.hold.store(true, Ordering::SeqCst);
        'send: loop {
            channels::handle_args(self.app.handle(), args(&["launcher.exe", uri]));
            let sent = Instant::now();
            while sent.elapsed() < Duration::from_secs(1) {
                if self.asked.lock().unwrap().len() >= n {
                    break 'send;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(start.elapsed() < Duration::from_secs(20), "never asked");
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(self.asked.lock().unwrap().len(), n, "asked once more");
        self.hold.store(false, Ordering::SeqCst);
    }

    fn beta_dir(&self) -> PathBuf {
        self.live.with_file_name("Aurora Online (Beta)")
    }
}

/// The channel names `access_status` lists for a game, with `unlocked`.
fn channel_names(game: &Value) -> Vec<(String, bool)> {
    game["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_string(),
                c["unlocked"].as_bool().unwrap(),
            )
        })
        .collect()
}

/// Writes `files` (path, bytes) into `dir` and a `.ludix/state.json` listing them as managed.
fn install(dir: &Path, files: &[(&str, &[u8])]) {
    let mut state = LocalState {
        release_id: Some("rel_1".into()),
        ..LocalState::default()
    };
    for (rel, bytes) in files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        state.files.insert(
            rel.to_string(),
            FileRecord {
                size: bytes.len() as u64,
                mtime_ns: 0,
                sha256: "0".repeat(64),
                policy: Default::default(),
                exec: false,
            },
        );
    }
    state.save(dir).unwrap();
}

fn selected(f: &Fixture) -> String {
    f.game_status("main")["selected"]
        .as_str()
        .unwrap()
        .to_string()
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[test]
fn access_status_lists_live_and_unlocked_channels() {
    let server = Server::start();
    let f = Fixture::new("st", Some(&server.api), &[]);
    // Nothing stored: only live, and no request is made.
    let g = f.game_status("main");
    assert_eq!(channel_names(&g), [("live".to_string(), true)]);
    assert_eq!(g["selected"], "live");
    assert_eq!(g["channels"][0]["default"], true);
    f.seed_beta();
    let g = f.game_status("main");
    assert_eq!(
        channel_names(&g),
        [("live".to_string(), true), ("beta".to_string(), true)]
    );
    assert_eq!(g["channels"][1]["label"], "Beta");
    assert_eq!(g["channels"][1]["installed"], false);
    assert_eq!(g["offline"], false);
    // A fresh /access call with the credential and its device hash.
    let access: Vec<Req> = server
        .requests()
        .into_iter()
        .filter(|r| r.path == "/play/v1/access")
        .collect();
    let sent = &access.last().unwrap().body["credentials"][0];
    assert_eq!(sent["credential"], "ldd_one");
    assert_eq!(
        sent["device"],
        ludix_launcher::access::device_hash("prj_main").unwrap()
    );
    // Beta's folder is the sibling named after the label, remembered in channelDirs.
    let info = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap();
    assert_eq!(
        PathBuf::from(info["dir"].as_str().unwrap()),
        f.beta_dir(),
        "{info}"
    );
    assert_eq!(info["needsChoice"], false);
    assert_eq!(info["installed"], false);
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert_eq!(
        PathBuf::from(prefs["channelDirs"]["main"]["beta"].as_str().unwrap()),
        f.beta_dir()
    );
    assert!(prefs["installDirs"].get("main").is_none(), "{prefs}");
}

#[test]
fn access_ended_removes_credential_and_selects_live() {
    let server = Server::start();
    let f = Fixture::new("end", Some(&server.api), &[]);
    f.page_ready();
    f.seed_beta();
    f.ipc("set_channel", json!({"gameId": "main", "channel": "beta"}))
        .unwrap();
    assert_eq!(selected(&f), "beta");
    install(
        &f.beta_dir(),
        &[("data/a.bin", b"12345"), ("b.bin", b"678")],
    );
    install(&f.live, &[("live.bin", b"live")]);

    server.set(Access::Denied("revoked"));
    let g = f.game_status("main");
    assert_eq!(g["selected"], "live");
    // Beta stays listed while its files are there, without access.
    assert_eq!(
        channel_names(&g),
        [("live".to_string(), true), ("beta".to_string(), false)]
    );
    assert!(f.store().load().unwrap().is_empty(), "credential removed");
    assert!(f.store().known().is_empty());
    let ended = f.wait_event(channels::ACCESS_ENDED_EVENT);
    assert_eq!(
        ended,
        json!({"game": "main", "channel": "beta", "label": "Beta", "installedBytes": 8})
    );
    // Files stay until the player removes them.
    assert!(f.beta_dir().join("data/a.bin").is_file());
    assert!(f.live.join("live.bin").is_file());
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert!(prefs["selectedChannels"].get("main").is_none(), "{prefs}");

    // No Play, no update and no selecting Beta any more.
    let err = f
        .ipc("play", json!({"gameId": "main", "channel": "beta"}))
        .unwrap_err();
    assert_eq!(err["kind"], "AccessEnded", "{err}");
    assert_eq!(err["message"], "Your Beta access has ended.");
    let err =
        tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta"))).unwrap_err();
    assert_eq!(
        err.kind,
        tauri_plugin_ludix::error::ErrorKind::AccessEnded,
        "{err}"
    );
    let err = f
        .ipc("set_channel", json!({"gameId": "main", "channel": "beta"}))
        .unwrap_err();
    assert_eq!(
        err["message"],
        "Beta isn't unlocked on this computer. Use the invite link from your email."
    );
    // Only one event for one loss.
    f.status();
    assert_eq!(f.events_named(channels::ACCESS_ENDED_EVENT).len(), 1);
}

#[test]
fn offline_uses_last_known_access() {
    let server = Server::start();
    let f = Fixture::new("off", Some(&server.api), &[]);
    f.seed_beta();
    server.set(Access::Down);
    let g = f.game_status("main");
    assert_eq!(
        channel_names(&g),
        [("live".to_string(), true), ("beta".to_string(), true)]
    );
    assert_eq!(g["offline"], true);
    assert_eq!(f.store().load().unwrap().len(), 1, "credential kept");
    f.ipc("set_channel", json!({"gameId": "main", "channel": "beta"}))
        .unwrap();
    assert_eq!(selected(&f), "beta");
    assert!(f.events_named(channels::ACCESS_ENDED_EVENT).is_empty());

    // An unreachable API is offline too.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_api = Url::parse(&format!("http://{}/", dead.local_addr().unwrap())).unwrap();
    drop(dead);
    let f2 = Fixture::new("off2", Some(&dead_api), &[]);
    f2.seed_beta();
    let g = f2.game_status("main");
    assert_eq!(g["offline"], true);
    assert_eq!(g["channels"][1]["unlocked"], true);
}

#[test]
fn locked_channel_arg_opens_live_with_notice() {
    let server = Server::start();
    let f = Fixture::new("arg", Some(&server.api), &["--channel", "beta"]);
    let notices = f.ipc("take_channel_notices", json!({})).unwrap();
    assert_eq!(
        notices,
        json!([{
            "type": "channel-locked", "game": "main", "channel": "beta",
            "message": "Beta isn't unlocked on this computer. Use the invite link from your email."
        }])
    );
    // Taken once.
    assert_eq!(f.ipc("take_channel_notices", json!({})).unwrap(), json!([]));
    assert_eq!(selected(&f), "live");

    // Once Beta is unlocked, `--channel beta` (a desktop shortcut, or a second start) selects it.
    f.seed_beta();
    channels::handle_args(f.app.handle(), args(&["launcher.exe", "--channel", "beta"]));
    assert_eq!(selected(&f), "beta");
    // The live name selects live; `--game` names the game.
    channels::handle_args(
        f.app.handle(),
        args(&["launcher.exe", "--game=main", "--channel=live"]),
    );
    assert_eq!(selected(&f), "live");
    // After the page has asked once, notices go out as events.
    channels::handle_args(
        f.app.handle(),
        args(&["launcher.exe", "--channel", "gamma"]),
    );
    let ev = f.wait_event(channels::CHANNEL_LOCKED_EVENT);
    assert_eq!(
        ev["message"],
        "Gamma isn't unlocked on this computer. Use the invite link from your email."
    );
    assert_eq!(selected(&f), "live");
    // An unknown game or a bad name changes nothing.
    channels::handle_args(
        f.app.handle(),
        args(&["x", "--game", "nope", "--channel", "beta"]),
    );
    channels::handle_args(f.app.handle(), args(&["x", "--channel", "../Beta"]));
    assert_eq!(selected(&f), "live");
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[test]
fn unlock_uri_redeems_selects_and_emits() {
    let server = Server::start();
    *server.redeem.lock().unwrap() = (
        200,
        json!({
            "credential": "ldd_new", "invite_id": "inv_9", "project": "prj_main",
            "channels": [{"name": "beta", "label": "Closed Beta"}], "access_ends_at": null
        })
        .to_string(),
    );
    let uri = format!("{SCHEME}://unlock?t={TICKET}&game=prj_main&channel=beta");
    let f = Fixture::with_games("uri", Some(&server.api), &[&uri], 2);
    // The page starts listening while (or after) the link is redeemed: the event is kept for
    // it or sent, never lost.
    let ev = f.wait_notice("unlocked", channels::UNLOCKED_EVENT);
    assert_eq!(
        ev,
        json!({"type": "unlocked", "game": "main", "channel": "beta", "label": "Closed Beta"})
    );
    assert_eq!(selected(&f), "beta");
    let stored = f.store().load().unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].invite_id, "inv_9");
    // One device hash per game project the launcher serves, and the computer's name.
    let redeem = server
        .requests()
        .into_iter()
        .find(|r| r.path == "/play/v1/redeem")
        .unwrap();
    assert_eq!(redeem.body["launcher"], LAUNCHER);
    assert_eq!(redeem.body["ticket"], TICKET);
    let hashes = redeem.body["device"]["hashes"].as_object().unwrap();
    assert_eq!(
        hashes.keys().collect::<Vec<_>>(),
        ["prj_main", "prj_second"]
    );
    // The folder uses the label.
    let info = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap();
    assert_eq!(
        PathBuf::from(info["dir"].as_str().unwrap()),
        f.live.with_file_name("Aurora Online (Closed Beta)")
    );
}

#[test]
fn an_invite_link_asks_the_player_first_and_a_no_sends_nothing() {
    let server = Server::start();
    *server.redeem.lock().unwrap() = (
        200,
        json!({
            "credential": "ldd_new", "invite_id": "inv_9", "project": "prj_main",
            "channels": [{"name": "beta", "label": "Closed Beta"}], "access_ends_at": null
        })
        .to_string(),
    );
    let f = Fixture::new("ask", Some(&server.api), &[]);
    f.page_ready();
    f.join.store(false, Ordering::SeqCst);
    let uri = format!("{SCHEME}://unlock?t={TICKET}&game=prj_main&channel=beta");
    channels::handle_args(f.app.handle(), args(&["launcher.exe", &uri]));
    let start = Instant::now();
    while f.asked.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    let q = f.asked.lock().unwrap()[0].clone();
    assert_eq!(q.title, "Join the Beta channel of Aurora Online?");
    assert!(
        q.message
            .contains("computer's name will be shared with the Aurora Online team"),
        "{}",
        q.message
    );
    // Declined: no request, nothing stored, nothing selected, no notice.
    assert!(server
        .requests()
        .iter()
        .all(|r| r.path != "/play/v1/redeem"));
    assert!(f.store().load().unwrap().is_empty());
    assert_eq!(selected(&f), "live");
    assert!(f.events_named(channels::UNLOCKED_EVENT).is_empty());
    assert!(f.events_named(channels::UNLOCK_FAILED_EVENT).is_empty());

    // Accepted: redeemed.
    f.join.store(true, Ordering::SeqCst);
    f.send_until_asked(&uri, 2);
    f.wait_event(channels::UNLOCKED_EVENT);
    assert_eq!(f.asked.lock().unwrap().len(), 2);
    assert_eq!(selected(&f), "beta");

    // A link that isn't a valid invite fails without asking.
    let bad = format!("{SCHEME}://unlock?t={TICKET}&run=calc");
    channels::handle_args(f.app.handle(), args(&["launcher.exe", &bad]));
    f.wait_event(channels::UNLOCK_FAILED_EVENT);
    assert_eq!(f.asked.lock().unwrap().len(), 2);
}

#[test]
fn the_invite_question_names_the_channel_or_says_private() {
    let q = channels::invite_question("en", "Aurora Online", None);
    assert_eq!(q.title, "Join a private channel of Aurora Online?");
    assert_eq!((q.join.as_str(), q.cancel.as_str()), ("Join", "Cancel"));
    let q = channels::invite_question("en", "Aurora Online", Some("closed-beta"));
    assert_eq!(q.title, "Join the Closed-beta channel of Aurora Online?");
    // A long or odd name stays one short line: cut with "…", control characters dropped.
    let q = channels::invite_question(
        "en",
        "Aurora Online",
        Some("an\nextremely-long-channel-name-for-testing"),
    );
    assert_eq!(
        q.title,
        "Join the Anextremely-long-channe… channel of Aurora Online?"
    );
    // A name holding a placeholder stays as it is.
    assert_eq!(
        channels::invite_question("en", "{channel} Game", Some("{game}")).title,
        "Join the {game} channel of {channel} Game?"
    );
    // An unknown language: English.
    assert_eq!(
        channels::invite_question("fr", "A", None).title,
        "Join a private channel of A?"
    );
}

#[test]
fn the_invite_question_in_every_launcher_language() {
    let q = channels::invite_question("es", "Aurora", Some("beta"));
    assert_eq!(q.title, "¿Unirte al canal Beta de Aurora?");
    assert_eq!((q.join.as_str(), q.cancel.as_str()), ("Unirse", "Cancelar"));
    let q = channels::invite_question("pt-BR", "Aurora", None);
    assert_eq!(q.title, "Entrar em um canal privado de Aurora?");
    assert!(q.message.contains("equipe de Aurora"), "{}", q.message);
    // Hebrew: each line is a right-to-left embedding, and the names keep their own direction, so the native dialog
    // (laid out left to right) shows the words in order with the "?" at the sentence's end. No isolates (U+2066..9):
    // the dialog's GDI text draws them as boxes.
    let q = channels::invite_question("he", "Aurora", Some("beta"));
    assert_eq!(
        q.title,
        "\u{202B}להצטרף לערוץ \u{202A}Beta\u{202C} של \u{202A}Aurora\u{202C}?\u{202C}"
    );
    for line in q.message.split('\n').filter(|l| !l.is_empty()) {
        assert!(
            line.starts_with('\u{202B}') && line.ends_with('\u{202C}'),
            "{line:?}"
        );
    }
    let q = channels::invite_question("he", "אורורה", None);
    assert_eq!(
        q.title,
        "\u{202B}להצטרף לערוץ פרטי של \u{202B}אורורה\u{202C}?\u{202C}"
    );
    for q in [
        channels::invite_question("he", "Aurora", Some("beta")),
        channels::invite_question("he", "Aurora", None),
    ] {
        let all = format!("{}{}{}{}", q.title, q.message, q.join, q.cancel);
        assert!(
            !all.chars().any(|c| ('\u{2066}'..='\u{2069}').contains(&c)),
            "{all:?}"
        );
    }
    assert_eq!((q.join.as_str(), q.cancel.as_str()), ("הצטרפות", "ביטול"));
    // Every language the launcher has is translated (none falls back to English).
    let text: serde_json::Value =
        serde_json::from_str(include_str!("../../../spec/launcher-text.json")).unwrap();
    let en = channels::invite_question("en", "A", None);
    for id in text["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
    {
        if id != "en" {
            assert_ne!(channels::invite_question(id, "A", None), en, "{id}");
        }
    }
}

/// The server's link names the game by its project, not by the launcher's own game id.
#[test]
fn an_invite_link_names_its_own_game_in_a_launcher_with_several() {
    let server = Server::start();
    *server.redeem.lock().unwrap() = (409, json!({"code": "revoked", "kind": null}).to_string());
    let f = Fixture::with_games("several", Some(&server.api), &[], 2);
    f.page_ready();
    let uri = format!("{SCHEME}://unlock?t={TICKET}&game=prj_second&channel=beta");
    channels::handle_args(f.app.handle(), args(&["launcher.exe", &uri]));
    let failed = f.wait_event(channels::UNLOCK_FAILED_EVENT);
    assert_eq!(
        f.asked.lock().unwrap()[0],
        channels::invite_question("en", "Vega Rift", Some("beta"))
    );
    assert_eq!(
        failed["message"],
        "This invite was cancelled. Ask the Vega Rift team if you think this is a mistake."
    );

    // The access goes to that game too.
    *server.redeem.lock().unwrap() = (
        200,
        json!({
            "credential": "ldd_new", "invite_id": "inv_9", "project": "prj_second",
            "channels": [{"name": "beta", "label": "Beta"}], "access_ends_at": null
        })
        .to_string(),
    );
    f.send_until_asked(&uri, 2);
    let ev = f.wait_event(channels::UNLOCKED_EVENT);
    assert_eq!(
        ev,
        json!({"game": "second", "channel": "beta", "label": "Beta"})
    );
}

/// No game of the launcher is named when the link doesn't say which one, or names one that isn't here.
#[test]
fn an_invite_link_to_an_unknown_game_names_the_launcher() {
    let server = Server::start();
    let f = Fixture::with_games("unknown", Some(&server.api), &[], 2);
    f.page_ready();
    f.join.store(false, Ordering::SeqCst);
    for (n, game) in ["&game=prj_other", ""].into_iter().enumerate() {
        let uri = format!("{SCHEME}://unlock?t={TICKET}{game}&channel=beta");
        f.send_until_asked(&uri, n + 1);
        assert_eq!(
            f.asked.lock().unwrap()[n],
            channels::invite_question("en", "Northgate Games", Some("beta")),
            "{game:?}"
        );
    }
}

/// While the player is being asked, more links (a page opening it again and again) are ignored; once answered, a new
/// link asks again. The question is in the language the page shows.
#[test]
fn one_invite_question_at_a_time_in_the_page_language() {
    let server = Server::start();
    let f = Fixture::new("once", Some(&server.api), &[]);
    f.page_ready();
    f.ipc("set_ui_language", json!({"language": "he"})).unwrap();
    assert!(f
        .ipc("set_ui_language", json!({"language": "no such language!"}))
        .is_err());
    f.join.store(false, Ordering::SeqCst);
    f.hold.store(true, Ordering::SeqCst);
    let uri = format!("{SCHEME}://unlock?t={TICKET}&game=prj_main&channel=beta");
    for _ in 0..5 {
        channels::handle_args(f.app.handle(), args(&["launcher.exe", &uri]));
    }
    let start = Instant::now();
    while f.asked.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        f.asked.lock().unwrap().len(),
        1,
        "one question while it is open"
    );
    let q = f.asked.lock().unwrap()[0].clone();
    assert_eq!(
        q,
        channels::invite_question("he", "Aurora Online", Some("beta"))
    );
    f.hold.store(false, Ordering::SeqCst);
    f.send_until_asked(&uri, 2);
    assert!(server
        .requests()
        .iter()
        .all(|r| r.path != "/play/v1/redeem"));
}

#[test]
fn unlock_failure_emits_player_text() {
    let server = Server::start();
    *server.redeem.lock().unwrap() = (
        409,
        json!({"code": "ticket_invalid", "kind": null}).to_string(),
    );
    let f = Fixture::new("fail", Some(&server.api), &[]);
    assert_eq!(f.ipc("take_channel_notices", json!({})).unwrap(), json!([]));
    let uri = format!("{SCHEME}://unlock?t={TICKET}&game=prj_main&channel=beta");
    channels::handle_args(f.app.handle(), args(&["launcher.exe", &uri]));
    let ev = f.wait_event(channels::UNLOCK_FAILED_EVENT);
    assert_eq!(
        ev,
        json!({"message": "This invite link was already used. Press the button on the invite page again."})
    );
    // The server's message wins (R7); the game's name fills the spec text.
    *server.redeem.lock().unwrap() = (409, json!({"code": "revoked", "kind": null}).to_string());
    channels::handle_args(f.app.handle(), args(&["launcher.exe", &uri]));
    let start = Instant::now();
    while f.events_named(channels::UNLOCK_FAILED_EVENT).len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        f.events_named(channels::UNLOCK_FAILED_EVENT)[1]["message"],
        "This invite was cancelled. Ask the Aurora Online team if you think this is a mistake."
    );
    // A URI of this scheme that isn't a valid unlock fails without a request.
    let before = server.requests().len();
    let bad = format!("{SCHEME}://unlock?t={TICKET}&run=calc");
    channels::handle_args(f.app.handle(), args(&["launcher.exe", &bad]));
    let start = Instant::now();
    while f.events_named(channels::UNLOCK_FAILED_EVENT).len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        f.events_named(channels::UNLOCK_FAILED_EVENT)[2]["message"],
        "This invite link isn't valid. Check that you copied the whole link."
    );
    assert_eq!(server.requests().len(), before);
    assert!(f.store().load().unwrap().is_empty());
}

#[test]
fn private_channel_checks_access_then_reads_the_api() {
    let server = Server::start();
    let f = Fixture::new("remote", Some(&server.api), &[]);
    f.page_ready();
    f.seed_beta();
    f.status();
    let before = server.requests().len();
    // The fake has no release: the check fails, but only after an access check and the
    // pointer request, both to the API with the credential.
    let _ = tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta")));
    let reqs: Vec<Req> = server.requests().into_iter().skip(before).collect();
    let pointer = reqs
        .iter()
        .position(|r| r.path.starts_with("/play/v1/p/"))
        .expect("a pointer request");
    assert_eq!(reqs[pointer - 1].path, "/play/v1/access", "{reqs:?}");
    assert!(
        reqs[pointer]
            .path
            .starts_with("/play/v1/p/prj_main/channels/beta.json"),
        "{reqs:?}"
    );
    let reqs = &reqs[pointer - 1..];
    assert_eq!(reqs[1].headers["authorization"], "Bearer ldd_one");
    assert_eq!(
        reqs[1].headers["x-ludix-device"],
        ludix_launcher::access::device_hash("prj_main").unwrap()
    );
    // Access ends: the check before the update finds it.
    server.set(Access::Denied("ended"));
    let err =
        tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta"))).unwrap_err();
    assert_eq!(err.kind, tauri_plugin_ludix::error::ErrorKind::AccessEnded);
    assert_eq!(err.message, "Your Beta access has ended.");
    let ended = f.wait_event(channels::ACCESS_ENDED_EVENT);
    assert_eq!(ended["channel"], "beta");
    assert_eq!(ended["installedBytes"], 0);
    assert!(f.store().load().unwrap().is_empty());
}

#[test]
fn forget_access_leaves_every_invite_that_opens_the_channel() {
    let server = Server::start();
    let f = Fixture::new("forget", Some(&server.api), &[]);
    f.page_ready();
    f.seed_beta();
    let store = f.store();
    // A second invite opens beta and alpha; a third only alpha.
    for (inv, chs) in [("inv_2", vec!["beta", "alpha"]), ("inv_3", vec!["alpha"])] {
        store
            .upsert(StoredCredential {
                invite_id: inv.into(),
                project: "prj_main".into(),
                credential: format!("ldd_{inv}"),
            })
            .unwrap();
        store
            .set_known(
                inv,
                KnownAccess {
                    project: "prj_main".into(),
                    channels: chs
                        .iter()
                        .map(|c| ChannelAccess {
                            name: c.to_string(),
                            label: c.to_string(),
                            private: true,
                            launch_values: Default::default(),
                        })
                        .collect(),
                    access_ends_at: None,
                    game: None,
                },
            )
            .unwrap();
    }
    server.set(Access::Down);
    f.ipc("set_channel", json!({"gameId": "main", "channel": "beta"}))
        .unwrap();
    install(&f.beta_dir(), &[("b.bin", b"b")]);
    // Offline, leaving fails and keeps everything.
    server.set(Access::Down);
    let err = f
        .ipc(
            "forget_access",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap_err();
    assert_eq!(
        err["message"],
        "Something went wrong on our side. Try again."
    );
    assert_eq!(store.load().unwrap().len(), 3);

    server.set(Access::Granted(vec![("alpha", "Alpha")]));
    let before = server.requests().len();
    f.ipc(
        "forget_access",
        json!({"gameId": "main", "channel": "beta"}),
    )
    .unwrap();
    let left: Vec<String> = store
        .load()
        .unwrap()
        .into_iter()
        .map(|c| c.invite_id)
        .collect();
    assert_eq!(left, ["inv_3"]);
    let deletes: Vec<String> = server
        .requests()
        .into_iter()
        .skip(before)
        .filter(|r| r.method == "DELETE")
        .map(|r| r.headers["authorization"].clone())
        .collect();
    assert_eq!(deletes, ["Bearer ldd_one", "Bearer ldd_inv_2"]);
    let g = f.game_status("main");
    assert_eq!(g["selected"], "live");
    assert_eq!(
        channel_names(&g),
        [
            ("live".to_string(), true),
            ("alpha".to_string(), true),
            ("beta".to_string(), false)
        ]
    );
    assert!(f.beta_dir().join("b.bin").is_file(), "files stay");
    // Leaving is the player's choice: no access-ended event.
    assert!(f.events_named(channels::ACCESS_ENDED_EVENT).is_empty());
}

#[test]
fn remove_channel_never_touches_live_or_unmanaged() {
    let server = Server::start();
    let f = Fixture::new("rm", Some(&server.api), &[]);
    f.seed_beta();
    install(&f.live, &[("live.bin", b"live"), ("shared.bin", b"same")]);
    std::fs::write(f.live.join("player.cfg"), b"mine").unwrap();
    // The player picked another folder for Beta.
    let chosen = f.live.with_file_name("Elsewhere");
    let set = f
        .ipc(
            "set_channel_dir",
            json!({"gameId": "main", "channel": "beta", "dir": chosen.to_str().unwrap()}),
        )
        .unwrap();
    assert_eq!(PathBuf::from(set["dir"].as_str().unwrap()), chosen);
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert_eq!(
        PathBuf::from(prefs["channelDirs"]["main"]["beta"].as_str().unwrap()),
        chosen
    );
    install(&chosen, &[("beta.bin", b"beta"), ("shared.bin", b"same")]);
    std::fs::write(chosen.join("save.dat"), b"player's").unwrap();
    let info = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap();
    assert_eq!(info["installed"], true);
    assert_eq!(info["installedBytes"], 8);

    let out = f
        .ipc(
            "remove_channel",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap();
    assert_eq!(out, json!({"leftFiles": 1}));
    assert!(!chosen.join("beta.bin").exists() && !chosen.join(STATE_DIR).exists());
    assert!(chosen.join("save.dat").is_file());
    for f_ in ["live.bin", "shared.bin", "player.cfg"] {
        assert!(f.live.join(f_).is_file(), "{f_} kept");
    }
    assert!(f.live.join(STATE_DIR).is_dir());
    // The chosen folder is forgotten; Beta (still unlocked) gets its sibling folder again.
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert_eq!(
        PathBuf::from(prefs["channelDirs"]["main"]["beta"].as_str().unwrap()),
        f.beta_dir()
    );

    // Never the default channel.
    let err = f
        .ipc(
            "remove_channel",
            json!({"gameId": "main", "channel": "live"}),
        )
        .unwrap_err();
    assert_eq!(err["kind"], "Invalid");
    assert_eq!(err["message"], OUR_FAULT, "player text only");
    let err = f
        .ipc("remove_channel", json!({"gameId": "main"}))
        .unwrap_err();
    assert_eq!(err["kind"], "Invalid", "{err}");
    assert_eq!(err["message"], OUR_FAULT, "player text only");
    assert!(f.live.join("live.bin").is_file());
}

#[test]
fn set_prefs_keeps_channel_prefs() {
    let server = Server::start();
    let f = Fixture::new("prefs", Some(&server.api), &[]);
    f.seed_beta();
    f.status();
    f.ipc("set_channel", json!({"gameId": "main", "channel": "beta"}))
        .unwrap();
    let saved = f
        .ipc(
            "set_prefs",
            json!({"prefs": {"language": "en", "selectedChannels": {"main": "gamma"},
                   "channelDirs": {"main": {"beta": "C:\\evil"}}}}),
        )
        .unwrap();
    assert_eq!(saved["selectedChannels"]["main"], "beta");
    assert_eq!(
        PathBuf::from(saved["channelDirs"]["main"]["beta"].as_str().unwrap()),
        f.beta_dir()
    );
}

#[test]
fn no_api_means_no_private_channels() {
    let f = Fixture::new("noapi", None, &["--channel", "beta"]);
    assert_eq!(f.status(), json!([]));
    assert_eq!(f.ipc("take_channel_notices", json!({})).unwrap(), json!([]));
    let err = f
        .ipc(
            "forget_access",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap_err();
    assert_eq!(err["kind"], "NotConfigured");
    let err = f
        .ipc("set_channel", json!({"gameId": "main", "channel": "beta"}))
        .unwrap_err();
    assert_eq!(err["kind"], "NotConfigured");
    assert_eq!(err["message"], OUR_FAULT, "player text only");
    let err = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap_err();
    assert_eq!(err["kind"], "NotConfigured", "{err}");
    assert_eq!(err["message"], OUR_FAULT, "player text only");
    // Selecting live always works.
    f.ipc("set_channel", json!({"gameId": "main", "channel": "live"}))
        .unwrap();
}

#[test]
fn shortcut_file_name_is_safe() {
    assert_eq!(
        channels::shortcut::file_name("Aurora Online", "Beta"),
        "Aurora Online (Beta).lnk"
    );
    assert_eq!(
        channels::shortcut::file_name("A<b>:c/d\\e|f?g*\"h", " Beta. "),
        "A b c d e f g h (Beta).lnk"
    );
    assert_eq!(channels::shortcut::file_name("CON", "x"), "CON (x).lnk");
    assert_eq!(
        channels::shortcut::file_name("...", "..."),
        "Game (Channel).lnk"
    );
}

#[cfg(windows)]
#[test]
fn shortcut_points_at_exe_with_channel_arg() {
    let t = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let args = channels::shortcut::arguments("beta", Some("main"));
    assert_eq!(args, "--channel beta --game main");
    assert_eq!(
        channels::shortcut::arguments("beta", None),
        "--channel beta"
    );
    let lnk = channels::shortcut::create(t.path(), "Aurora: Online", "Beta", &exe, &args).unwrap();
    assert_eq!(lnk, t.path().join("Aurora Online (Beta).lnk"));
    let (target, read_args, workdir) = channels::shortcut::read(&lnk).unwrap();
    assert_eq!(target, exe);
    assert_eq!(read_args, "--channel beta --game main");
    assert_eq!(workdir, exe.parent().unwrap());
    // Created again: replaced, not duplicated.
    channels::shortcut::create(t.path(), "Aurora: Online", "Beta", &exe, "--channel beta").unwrap();
    assert_eq!(channels::shortcut::read(&lnk).unwrap().1, "--channel beta");
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 1);
}

#[test]
fn create_channel_shortcut_needs_an_unlocked_channel() {
    let server = Server::start();
    let f = Fixture::new("lnk", Some(&server.api), &[]);
    let err = f
        .ipc(
            "create_channel_shortcut",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap_err();
    assert_eq!(
        err["message"],
        "Beta isn't unlocked on this computer. Use the invite link from your email."
    );
}

#[test]
fn second_instance_args_are_parsed() {
    let a = channels::parse_args(&args(&[
        "launcher.exe",
        "--game",
        "main",
        "--channel=beta",
        "ludix-prj-launcher://unlock?t=x",
        "--other",
    ]));
    assert_eq!(a.game.as_deref(), Some("main"));
    assert_eq!(a.channel.as_deref(), Some("beta"));
    assert_eq!(a.uris, ["ludix-prj-launcher://unlock?t=x"]);
    // The program path is never a URI; a flag without its value is ignored.
    let a = channels::parse_args(&args(&["ludix-x://unlock", "--channel"]));
    assert!(a.uris.is_empty() && a.channel.is_none());
}

#[test]
fn a_new_credential_for_the_same_invite_replaces_the_remote() {
    let server = Server::start();
    let f = Fixture::new("renew", Some(&server.api), &[]);
    f.page_ready();
    f.seed_beta();
    f.status();
    // The same invite redeemed again (a new ticket on this computer): a new credential.
    f.store()
        .upsert(StoredCredential {
            invite_id: "inv_1".into(),
            project: "prj_main".into(),
            credential: "ldd_two".into(),
        })
        .unwrap();
    f.status();
    let before = server.requests().len();
    let _ = tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta")));
    let pointer = server
        .requests()
        .into_iter()
        .skip(before)
        .find(|r| r.path.starts_with("/play/v1/p/"))
        .unwrap();
    assert_eq!(pointer.headers["authorization"], "Bearer ldd_two");
    assert!(f.events_named(channels::ACCESS_ENDED_EVENT).is_empty());
}

/// R15: a channel this computer knows of but has no access to (after a restart that follows lost
/// access, or with an unreadable `access.bin`) is refused, never fetched from the public CDN.
#[test]
fn a_restart_after_lost_access_never_reads_the_cdn() {
    let server = Server::start();
    let (cdn, cdn_seen) = common::fake_api(|_| (404, String::new()));
    let f = Fixture::new("restart", Some(&server.api), &[]);
    f.seed_beta();
    f.status();
    install(&f.beta_dir(), &[("b.bin", b"beta")]);
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert!(
        prefs["channelDirs"]["main"].get("beta").is_some(),
        "{prefs}"
    );
    // Access was lost in the last run (the credential is gone) and the server is down now.
    f.store().remove_invite("inv_1").unwrap();
    server.set(Access::Down);
    let start = Start {
        tag: "restart2",
        api: Some(&server.api),
        args: &[],
        games: 1,
        cdn: Some(&cdn),
    };
    let f = f.restart(&start);
    let ludix = f.app.ludix();
    let err = tauri::async_runtime::block_on(ludix.check("main", Some("beta"))).unwrap_err();
    assert_eq!(
        err.kind,
        tauri_plugin_ludix::error::ErrorKind::AccessEnded,
        "{err}"
    );
    let err =
        tauri::async_runtime::block_on(ludix.update("main", Some("beta"), |_| {})).unwrap_err();
    assert_eq!(err.kind, tauri_plugin_ludix::error::ErrorKind::AccessEnded);
    // The install dialog refuses a locked channel too.
    let err = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap_err();
    assert_eq!(err["kind"], "AccessEnded", "{err}");
    assert_eq!(err["message"], "Your Beta access has ended.");
    // Removing it still works, and it stays refused afterwards.
    f.ipc(
        "remove_channel",
        json!({"gameId": "main", "channel": "beta"}),
    )
    .unwrap();
    assert!(!f.beta_dir().join("b.bin").exists());
    let err = tauri::async_runtime::block_on(ludix.check("main", Some("beta"))).unwrap_err();
    assert_eq!(err.kind, tauri_plugin_ludix::error::ErrorKind::AccessEnded);
    // The default channel still uses the CDN; Beta never did.
    let _ = tauri::async_runtime::block_on(ludix.check("main", None));
    let reqs = cdn_seen.lock().unwrap().clone();
    assert!(!reqs.is_empty(), "live reads the CDN");
    assert!(
        reqs.iter().all(|r| !r.path.contains("beta")),
        "no CDN request for beta: {reqs:?}"
    );
    // An unreadable access.bin is the same.
    let f = f.restart(&Start {
        tag: "restart3",
        ..start
    });
    std::fs::write(f.data.path().join("access.bin"), b"not dpapi").unwrap();
    let f = f.restart(&Start {
        tag: "restart4",
        ..start
    });
    let n = cdn_seen.lock().unwrap().len();
    let err =
        tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta"))).unwrap_err();
    assert_eq!(err.kind, tauri_plugin_ludix::error::ErrorKind::AccessEnded);
    assert_eq!(cdn_seen.lock().unwrap().len(), n, "no CDN request");
    // So is one that can't be read for now (here: a folder in its place).
    let file = f.data.path().join("access.bin");
    assert!(!file.exists(), "set aside");
    std::fs::create_dir(&file).unwrap();
    let f = f.restart(&Start {
        tag: "restart5",
        ..start
    });
    let err =
        tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta"))).unwrap_err();
    assert_eq!(err.kind, tauri_plugin_ludix::error::ErrorKind::AccessEnded);
    assert_eq!(cdn_seen.lock().unwrap().len(), n, "no CDN request");
}

/// R17: an `/access` denial removes a credential only if it is still the one that was sent.
#[test]
fn a_denial_keeps_a_newer_credential_of_the_same_invite() {
    let server = Server::start();
    let f = Fixture::new("race", Some(&server.api), &[]);
    f.seed_beta();
    f.status();
    // `/access` is refused, but by the time the answer arrives the invite was redeemed again.
    server.set(Access::Denied("revoked"));
    let swap = {
        let data = f.data.path().to_path_buf();
        move || {
            AccessStore::new(data)
                .upsert(StoredCredential {
                    invite_id: "inv_1".into(),
                    project: "prj_main".into(),
                    credential: "ldd_two".into(),
                })
                .unwrap();
        }
    };
    *server.on_access.lock().unwrap() = Some(Box::new(swap));
    f.status();
    let creds = f.store().load().unwrap();
    assert_eq!(creds.len(), 1, "the newer credential is kept");
    assert_eq!(creds[0].credential, "ldd_two");
}

/// A second start (single-instance) with `--channel`: the running launcher selects it and tells the
/// page, which re-reads the channels; a locked one is a notice and leaves the game on live.
#[test]
fn a_second_start_with_a_channel_selects_it_and_tells_the_page() {
    let server = Server::start();
    let f = Fixture::new("sel", Some(&server.api), &[]);
    f.seed_beta();
    // Before the page is ready nothing is kept for it: its first read has the selection.
    channels::handle_args(f.app.handle(), args(&["launcher.exe", "--channel", "beta"]));
    assert_eq!(selected(&f), "beta");
    channels::handle_args(f.app.handle(), args(&["launcher.exe", "--channel", "live"]));
    assert_eq!(selected(&f), "live");
    assert_eq!(f.ipc("take_channel_notices", json!({})).unwrap(), json!([]));
    assert!(f.events_named(channels::CHANNEL_SELECTED_EVENT).is_empty());

    channels::handle_args(f.app.handle(), args(&["launcher.exe", "--channel", "beta"]));
    let ev = f.wait_event(channels::CHANNEL_SELECTED_EVENT);
    assert_eq!(ev, json!({"game": "main", "channel": "beta"}));
    assert_eq!(selected(&f), "beta");

    // A locked channel: channel-locked, and the game is on live.
    channels::handle_args(
        f.app.handle(),
        args(&["launcher.exe", "--channel", "gamma"]),
    );
    let ev = f.wait_event(channels::CHANNEL_LOCKED_EVENT);
    assert_eq!(
        ev,
        json!({"game": "main", "channel": "gamma",
               "message": "Gamma isn't unlocked on this computer. Use the invite link from your email."})
    );
    assert_eq!(selected(&f), "live");
    assert_eq!(
        f.events_named(channels::CHANNEL_SELECTED_EVENT).len(),
        1,
        "a locked channel selects nothing"
    );
}

/// An argument whose 6th byte falls inside a character (a Hebrew path, an accented word) is
/// parsed, never a panic, at the first start and from a second start.
#[test]
fn non_ascii_arguments_never_panic() {
    let odd = [
        "D:\\אמשחקים\\Aurora",
        "ludixé:x",
        "aאבגדה:x",
        "ludix-\u{1F600}:unlock",
        "\u{1F600}\u{1F600}",
        "--channel=בטא",
    ];
    let mut argv = vec!["launcher.exe"];
    argv.extend(odd);
    let a = channels::parse_args(&args(&argv));
    assert_eq!(a.uris, ["ludix-\u{1F600}:unlock"]);
    assert_eq!(a.channel.as_deref(), Some("בטא"));

    let server = Server::start();
    let f = Fixture::new("utf", Some(&server.api), &odd);
    f.page_ready();
    channels::handle_args(f.app.handle(), args(&argv));
    channels::handle_args(f.app.handle(), args(&["אבג", "D:\\אמשחקים", "--game", "מ"]));
    assert_eq!(selected(&f), "live");
}

/// Single-instance can hand over arguments before the core's setup ran: ignored, no panic.
#[test]
fn arguments_before_setup_are_ignored() {
    let mut ctx = mock_context(noop_assets());
    ctx.config_mut().identifier = format!("gg.ludix.test.chearly{}", std::process::id());
    let app = mock_builder().build(ctx).unwrap();
    channels::handle_args(app.handle(), args(&["launcher.exe", "--channel", "beta"]));
}

/// Technical failures of the channel commands reach the player as the our-fault text (the detail
/// is logged); spec texts and Busy/GameRunning keep theirs.
#[test]
fn channel_command_failures_show_the_our_fault_text() {
    let server = Server::start();
    let f = Fixture::new("ours", Some(&server.api), &[]);
    f.seed_beta();
    f.status();
    // A folder inside live's: refused, in plain words.
    let inside = f.live.join("inside");
    let err = f
        .ipc(
            "set_channel_dir",
            json!({"gameId": "main", "channel": "beta", "dir": inside.to_str().unwrap()}),
        )
        .unwrap_err();
    assert_eq!(err["kind"], "Invalid", "{err}");
    assert_eq!(err["message"], OUR_FAULT);
    // The default channel's folder, an unknown game: the same.
    let err = f
        .ipc(
            "set_channel_dir",
            json!({"gameId": "main", "channel": "live", "dir": inside.to_str().unwrap()}),
        )
        .unwrap_err();
    assert_eq!(err["message"], OUR_FAULT, "{err}");
    for cmd in [
        "remove_channel",
        "create_channel_shortcut",
        "channel_install_info",
    ] {
        let err = f
            .ipc(cmd, json!({"gameId": "nope", "channel": "beta"}))
            .unwrap_err();
        assert_eq!(err["kind"], "NotConfigured", "{cmd}: {err}");
        assert_eq!(err["message"], OUR_FAULT, "{cmd}");
    }
    // A spec text stays.
    let err = f
        .ipc(
            "create_channel_shortcut",
            json!({"gameId": "main", "channel": "gamma"}),
        )
        .unwrap_err();
    assert_eq!(
        err["message"],
        "Gamma isn't unlocked on this computer. Use the invite link from your email."
    );
    // The default channel's errors are unchanged.
    let err = tauri::async_runtime::block_on(f.app.ludix().check("nope", None)).unwrap_err();
    assert_ne!(err.message, OUR_FAULT);
}

/// A saved `channelDirs` folder that is refused at start (it now overlaps live) is never swapped for
/// another folder: the channel waits for the player to choose one.
#[test]
fn a_refused_saved_channel_folder_needs_a_choice() {
    let server = Server::start();
    let f = Fixture::new("savedbad", Some(&server.api), &[]);
    f.seed_beta();
    f.status();
    let inside = f.live.join("inside");
    let prefs_path = f.data.path().join("prefs.json");
    let mut prefs: Value = serde_json::from_slice(&std::fs::read(&prefs_path).unwrap()).unwrap();
    prefs["channelDirs"]["main"]["beta"] = json!(inside.to_str().unwrap());
    std::fs::write(&prefs_path, prefs.to_string()).unwrap();
    let f = f.restart(&Start {
        tag: "savedbad2",
        api: Some(&server.api),
        args: &[],
        games: 1,
        cdn: None,
    });
    let info = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap();
    assert_eq!(info["needsChoice"], true, "{info}");
    assert_eq!(info["dir"], Value::Null);
    assert_eq!(
        f.app
            .ludix()
            .channel_install_dir("main", Some("beta"))
            .unwrap(),
        None
    );
    // An update can't start anywhere else; the player sees the our-fault text.
    let err = tauri::async_runtime::block_on(f.app.ludix().update("main", Some("beta"), |_| {}))
        .unwrap_err();
    assert_eq!(
        err.kind,
        tauri_plugin_ludix::error::ErrorKind::Invalid,
        "{err}"
    );
    assert_eq!(err.message, OUR_FAULT);
    assert!(
        !f.beta_dir().exists(),
        "nothing written to the sibling folder"
    );
    // The saved choice is kept (not replaced by the sibling).
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert_eq!(
        PathBuf::from(prefs["channelDirs"]["main"]["beta"].as_str().unwrap()),
        inside
    );
    // Choosing a folder ends it.
    let chosen = f.live.with_file_name("Beta Here");
    f.ipc(
        "set_channel_dir",
        json!({"gameId": "main", "channel": "beta", "dir": chosen.to_str().unwrap()}),
    )
    .unwrap();
    let info = f
        .ipc(
            "channel_install_info",
            json!({"gameId": "main", "channel": "beta"}),
        )
        .unwrap();
    assert_eq!(info["needsChoice"], false, "{info}");
    assert_eq!(PathBuf::from(info["dir"].as_str().unwrap()), chosen);
}

// ---------------------------------------------------------------------------------------------
// Public unlocked channels (Part A: `private: false`)
// ---------------------------------------------------------------------------------------------

type Seen = Arc<Mutex<Vec<Req>>>;

/// A fixture whose `system.cdn` is a fake CDN that answers 404 and records every request.
fn with_cdn(tag: &str, server: &Server) -> (Fixture, Seen) {
    let (cdn, seen) = common::fake_api(|_| (404, String::new()));
    let start = Start {
        tag,
        api: Some(&server.api),
        args: &[],
        games: 1,
        cdn: Some(&cdn),
    };
    let f = Fixture::start(
        &start,
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    (f, seen)
}

/// Requests for Beta's channel pointer: on the CDN (`/p/...`) or through `/play/v1/p/...`.
fn beta_pointer_reads(reqs: &[Req], prefix: &str) -> usize {
    let path = format!("{prefix}/p/prj_main/channels/beta.json");
    reqs.iter().filter(|r| r.path.starts_with(&path)).count()
}

fn check_beta(f: &Fixture) {
    let _ = tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta")));
}

#[test]
fn public_unlocked_channel_reads_the_cdn() {
    let server = Server::start();
    server.set_private("beta", false);
    let (f, cdn) = with_cdn("public", &server);
    f.page_ready();
    f.seed_beta();
    f.status();
    // The last known access keeps the flag.
    assert!(!f.store().known()["inv_1"].channels[0].private);
    check_beta(&f);
    let _ = tauri::async_runtime::block_on(f.app.ludix().update("main", Some("beta"), |_| {}));
    let reqs = cdn.lock().unwrap().clone();
    assert_eq!(
        beta_pointer_reads(&reqs, ""),
        2,
        "check and update: {reqs:?}"
    );
    assert!(
        reqs.iter().all(|r| !r.headers.contains_key("authorization")
            && !r.headers.contains_key("x-ludix-device")),
        "no credential on the CDN: {reqs:?}"
    );
    assert_eq!(
        beta_pointer_reads(&server.requests(), "/play/v1"),
        0,
        "{:?}",
        server.requests()
    );
    // Access loss still closes it: the check before the update finds it, and the CDN isn't read.
    server.set(Access::Denied("ended"));
    let err =
        tauri::async_runtime::block_on(f.app.ludix().check("main", Some("beta"))).unwrap_err();
    assert_eq!(err.kind, tauri_plugin_ludix::error::ErrorKind::AccessEnded);
    assert_eq!(err.message, "Your Beta access has ended.");
    assert_eq!(
        f.wait_event(channels::ACCESS_ENDED_EVENT)["channel"],
        "beta"
    );
    check_beta(&f);
    assert_eq!(beta_pointer_reads(&cdn.lock().unwrap(), ""), 2);
}

#[test]
fn channel_made_public_switches_to_the_cdn() {
    let server = Server::start();
    server.set_private("beta", true);
    let (f, cdn) = with_cdn("flip", &server);
    f.page_ready();
    f.seed_beta();
    f.status();
    check_beta(&f);
    assert_eq!(beta_pointer_reads(&server.requests(), "/play/v1"), 1);
    assert_eq!(beta_pointer_reads(&cdn.lock().unwrap(), ""), 0);
    // The studio makes Beta public: the next refresh swaps the remote.
    server.set_private("beta", false);
    f.status();
    check_beta(&f);
    assert_eq!(beta_pointer_reads(&cdn.lock().unwrap(), ""), 1);
    assert_eq!(beta_pointer_reads(&server.requests(), "/play/v1"), 1);
    // And private again: back to `/play`.
    server.set_private("beta", true);
    f.status();
    check_beta(&f);
    assert_eq!(beta_pointer_reads(&server.requests(), "/play/v1"), 2);
    assert_eq!(beta_pointer_reads(&cdn.lock().unwrap(), ""), 1);
    assert!(f.events_named(channels::ACCESS_ENDED_EVENT).is_empty());
}

#[test]
fn missing_private_flag_means_private() {
    let server = Server::start();
    let (f, cdn) = with_cdn("noflag", &server);
    f.page_ready();
    // A last known access written before the field, and the server down: the cache says private.
    f.store()
        .upsert(StoredCredential {
            invite_id: "inv_1".into(),
            project: "prj_main".into(),
            credential: "ldd_one".into(),
        })
        .unwrap();
    std::fs::write(
        f.data.path().join(ludix_launcher::access::KNOWN_FILE),
        json!({"inv_1": {"project": "prj_main", "channels": [{"name": "beta", "label": "Beta"}]}})
            .to_string(),
    )
    .unwrap();
    server.set(Access::Down);
    assert_eq!(f.game_status("main")["offline"], true);
    check_beta(&f);
    // (A 503 is retried.)
    assert!(beta_pointer_reads(&server.requests(), "/play/v1") >= 1);
    assert_eq!(
        beta_pointer_reads(&cdn.lock().unwrap(), ""),
        0,
        "never the CDN offline"
    );
    // An older server's answer without the field: still `/play`, with the credential.
    server.set(Access::Granted(vec![("beta", "Beta")]));
    f.status();
    assert!(f.store().known()["inv_1"].channels[0].private);
    let before = server.requests().len();
    check_beta(&f);
    let reqs: Vec<Req> = server.requests().into_iter().skip(before).collect();
    let pointer = reqs
        .iter()
        .find(|r| r.path.starts_with("/play/v1/p/prj_main/channels/beta.json"))
        .expect("a pointer request");
    assert_eq!(pointer.headers["authorization"], "Bearer ldd_one");
    assert_eq!(
        beta_pointer_reads(&cdn.lock().unwrap(), ""),
        0,
        "never the CDN"
    );
}

/// A flip the check before an operation finds (no refresh in between): that operation keeps its
/// source, the next one uses the other, and nothing ends.
#[test]
fn a_flip_found_by_the_check_applies_from_the_next_operation() {
    let server = Server::start();
    server.set_private("beta", true);
    let (f, cdn) = with_cdn("midflip", &server);
    f.page_ready();
    f.seed_beta();
    f.status();
    let play = || beta_pointer_reads(&server.requests(), "/play/v1");
    let on_cdn = || beta_pointer_reads(&cdn.lock().unwrap(), "");
    // Made public: this check's `/access` says so, but it still reads `/play`.
    server.set_private("beta", false);
    check_beta(&f);
    assert_eq!((play(), on_cdn()), (1, 0));
    check_beta(&f);
    assert_eq!((play(), on_cdn()), (1, 1));
    // Made private again: this check still reads the CDN, the next one `/play`.
    server.set_private("beta", true);
    check_beta(&f);
    assert_eq!((play(), on_cdn()), (1, 2));
    check_beta(&f);
    assert_eq!((play(), on_cdn()), (2, 2));
    assert!(f.events_named(channels::ACCESS_ENDED_EVENT).is_empty());
    assert!(f
        .ipc("take_channel_notices", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}
