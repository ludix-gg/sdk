//! Private games on a mock app against a fake `/play/v1`: an invite link adds the game with its signed card, it stays
//! offline and across a restart, and it leaves with its access. Cards that aren't right are never shown.

mod common;

use common::{fake_api, Req};
use ludix_launcher::access::{AccessStore, KnownAccess, StoredCredential};
use ludix_launcher::spec::BakedConfig;
use ludix_launcher::{channels, private_games, CoreOptions, PluginConfig};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{App, Listener, Manager};
use url::Url;

const COMMANDS: &[&str] = &[
    "config",
    "prefs",
    "set_prefs",
    "news",
    "welcome",
    "release_notes",
    "access_status",
    "take_channel_notices",
    "leave_game",
    "kept_files",
    "remove_kept_files",
];
const PICTURE: &str = "the bytes of a picture";
const NEWS_PICTURE: &str = "a picture of the news";

fn b64(s: impl AsRef<[u8]>) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    STANDARD.encode(s)
}

fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s))
}

fn name_of(picture: &str) -> String {
    format!("{}.png", sha(picture))
}

/// The launcher's update key, one per test run.
fn key() -> &'static minisign::KeyPair {
    static KEY: OnceLock<minisign::KeyPair> = OnceLock::new();
    KEY.get_or_init(|| minisign::KeyPair::generate_unencrypted_keypair().unwrap())
}

fn sign(text: &str, with: &minisign::KeyPair) -> String {
    let sig = minisign::sign(None, &with.sk, std::io::Cursor::new(text), Some("t"), None).unwrap();
    b64(sig.into_string())
}

fn game_key() -> String {
    let mut b = [0x66u8; 32];
    b[0] = 0x58;
    b64(b)
}

// ---------------------------------------------------------------------------------------------
// Fake server
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Now {
    down: bool,
    /// `ok: false` with this code.
    denied: Option<&'static str>,
    /// The `game` of the answers; the hash is filled in from `card`.
    game: Option<Value>,
    card: String,
    signature: String,
}

struct Server {
    api: Url,
    now: Arc<Mutex<Now>>,
    seen: Arc<Mutex<Vec<Req>>>,
}

fn card(version: &str, change: impl FnOnce(&mut Value)) -> String {
    let mut c = json!({
        "format": 1, "type": "game-card",
        "launcher": { "project": "prj_launcher", "channel": "live", "version": version },
        "game": { "id": "vega", "project": "prj_vega", "publicKey": game_key(), "channel": "live",
                  "exe": "vega.exe", "installDir": "vega" },
        "launchOptions": [{ "id": "win", "label": "Windowed", "kind": "checkbox", "argsOn": ["-w"], "default": false }],
        "values": { "name": "Vega Rift", "logo": name_of(PICTURE) },
        "pictures": [name_of(PICTURE)]
    });
    change(&mut c);
    c.to_string()
}

impl Server {
    fn start() -> Server {
        let text = card("1.4.0", |_| {});
        let now = Arc::new(Mutex::new(Now {
            down: false,
            denied: None,
            game: Some(json!({ "private": true, "card": {} })),
            signature: sign(&text, key()),
            card: text,
        }));
        let state = now.clone();
        let own: Arc<OnceLock<Url>> = Default::default();
        let base = own.clone();
        let (api, seen) = fake_api(move |req| {
            let now = state.lock().unwrap().clone();
            if now.down {
                return (503, String::new());
            }
            let mut access = json!({
                "project": "prj_vega", "access_ends_at": null,
                "channels": [{ "name": "live", "label": "Live", "private": true }]
            });
            if let Some(mut game) = now.game.clone() {
                if game["card"].is_object() {
                    game["card"] = json!({ "version": "1.4.0", "sha256": sha(&now.card) });
                }
                access["game"] = game;
            }
            let not_found = (
                404,
                json!({ "code": "not_found", "message": "" }).to_string(),
            );
            let route = req.path.split('?').next().unwrap_or_default();
            let links = || {
                let urls: serde_json::Map<String, Value> = req.body["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|n| {
                        let url = base.get().unwrap().join(&format!("store/{n}")).unwrap();
                        (n.to_string(), json!(url.as_str()))
                    })
                    .collect();
                (200, json!({ "urls": urls, "expires_in": 900 }).to_string())
            };
            match route {
                "/play/v1/redeem" => {
                    access["credential"] = json!("ldd_vega");
                    access["invite_id"] = json!("inv_vega");
                    (200, access.to_string())
                }
                "/play/v1/access" => {
                    access["ok"] = json!(true);
                    let one = match now.denied {
                        Some(code) => json!({ "ok": false, "code": code }),
                        None => access,
                    };
                    let n = req.body["credentials"].as_array().map_or(0, Vec::len);
                    (200, json!({ "results": vec![one; n] }).to_string())
                }
                "/play/v1/device" => (204, String::new()),
                "/play/v1/p/prj_vega/card" => (
                    200,
                    json!({ "card": now.card, "signature": now.signature }).to_string(),
                ),
                "/play/v1/p/prj_vega/card/pictures" | "/play/v1/p/prj_vega/media/urls" => links(),
                "/play/v1/p/prj_vega/news.json" => (
                    200,
                    json!({
                        "version": 1, "updatedAt": "2027-01-01T00:00:00Z",
                        "posts": [
                            { "id": "a", "title": "Test night", "date": "2027-01-01T00:00:00Z", "image": name_of(NEWS_PICTURE) },
                            { "id": "b", "title": "Other", "date": "2027-01-01T00:00:00Z", "image": "https://elsewhere.example/x.png" }
                        ]
                    })
                    .to_string(),
                ),
                r if r == format!("/store/{}", name_of(PICTURE)) => (200, PICTURE.into()),
                r if r == format!("/store/{}", name_of(NEWS_PICTURE)) => (200, NEWS_PICTURE.into()),
                r if r.starts_with("/store/") => (200, "something else".into()),
                _ => not_found,
            }
        });
        own.set(api.clone()).unwrap();
        Server { api, now, seen }
    }

    fn set(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.now.lock().unwrap());
    }

    fn set_card(&self, text: String) {
        self.set(|n| {
            n.signature = sign(&text, key());
            n.card = text;
        });
    }

    fn requests(&self, path: &str) -> Vec<Req> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|r| r.path.split('?').next() == Some(path))
            .cloned()
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------------------------

struct Fixture {
    app: App<MockRuntime>,
    data: tempfile::TempDir,
    games: tempfile::TempDir,
    events: Arc<Mutex<Vec<(String, Value)>>>,
    asked: Arc<Mutex<Vec<channels::InviteQuestion>>>,
}

fn wait<T>(what: &str, mut get: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = get() {
            return v;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ipc(window: &tauri::WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
    let url = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    tauri::test::get_ipc_response(
        window,
        tauri::webview::InvokeRequest {
            cmd: format!("plugin:ludix-launcher|{cmd}"),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: url.parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
    .map(|b| b.deserialize::<Value>().unwrap())
}

impl Fixture {
    fn new(server: &Server) -> Fixture {
        Fixture::start(
            server,
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            |_| {},
        )
    }

    fn restart(self, server: &Server) -> Fixture {
        let Fixture {
            app, data, games, ..
        } = self;
        drop(app);
        Fixture::start(server, data, games, |_| {})
    }

    fn start(
        server: &Server,
        data: tempfile::TempDir,
        games: tempfile::TempDir,
        change: impl FnOnce(&mut Value),
    ) -> Fixture {
        let live = dunce::canonicalize(games.path()).unwrap().join("Aurora");
        std::fs::create_dir_all(&live).unwrap();
        let mut config = json!({
            "values": { "serverName": "Aurora Online" },
            "system": {
                "cdn": "http://127.0.0.1:9/cdn",
                "api": server.api.as_str(),
                "updaterPubkey": b64(key().pk.to_box().unwrap().into_string()),
                "games": [{ "id": "main", "project": "prj_main", "publicKey": game_key(), "channel": "live",
                            "exe": "game.exe", "installDir": live.to_str().unwrap() }],
                "launcher": { "project": "prj_launcher", "channel": "live" }
            }
        });
        change(&mut config);
        let baked = BakedConfig::parse(&config.to_string()).unwrap();
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut ctx = mock_context(noop_assets());
        ctx.config_mut().identifier = format!("gg.ludix.test.pg{}x{n}", std::process::id());
        for c in COMMANDS {
            ctx.runtime_authority_mut().__allow_command(
                format!("plugin:ludix-launcher|{c}"),
                tauri::utils::acl::ExecutionContext::Local,
            );
        }
        let events: Arc<Mutex<Vec<(String, Value)>>> = Default::default();
        let asked: Arc<Mutex<Vec<channels::InviteQuestion>>> = Default::default();
        let asked2 = asked.clone();
        let confirm = channels::InviteConfirm(Arc::new(move |q: &channels::InviteQuestion| {
            asked2.lock().unwrap().push(q.clone());
            true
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
                    args: Vec::new(),
                    data_dir: Some(data.path().to_path_buf()),
                    confirm_invite: Some(confirm),
                },
            ))
            .build(ctx)
            .unwrap();
        for name in [
            channels::GAME_ADDED_EVENT,
            channels::GAME_ENDED_EVENT,
            channels::UNLOCKED_EVENT,
            channels::UNLOCK_FAILED_EVENT,
            channels::ACCESS_ENDED_EVENT,
            private_games::GAMES_CHANGED_EVENT,
        ] {
            let ev = events.clone();
            app.listen_any(name, move |e| {
                let v = serde_json::from_str(e.payload()).unwrap();
                ev.lock().unwrap().push((name.to_string(), v));
            });
        }
        let f = Fixture {
            app,
            data,
            games,
            events,
            asked,
        };
        wait("end of the start-up check", || {
            channels::startup_finished(f.app.handle()).then_some(())
        });
        f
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
        ipc(&self.window(), cmd, body)
    }

    /// Notices go out as events from now on; returns those kept until now.
    fn page_ready(&self) -> Vec<Value> {
        let kept = self.ipc("take_channel_notices", json!({})).unwrap();
        kept.as_array().unwrap().clone()
    }

    fn event(&self, name: &str) -> Value {
        wait(name, || self.events_named(name).pop())
    }

    fn events_named(&self, name: &str) -> Vec<Value> {
        let events = self.events.lock().unwrap();
        events
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    /// Opens the invite link and returns the notice it ends with.
    fn open_invite(&self) -> (String, Value) {
        self.page_ready();
        let before = self.events.lock().unwrap().len();
        let link = "ludix-prj-launcher://unlock?t=TICKET_0123456789abcdef&game=prj_vega";
        channels::handle_args(self.app.handle(), vec!["launcher.exe".into(), link.into()]);
        wait("answer to the invite", || {
            let events = self.events.lock().unwrap();
            events[before..]
                .iter()
                .find(|(n, _)| n != private_games::GAMES_CHANGED_EVENT)
                .cloned()
        })
    }

    fn game_ids(&self) -> Vec<String> {
        let c = self.ipc("config", json!({})).unwrap();
        let games = c["games"].as_array().unwrap();
        games
            .iter()
            .map(|g| g["id"].as_str().unwrap().to_string())
            .collect()
    }

    fn picture(&self, path: &str, range: Option<&str>) -> (u16, String) {
        let mut req = tauri::http::Request::builder().uri(path);
        if let Some(r) = range {
            req = req.header("range", r);
        }
        let answer = tauri::async_runtime::block_on(private_games::respond(
            self.app.handle().clone(),
            req.body(Vec::new()).unwrap(),
        ));
        (
            answer.status().as_u16(),
            String::from_utf8(answer.body().to_vec()).unwrap(),
        )
    }

    fn card_dir(&self) -> PathBuf {
        self.data.path().join(private_games::DIR).join("prj_vega")
    }

    /// The game's folder as the launcher uses it, after moving it into the test's own folder.
    fn install(&self) -> PathBuf {
        use tauri_plugin_ludix::ludix_core::state::{FileRecord, LocalState};
        use tauri_plugin_ludix::LudixExt;
        let dir = dunce::canonicalize(self.games.path()).unwrap().join("Vega");
        std::fs::create_dir_all(&dir).unwrap();
        self.app
            .ludix()
            .set_install_dir("vega", dir.to_str().unwrap())
            .unwrap();
        std::fs::write(dir.join("vega.exe"), b"12345").unwrap();
        std::fs::write(dir.join("my-notes.txt"), b"the player's own").unwrap();
        let mut state = LocalState {
            release_id: Some("rel_1".into()),
            ..LocalState::default()
        };
        state.files.insert(
            "vega.exe".into(),
            FileRecord {
                size: 5,
                mtime_ns: 0,
                sha256: "0".repeat(64),
                policy: Default::default(),
                exec: false,
            },
        );
        state.save(&dir).unwrap();
        dir
    }
}

fn exists(p: &Path) -> bool {
    p.exists()
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

/// The fixture's CDN address answers nothing.
#[test]
fn without_a_connection_the_player_sees_no_address() {
    use tauri_plugin_ludix::LudixExt;
    let server = Server::start();
    let f = Fixture::new(&server);
    let err = tauri::async_runtime::block_on(f.app.ludix().check("main", None)).unwrap_err();
    assert_eq!(
        serde_json::to_value(err).unwrap(),
        json!({ "kind": "Network", "message": "Couldn't reach the update server." })
    );
}

/// What a page does: reads the list as soon as it is told of a change, and checks the game it finds there.
#[test]
fn a_new_game_has_its_access_before_the_page_is_told() {
    use tauri_plugin_ludix::error::ErrorKind;
    use tauri_plugin_ludix::LudixExt;
    let server = Server::start();
    let f = Fixture::new(&server);
    let checks: Arc<Mutex<Vec<(bool, ErrorKind)>>> = Default::default();
    let (seen, app, window) = (checks.clone(), f.app.handle().clone(), f.window());
    f.app
        .listen_any(private_games::GAMES_CHANGED_EVENT, move |_| {
            let (app, window) = (app.clone(), window.clone());
            // On a thread of its own, and waited for: nothing after the event can hide what the page would get.
            let got = std::thread::spawn(move || {
                let config = ipc(&window, "config", json!({})).unwrap();
                let listed = config["games"][1]["id"] == "vega";
                let check = tauri::async_runtime::block_on(app.ludix().check("vega", None));
                (listed, check.expect_err("nothing is published").kind)
            })
            .join()
            .unwrap();
            seen.lock().unwrap().push(got);
        });
    f.open_invite();
    // The server was asked, and has no release: never "Your access to this game has ended."
    assert_eq!(checks.lock().unwrap()[..], [(true, ErrorKind::Unavailable)]);
    assert!(!server
        .requests("/play/v1/p/prj_vega/channels/live.json")
        .is_empty());
}

#[test]
fn an_invite_adds_the_game() {
    let server = Server::start();
    let f = Fixture::new(&server);
    assert_eq!(f.game_ids(), ["main"]);
    let (event, notice) = f.open_invite();
    assert_eq!(event, channels::GAME_ADDED_EVENT, "{notice}");
    assert_eq!(notice, json!({ "game": "vega", "name": "Vega Rift" }));
    assert_eq!(
        f.asked.lock().unwrap()[..],
        [channels::private_game_question("en", "Aurora Online")]
    );
    assert_eq!(f.events_named(private_games::GAMES_CHANGED_EVENT).len(), 1);

    let redeem = &server.requests("/play/v1/redeem")[0].body;
    assert_eq!(redeem["features"], json!(["privateGames"]));
    assert_eq!(redeem["launcher_channel"], "live");

    let config = f.ipc("config", json!({})).unwrap();
    assert_eq!(config["games"][1], json!({ "id": "vega", "private": true }));
    assert_eq!(config["gameLaunchOptions"]["vega"][0]["id"], "win");
    let logo = config["values"]["games"]["vega"]["logo"].as_str().unwrap();
    assert_eq!(
        logo,
        private_games::picture_address("prj_vega", &name_of(PICTURE))
    );
    assert_eq!(f.picture(logo, None), (200, PICTURE.into()));
    assert_eq!(f.picture(logo, Some("bytes=4-8")), (206, "bytes".into()));

    let status = f.ipc("access_status", json!({})).unwrap();
    assert_eq!(status[1]["game"], "vega");
    assert_eq!(status[1]["channels"][0]["name"], "live");
    assert_eq!(status[1]["channels"][0]["unlocked"], true);
    let access = server.requests("/play/v1/access").pop().unwrap();
    assert_eq!(
        access.body["launcher"],
        json!({ "project": "prj_launcher", "channel": "live" })
    );
}

#[test]
fn only_this_games_pictures_are_served() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let at = |project: &str, name: &str| {
        f.picture(&private_games::picture_address(project, name), None)
            .0
    };
    assert_eq!(at("prj_vega", &name_of(PICTURE)), 200);
    assert_eq!(at("prj_main", &name_of(PICTURE)), 404);
    assert_eq!(at("prj_vega", "card.json"), 404);
    assert_eq!(at("prj_vega", "..%2Fcard.json"), 404);
    // What the server sent isn't the picture that was asked for.
    let other = format!("{}.png", "0".repeat(64));
    assert_eq!(at("prj_vega", &other), 404);
    assert!(!exists(&f.card_dir().join("content").join(other)));
}

#[test]
fn news_and_notes_come_through_the_invite() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let news = f.ipc("news", json!({ "gameId": "vega" })).unwrap();
    let image = private_games::picture_address("prj_vega", &name_of(NEWS_PICTURE));
    assert_eq!(news["posts"][0]["image"], image);
    assert!(news["posts"][1].get("image").is_none(), "{news}");
    assert_eq!(f.picture(&image, None), (200, NEWS_PICTURE.into()));
    let req = &server.requests("/play/v1/p/prj_vega/news.json")[0];
    assert_eq!(req.headers["authorization"], "Bearer ldd_vega");
    // The download link gets no credential.
    let store = server.requests(&format!("/store/{}", name_of(NEWS_PICTURE)));
    assert!(!store[0].headers.contains_key("authorization"));
    // Nothing published.
    for cmd in ["welcome", "release_notes"] {
        let err = f.ipc(cmd, json!({ "gameId": "vega" })).unwrap_err();
        assert_eq!(err["kind"], "NotConfigured", "{cmd}: {err}");
    }
}

#[test]
fn the_game_stays_offline_and_after_a_restart() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let logo = private_games::picture_address("prj_vega", &name_of(PICTURE));
    assert_eq!(f.picture(&logo, None).0, 200);
    server.set(|n| n.down = true);
    let f = f.restart(&server);
    assert_eq!(f.game_ids(), ["main", "vega"]);
    assert_eq!(f.picture(&logo, None), (200, PICTURE.into()));
    let status = f.ipc("access_status", json!({})).unwrap();
    assert_eq!(status[1]["offline"], true);
    assert_eq!(status[1]["channels"][0]["unlocked"], true);
    assert_eq!(f.page_ready(), Vec::<Value>::new());
}

#[test]
fn a_kept_card_someone_changed_is_not_shown() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    server.set(|n| n.down = true);
    let path = f.card_dir().join("card.json");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("vega.exe"));
    std::fs::write(&path, text.replace("vega.exe", "evil.exe")).unwrap();
    let f = f.restart(&server);
    assert_eq!(f.game_ids(), ["main"]);
    // Back once the server gives the real one again.
    server.set(|n| n.down = false);
    f.ipc("access_status", json!({})).unwrap();
    assert_eq!(f.game_ids(), ["main", "vega"]);
}

#[test]
fn a_game_whose_access_ended_leaves_and_its_files_wait_for_the_player() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let dir = f.install();
    f.ipc(
        "set_prefs",
        json!({ "prefs": { "gameChoices": { "vega": { "win": true } } } }),
    )
    .unwrap();
    server.set(|n| n.denied = Some("revoked"));
    f.ipc("access_status", json!({})).unwrap();
    let ended = f.event(channels::GAME_ENDED_EVENT);
    assert_eq!(
        ended,
        json!({ "game": "vega", "name": "Vega Rift", "installedBytes": 5, "removed": false })
    );
    assert!(f.events_named(channels::ACCESS_ENDED_EVENT).is_empty());
    assert_eq!(f.game_ids(), ["main"]);
    assert!(!exists(&f.card_dir()), "the card and its pictures are gone");
    assert_eq!(
        f.picture(
            &private_games::picture_address("prj_vega", &name_of(PICTURE)),
            None
        )
        .0,
        404
    );
    // The page sends its preferences without the game: its choices stay for a new invite.
    let prefs = f
        .ipc("set_prefs", json!({ "prefs": { "gameChoices": {} } }))
        .unwrap();
    assert!(prefs["gameChoices"].get("main").is_none());

    let kept = json!([{ "game": "vega", "name": "Vega Rift", "installedBytes": 5 }]);
    assert_eq!(f.ipc("kept_files", json!({})).unwrap(), kept);
    let f = f.restart(&server);
    assert_eq!(f.ipc("kept_files", json!({})).unwrap(), kept);

    // Invited again: the files are the game's again.
    server.set(|n| n.denied = None);
    assert_eq!(f.open_invite().0, channels::GAME_ADDED_EVENT);
    assert_eq!(f.ipc("kept_files", json!({})).unwrap(), json!([]));
    let prefs = f.ipc("prefs", json!({})).unwrap();
    assert_eq!(prefs["gameChoices"]["vega"]["win"], true);
    let info = {
        use tauri_plugin_ludix::LudixExt;
        f.app.ludix().channel_install_dir("vega", None).unwrap()
    };
    assert_eq!(dunce::simplified(&info.unwrap()), dir);

    // Left, then the files removed; the player's own stay.
    f.ipc("leave_game", json!({ "gameId": "vega" })).unwrap();
    assert_eq!(server.requests("/play/v1/device").len(), 1);
    assert_eq!(f.game_ids(), ["main"]);
    assert_eq!(f.ipc("kept_files", json!({})).unwrap(), kept);
    let out = f
        .ipc("remove_kept_files", json!({ "gameId": "vega" }))
        .unwrap();
    assert_eq!(out["leftFiles"], 1);
    assert!(!exists(&dir.join("vega.exe")) && exists(&dir.join("my-notes.txt")));
    assert_eq!(f.ipc("kept_files", json!({})).unwrap(), json!([]));
}

/// `access.bin` that can't be read for a moment (here: a folder in its place) is not lost access.
#[test]
fn access_that_cant_be_read_for_now_changes_nothing() {
    use ludix_launcher::access::ACCESS_FILE;
    use tauri_plugin_ludix::{error::ErrorKind, LudixExt};
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let file = f.data.path().join(ACCESS_FILE);
    let aside = f.data.path().join("aside");
    let break_it = || {
        std::fs::rename(&file, &aside).unwrap();
        std::fs::create_dir(&file).unwrap();
    };
    let mend_it = || {
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&aside, &file).unwrap();
    };

    break_it();
    f.ipc("access_status", json!({})).unwrap();
    assert_eq!(f.game_ids(), ["main", "vega"]);
    assert!(exists(&f.card_dir().join("card.json")));
    // Its remote still asks the server with the invite; without one it would refuse before any request.
    let asked = server.requests("/play/v1/access").len();
    let got = tauri::async_runtime::block_on(f.app.ludix().check("vega", None));
    assert_eq!(server.requests("/play/v1/access").len(), asked + 1);
    assert!(
        !matches!(&got, Err(e) if e.kind == ErrorKind::AccessEnded),
        "{got:?}"
    );
    mend_it();
    let status = f.ipc("access_status", json!({})).unwrap();
    assert_eq!(status[1]["channels"][0]["unlocked"], true);

    assert!(f.events_named(channels::GAME_ENDED_EVENT).is_empty());

    // Also when it happens at the start.
    break_it();
    let f = f.restart(&server);
    assert_eq!(f.game_ids(), ["main", "vega"]);
    assert!(exists(&f.card_dir().join("card.json")));
    assert_eq!(f.page_ready(), Vec::<Value>::new());
    mend_it();
    let status = f.ipc("access_status", json!({})).unwrap();
    assert_eq!(status[1]["channels"][0]["unlocked"], true);
    assert!(f.events_named(channels::GAME_ENDED_EVENT).is_empty());
}

/// A game that ended and is in the launcher again (public now, or as another game in the same folder) is not left-over
/// files: "Remove" must never delete a game the player has.
#[test]
fn files_a_game_of_the_launcher_uses_are_never_removed() {
    for (id, project) in [("vega", "prj_vega"), ("vega-2", "prj_other")] {
        let server = Server::start();
        let f = Fixture::new(&server);
        f.open_invite();
        let dir = f.install();
        server.set(|n| n.denied = Some("revoked"));
        f.ipc("access_status", json!({})).unwrap();
        f.event(channels::GAME_ENDED_EVENT);
        let Fixture {
            app, data, games, ..
        } = f;
        drop(app);
        let f = Fixture::start(&server, data, games, |c| {
            c["system"]["games"].as_array_mut().unwrap().push(json!({
                "id": id, "project": project, "publicKey": game_key(), "channel": "live",
                "exe": "vega.exe", "installDir": dir.to_str().unwrap()
            }));
        });
        assert_eq!(f.game_ids(), ["main", id]);
        f.ipc("remove_kept_files", json!({ "gameId": "vega" }))
            .unwrap();
        assert!(exists(&dir.join("vega.exe")), "{id}");
        assert_eq!(f.ipc("kept_files", json!({})).unwrap(), json!([]), "{id}");
    }
}

#[test]
fn a_game_taken_out_of_the_launcher_comes_back_with_the_same_invite() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    server.set(|n| n.game = Some(json!({ "private": true, "card": null })));
    f.ipc("access_status", json!({})).unwrap();
    assert_eq!(f.event(channels::GAME_ENDED_EVENT)["removed"], true);
    assert_eq!(f.game_ids(), ["main"]);
    server.set(|n| n.game = Some(json!({ "private": true, "card": {} })));
    f.ipc("access_status", json!({})).unwrap();
    assert_eq!(f.game_ids(), ["main", "vega"]);
}

#[test]
fn a_game_that_became_public_stays() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    server.set(|n| n.game = None);
    let status = f.ipc("access_status", json!({})).unwrap();
    assert_eq!(status[1]["channels"][0]["unlocked"], true, "{status}");
    assert_eq!(f.game_ids(), ["main", "vega"]);
    // Its files are read where every public game's are.
    let before = server.requests("/play/v1/p/prj_vega/news.json").len();
    let err = f.ipc("news", json!({ "gameId": "vega" })).unwrap_err();
    assert_eq!(err["kind"], "Network", "{err}");
    assert_eq!(
        server.requests("/play/v1/p/prj_vega/news.json").len(),
        before
    );
}

#[test]
fn a_newer_card_replaces_the_game_and_an_older_one_never_does() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let name = || {
        f.ipc("access_status", json!({})).unwrap();
        let c = f.ipc("config", json!({})).unwrap();
        c["values"]["games"]["vega"]["name"].clone()
    };
    server.set_card(card("1.10.0", |c| {
        c["values"]["name"] = json!("Vega Rift 2")
    }));
    assert_eq!(name(), "Vega Rift 2");
    server.set_card(card("1.9.0", |c| c["values"]["name"] = json!("Old name")));
    assert_eq!(name(), "Vega Rift 2");
    assert!(f.events_named(channels::GAME_ENDED_EVENT).is_empty());
}

#[test]
fn cards_that_are_not_right_are_never_shown() {
    let other = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let fault = "Something went wrong on our side. Try again.";
    let good = card("1.4.0", |_| {});
    let signed = |c: String| (sign(&c, key()), c);
    for (case, (signature, text), message) in [
        ("another key", (sign(&good, &other), good.clone()), fault),
        ("another text", (sign("x", key()), good.clone()), fault),
        ("no signature", (String::new(), good.clone()), fault),
        (
            "another launcher",
            signed(card("1.4.0", |c| {
                c["launcher"]["project"] = json!("prj_else")
            })),
            fault,
        ),
        (
            "a built-in game's id",
            signed(card("1.4.0", |c| c["game"]["id"] = json!("main"))),
            fault,
        ),
        (
            "a newer format",
            signed(card("1.4.0", |c| c["format"] = json!(2))),
            "Update the launcher to play this game.",
        ),
    ] {
        let server = Server::start();
        server.set(|n| {
            n.signature = signature;
            n.card = text;
        });
        let f = Fixture::new(&server);
        let (event, notice) = f.open_invite();
        assert_eq!(event, channels::UNLOCK_FAILED_EVENT, "{case}: {notice}");
        assert_eq!(notice["message"], message, "{case}");
        assert_eq!(f.game_ids(), ["main"], "{case}");
    }
}

/// Without the update key no card can be checked, so the server isn't told that this launcher takes them.
#[test]
fn a_launcher_without_an_update_key_takes_no_private_games() {
    let server = Server::start();
    let f = Fixture::start(
        &server,
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        |c| {
            c["system"].as_object_mut().unwrap().remove("updaterPubkey");
        },
    );
    f.open_invite();
    assert_eq!(f.game_ids(), ["main"]);
    let redeem = &server.requests("/play/v1/redeem")[0].body;
    assert!(redeem.get("features").is_none(), "{redeem}");
    assert!(server.requests("/play/v1/p/prj_vega/card").is_empty());
}

/// A card left behind without its invite (its removal failed once) is deleted at the next start.
#[test]
fn a_card_without_an_invite_is_deleted_at_start() {
    let server = Server::start();
    let f = Fixture::new(&server);
    f.open_invite();
    let store = AccessStore::new(f.data.path().to_path_buf());
    store.remove_invite("inv_vega").unwrap();
    let f = f.restart(&server);
    assert_eq!(f.game_ids(), ["main"]);
    assert!(!exists(&f.card_dir()));
    // The page never saw the game in this run; the player is still told its name.
    assert_eq!(f.page_ready()[0]["name"], "Vega Rift");
}

/// An invite accepted by a launcher from before private games: its access has no word about the game yet.
#[test]
fn a_stored_invite_brings_its_game_at_the_next_check() {
    let server = Server::start();
    let data = tempfile::tempdir().unwrap();
    let store = AccessStore::new(data.path().to_path_buf());
    store
        .upsert(StoredCredential {
            invite_id: "inv_vega".into(),
            project: "prj_vega".into(),
            credential: "ldd_vega".into(),
        })
        .unwrap();
    let known = KnownAccess {
        project: "prj_vega".into(),
        channels: vec![],
        access_ends_at: None,
        game: None,
    };
    store.set_known("inv_vega", known).unwrap();
    let f = Fixture::start(&server, data, tempfile::tempdir().unwrap(), |_| {});
    assert_eq!(f.game_ids(), ["main", "vega"]);
    assert!(f.asked.lock().unwrap().is_empty());
}
