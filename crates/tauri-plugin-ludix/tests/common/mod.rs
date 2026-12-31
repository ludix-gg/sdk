//! Shared harness for the plugin integration tests: releases published by the core testkit,
//! read through a (gated) `DirFetcher`, and a mock Tauri app.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use ludix_core::fetch::{DirFetcher, Fetcher};
use ludix_core::model::Policy;
use ludix_core::sign::SigningKey;
use ludix_core::system::{Family, LINUX, MACOS, WINDOWS};
use ludix_core::testkit::{publish_dir, publish_systems, TestBuild};
use ludix_core::CoreError;
use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{App, Listener};
use tauri_plugin_ludix::config::{Config, GameConfig};
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::LudixExt;

pub const CH: &str = "live";

pub fn key() -> SigningKey {
    SigningKey::from_seed([9; 32])
}

/// Blocks matching downloads (blobs by default) until opened; counts matching requests seen
/// (waiting or not).
pub struct Gate {
    open: tokio::sync::watch::Sender<bool>,
    /// Substring of the fetched path that is held; "" holds every request.
    filter: String,
    pub seen: AtomicUsize,
}

impl Gate {
    pub fn release(&self) {
        self.open.send_replace(true);
    }
}

struct GatedFetcher {
    inner: DirFetcher,
    gate: Arc<Gate>,
}

#[async_trait]
impl Fetcher for GatedFetcher {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        if rel.contains(self.gate.filter.as_str()) {
            self.gate.seen.fetch_add(1, Ordering::SeqCst);
            let mut rx = self.gate.open.subscribe();
            let _ = rx.wait_for(|o| *o).await;
        }
        self.inner.get(rel).await
    }
}

type Gates = Arc<Mutex<Vec<(String, Arc<Gate>)>>>;

/// Commands granted to the mock webview (the mock context has no capabilities).
const ALLOWED: &[&str] = &[
    "games", "status", "check", "update", "verify", "repair", "cancel", "launch",
];

pub struct Env {
    pub cdn: tempfile::TempDir,
    pub games: tempfile::TempDir,
    /// The webview data folder of the test's windows (Tauri otherwise makes one in the app-local
    /// data folder).
    pub webview: tempfile::TempDir,
    /// One gate per project id; projects without one are not gated.
    gates: Gates,
}

impl Env {
    pub fn new() -> Env {
        Env {
            cdn: tempfile::tempdir().unwrap(),
            games: tempfile::tempdir().unwrap(),
            webview: tempfile::tempdir().unwrap(),
            gates: Default::default(),
        }
    }
    pub fn gate(&self, project: &str) -> Arc<Gate> {
        self.gate_on(project, "/blobs/")
    }
    /// Hold every fetch of `project` whose path contains `filter` ("" = all, e.g. to hold `check`).
    pub fn gate_on(&self, project: &str, filter: &str) -> Arc<Gate> {
        let g = Arc::new(Gate {
            open: tokio::sync::watch::channel(false).0,
            filter: filter.into(),
            seen: AtomicUsize::new(0),
        });
        self.gates.lock().unwrap().push((project.into(), g.clone()));
        g
    }
    pub fn dir(&self, rel: &str) -> PathBuf {
        self.games.path().join(rel)
    }
    pub fn game(&self, id: &str, project: &str, dir: &str) -> GameConfig {
        serde_json::from_value(json!({
            "id": id, "project": project, "publicKey": key().public_b64(), "channel": CH,
            "installDir": self.dir(dir).to_string_lossy(),
        }))
        .unwrap()
    }
    /// A game with a `launch` spec (JSON as in tauri.conf.json).
    pub fn launchable(&self, id: &str, project: &str, dir: &str, launch: Value) -> GameConfig {
        let mut g = self.game(id, project, dir);
        g.launch = Some(serde_json::from_value(launch).unwrap());
        g
    }
    pub fn app(&self, games: Vec<GameConfig>) -> App<MockRuntime> {
        let cfg: Config = serde_json::from_value(json!({ "cdn": "https://cdn.invalid" })).unwrap();
        let cfg = Config { games, ..cfg };
        let (root, gates) = (self.cdn.path().to_path_buf(), self.gates.clone());
        let plugin = tauri_plugin_ludix::init_with_config_and_fetcher::<MockRuntime>(
            cfg,
            move |_cdn: &url::Url, project: &str| -> Arc<dyn Fetcher> {
                let inner = DirFetcher::new(root.clone());
                match gates.lock().unwrap().iter().find(|(p, _)| p == project) {
                    Some((_, gate)) => Arc::new(GatedFetcher {
                        inner,
                        gate: gate.clone(),
                    }),
                    None => Arc::new(inner),
                }
            },
        );
        let mut ctx = mock_context(noop_assets());
        for c in ALLOWED {
            ctx.runtime_authority_mut().__allow_command(
                format!("plugin:ludix|{c}"),
                tauri::utils::acl::ExecutionContext::Local,
            );
        }
        mock_builder().plugin(plugin).build(ctx).unwrap()
    }
    pub fn publish(&self, project: &str, seq: u64, version: &str, files: &[(&str, &[u8], Policy)]) {
        self.publish_to(CH, project, seq, version, files);
    }
    /// A release with a build for the system the test runs on.
    pub fn publish_to(
        &self,
        channel: &str,
        project: &str,
        seq: u64,
        version: &str,
        files: &[(&str, &[u8], Policy)],
    ) {
        let (root, key) = (self.cdn.path(), key());
        if own_system() == WINDOWS {
            publish_dir(root, &key, project, channel, seq, version, files, &[]);
            return;
        }
        let preserve: Vec<&str> = files
            .iter()
            .filter(|f| f.2 == Policy::Preserve)
            .map(|f| f.0)
            .collect();
        let files: Vec<(&str, &[u8])> = files.iter().map(|f| (f.0, f.1)).collect();
        let build = TestBuild {
            system: own_system(),
            version,
            files: &files,
            preserve: &preserve,
            ..Default::default()
        };
        publish_systems(root, &key, project, channel, seq, &[build]);
    }
}

/// The build this computer installs.
pub fn own_system() -> &'static str {
    match Family::current().unwrap() {
        Family::Windows => WINDOWS,
        Family::Mac => MACOS,
        Family::Linux => LINUX,
    }
}

/// Makes `dest` a "game" that takes the platform shell's arguments: a copy of `cmd.exe`, or a script that becomes
/// `/bin/sh` (macOS kills copies of its own programs).
pub fn write_shell(dest: &Path) {
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        std::fs::copy(Path::new(&root).join(r"System32\cmd.exe"), dest).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dest, "#!/bin/sh\nexec /bin/sh \"$@\"\n").unwrap();
        std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

pub fn many_files(n: usize) -> Vec<(String, Vec<u8>)> {
    (0..n)
        .map(|i| {
            (
                format!("data/f{i:04}.bin"),
                format!("file {i} ").repeat(50).into_bytes(),
            )
        })
        .collect()
}

pub fn as_refs(v: &[(String, Vec<u8>)]) -> Vec<(&str, &[u8], Policy)> {
    v.iter()
        .map(|(p, d)| (p.as_str(), d.as_slice(), Policy::Managed))
        .collect()
}

pub type Events = Arc<Mutex<Vec<Value>>>;

pub fn sink() -> (
    Events,
    impl Fn(tauri_plugin_ludix::events::SyncEventDto) + Send + Sync + 'static,
) {
    let ev: Events = Default::default();
    let e2 = ev.clone();
    (ev, move |e| {
        e2.lock().unwrap().push(serde_json::to_value(e).unwrap())
    })
}

pub fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A bounded check of a server that never answers, which counts what it is asked for in `asked`: how many checks
/// it took. A check reads the install's state before it asks the server, and on a loaded machine that
/// alone can take a short limit: then the server wasn't asked, and the check runs again with twice the limit.
pub fn timed_out_check(
    app: &App<MockRuntime>,
    id: &str,
    channel: Option<&str>,
    asked: &AtomicUsize,
) -> usize {
    let mut limit = Duration::from_millis(150);
    for tries in 1.. {
        let started = Instant::now();
        let err = tauri::async_runtime::block_on(app.ludix().check_within(id, channel, limit))
            .unwrap_err();
        let elapsed = started.elapsed();
        assert_eq!(err.kind, ErrorKind::Network, "{err}");
        // The check's own limit ended it, not another network timeout.
        assert_eq!(err.message, "check timed out");
        // Less a little for the timer's rounding.
        assert!(elapsed + Duration::from_millis(50) >= limit, "{elapsed:?}");
        if asked.load(Ordering::SeqCst) > 0 {
            return tries;
        }
        assert!(
            limit < Duration::from_secs(20),
            "the server was never asked"
        );
        limit *= 2;
    }
    unreachable!()
}

pub fn state_events(app: &App<MockRuntime>) -> Events {
    let ev: Events = Default::default();
    let e2 = ev.clone();
    app.listen_any("ludix://game-state", move |e| {
        e2.lock()
            .unwrap()
            .push(serde_json::from_str(e.payload()).unwrap());
    });
    ev
}

/// `ludix://game-state` and `ludix://game-exited` in one list, in delivery order, each as
/// `{ "event": <name>, "payload": <json> }`.
pub fn app_events(app: &App<MockRuntime>) -> Events {
    let ev: Events = Default::default();
    for name in ["ludix://game-state", "ludix://game-exited"] {
        let e2 = ev.clone();
        app.listen_any(name, move |e| {
            let payload: Value = serde_json::from_str(e.payload()).unwrap();
            e2.lock()
                .unwrap()
                .push(json!({ "event": name, "payload": payload }));
        });
    }
    ev
}

/// Invoke a plugin command through real IPC (command name `plugin:ludix|<cmd>`).
pub fn ipc(w: &tauri::WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
    tauri::test::get_ipc_response(
        w,
        tauri::webview::InvokeRequest {
            cmd: format!("plugin:ludix|{cmd}"),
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
