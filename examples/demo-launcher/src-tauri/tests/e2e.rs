//! End-to-end: the demo launcher's plugin registration (`demo_launcher_lib::with_plugins`) on the
//! Tauri mock runtime, against a real server, worker and object store. Releases and launcher
//! bundles are pushed with the real `ldx` binary; plugin commands go through IPC (as the page
//! would call them through `@ludix/sdk`) except where a test needs a Rust-only hook.
//!
//! Run by the Ludix server's end-to-end script, which starts the stack, seeds two projects and exports
//! `E2E_SERVER E2E_CDN PRJ TOKEN PUBKEY PRJ2 TOKEN2 PUBKEY2` (and `LDX`, the `ldx` binary).
//!
//! Covered: concurrent update of two games, cancel mid-update then resume, repair after a
//! corrupted file, launching a game and its exit code via `ludix://game-exited`, update refused
//! while the game runs, and launcher self-update check + download/signature verification
//! (good bundle, tampered bundle, wrong public key). The OS install step is never run.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use bytes::Bytes;
use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{App, Listener, WebviewWindow};
use tauri_plugin_ludix::config::{Config, GameConfig};
use tauri_plugin_ludix::error::ErrorKind;
use tauri_plugin_ludix::ludix_core::fetch::{Fetcher, HttpFetcher};
use tauri_plugin_ludix::ludix_core::CoreError;
use tauri_plugin_ludix::LudixExt;
use url::Url;
use walkdir::WalkDir;

// ---------------------------------------------------------------------------------------------
// Environment and `ldx`
// ---------------------------------------------------------------------------------------------

struct Project {
    id: String,
    token: String,
    public_key: String,
}

struct Env {
    server: String,
    cdn: String,
    ldx: PathBuf,
    p1: Project,
    p2: Project,
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        panic!("{name} is not set; this test needs a running Ludix server (E2E=1)")
    })
}

impl Env {
    fn load() -> Env {
        let ldx = std::env::var_os("LDX")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../target/debug")
                    .join(format!("ldx{}", std::env::consts::EXE_SUFFIX))
            });
        assert!(
            ldx.is_file(),
            "ldx binary not found at {} (set LDX)",
            ldx.display()
        );
        Env {
            server: var("E2E_SERVER"),
            cdn: var("E2E_CDN"),
            ldx,
            p1: Project {
                id: var("PRJ"),
                token: var("TOKEN"),
                public_key: var("PUBKEY"),
            },
            p2: Project {
                id: var("PRJ2"),
                token: var("TOKEN2"),
                public_key: var("PUBKEY2"),
            },
        }
    }

    fn ldx(&self, p: &Project, args: &[&str]) -> String {
        let out = std::process::Command::new(&self.ldx)
            .env("LUDIX_SERVER", &self.server)
            .env("LUDIX_PROJECT", &p.id)
            .env("LUDIX_TOKEN", &p.token)
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "ldx {args:?} failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        stdout
    }

    fn push(&self, p: &Project, dir: &Path, version: &str, channel: &str) {
        self.ldx(
            p,
            &[
                "push",
                dir.to_str().unwrap(),
                "--version",
                version,
                "--channel",
                channel,
            ],
        );
    }

    /// `ldx launcher push` of one bundle for the current platform under project 1.
    fn push_launcher(&self, version: &str, channel: &str, bundle: &Path, sig: &Path) {
        let t = platform_target();
        self.ldx(
            &self.p1,
            &[
                "launcher",
                "push",
                "--version",
                version,
                "--channel",
                channel,
                "--notes",
                &format!("demo e2e {version}"),
                "--file",
                &format!("{t}={}", bundle.display()),
                "--sig",
                &format!("{t}={}", sig.display()),
            ],
        );
    }
}

/// The `{os}-{arch}` key tauri-plugin-updater looks up in the updater JSON.
fn platform_target() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        o => o,
    };
    let arch = match std::env::consts::ARCH {
        "x86" => "i686",
        "arm" => "armv7",
        a => a,
    };
    format!("{os}-{arch}")
}

// ---------------------------------------------------------------------------------------------
// Releases on disk
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
const EXE: &str = "game.exe";
#[cfg(not(windows))]
const EXE: &str = "game";

/// A real, small executable to publish as the game: a copy of the platform shell. Its exit code
/// and lifetime are scripted through the configured launch args.
fn shell_bytes() -> Vec<u8> {
    #[cfg(windows)]
    let src = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
        .join(r"System32\cmd.exe");
    #[cfg(not(windows))]
    let src = PathBuf::from("/bin/sh");
    fs::read(src).unwrap()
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

/// Shell args that keep running until a file named `stop` appears in the working dir (the
/// install dir), then exit with 9. Bounded: after about a minute without `stop` they give up
/// with another code, so a failed test cannot leave the process behind for long.
fn wait_args() -> Vec<String> {
    if cfg!(windows) {
        // No spaces in any arg, so Rust passes them unquoted and cmd sees one plain command line.
        strs(&[
            "/c",
            "for",
            "/l",
            "%i",
            "in",
            "(1,1,60)",
            "do",
            "@if",
            "exist",
            "stop",
            "(exit",
            "9)",
            "else",
            "ping",
            "-n",
            "2",
            "127.0.0.1",
            ">nul",
        ])
    } else {
        strs(&["-c", "i=0; while [ ! -e stop ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i+1)); done; [ -e stop ] && exit 9; exit 1"])
    }
}

/// Deterministic, poorly compressible bytes.
fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

type Files = BTreeMap<String, Vec<u8>>;

/// A game release: the shell as the exe, `n` data files and a readme.
fn release(tag: &str, n: usize) -> Files {
    let mut f = Files::new();
    f.insert(EXE.into(), shell_bytes());
    f.insert("readme.txt".into(), format!("{tag} readme").into_bytes());
    for i in 0..n {
        f.insert(
            format!("data/{tag}{i:03}.bin"),
            noise(tag.as_bytes()[0] as u64 * 1000 + i as u64, 48 * 1024),
        );
    }
    f
}

fn write_files(root: &Path, files: &Files) {
    for (rel, body) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
}

/// Every file under `root` except the client state directory and the `stop` marker.
fn snapshot(root: &Path) -> Files {
    let mut out = Files::new();
    for e in WalkDir::new(root).into_iter().map(|e| e.unwrap()) {
        if !e.file_type().is_file() {
            continue;
        }
        let rel = e
            .path()
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        if rel.starts_with(".ludix/") || rel == "stop" {
            continue;
        }
        out.insert(rel, fs::read(e.path()).unwrap());
    }
    out
}

fn assert_installed(dir: &Path, want: &Files, what: &str) {
    let got = snapshot(dir);
    let names = |f: &Files| f.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&got), names(want), "{what}: file list");
    for (k, v) in want {
        assert!(got[k] == *v, "{what}: content of {k} differs");
    }
}

/// Writes the `stop` marker for a waiting game when dropped (also while unwinding).
struct StopOnDrop(PathBuf);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = fs::write(&self.0, b"");
    }
}

// ---------------------------------------------------------------------------------------------
// Minisign (what `tauri signer` produces)
// ---------------------------------------------------------------------------------------------

struct Signer(minisign::KeyPair);

impl Signer {
    fn new() -> Signer {
        Signer(minisign::KeyPair::generate_unencrypted_keypair().unwrap())
    }
    /// `plugins.updater.pubkey`: base64 of the `.pub` file.
    fn updater_pubkey(&self) -> String {
        STANDARD.encode(self.0.pk.to_box().unwrap().into_string())
    }
    /// The `.sig` file `tauri signer sign` writes: base64 of the minisign signature box.
    fn sig_file(&self, data: &[u8]) -> String {
        let sb =
            minisign::sign(Some(&self.0.pk), &self.0.sk, Cursor::new(data), None, None).unwrap();
        STANDARD.encode(sb.to_string())
    }
}

// ---------------------------------------------------------------------------------------------
// Gated HTTP fetcher (real CDN, with a hook to hold blob downloads mid-update)
// ---------------------------------------------------------------------------------------------

/// Lets blob downloads through until armed; then lets `free` more through and holds the rest
/// until released. `held` counts requests that had to wait.
struct Gate {
    open: tokio::sync::watch::Sender<bool>,
    free: AtomicUsize,
    held: AtomicUsize,
}

impl Gate {
    fn new() -> Arc<Gate> {
        Arc::new(Gate {
            open: tokio::sync::watch::channel(true).0,
            free: AtomicUsize::new(0),
            held: AtomicUsize::new(0),
        })
    }
    fn hold_after(&self, free: usize) {
        self.held.store(0, Ordering::SeqCst);
        self.free.store(free, Ordering::SeqCst);
        self.open.send_replace(false);
    }
    fn release(&self) {
        self.open.send_replace(true);
    }
    fn held(&self) -> usize {
        self.held.load(Ordering::SeqCst)
    }
}

struct GatedHttp {
    inner: Arc<HttpFetcher>,
    gate: Arc<Gate>,
}

#[async_trait]
impl Fetcher for GatedHttp {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        if rel.contains("/blobs/") && !*self.gate.open.borrow() {
            let took_free = take_one(&self.gate.free);
            if !took_free {
                self.gate.held.fetch_add(1, Ordering::SeqCst);
                let mut rx = self.gate.open.subscribe();
                let _ = rx.wait_for(|o| *o).await;
            }
        }
        self.inner.get(rel).await
    }
}

// ---------------------------------------------------------------------------------------------
// The mock app
// ---------------------------------------------------------------------------------------------

/// Commands granted to the mock webview (the mock context has no capabilities); the demo's
/// capability grants `ludix:default` plus `ludix:allow-launch`, i.e. all of these plus
/// `launcher_install`.
const ALLOWED: &[&str] = &[
    "games",
    "status",
    "check",
    "update",
    "verify",
    "repair",
    "cancel",
    "launch",
    "launcher_check",
];

struct Harness {
    env: Env,
    tmp: tempfile::TempDir,
    gates: BTreeMap<String, Arc<Gate>>,
}

impl Harness {
    fn dir(&self, game: &str) -> PathBuf {
        self.tmp.path().join("games").join(game)
    }

    fn games(&self) -> Vec<GameConfig> {
        let g = |id: &str, p: &Project, channel: &str, args: Vec<String>| -> GameConfig {
            serde_json::from_value(json!({
                "id": id, "project": p.id, "publicKey": p.public_key, "channel": channel,
                "installDir": self.dir(id).to_string_lossy(),
                "launch": { "exe": EXE, "args": args },
            }))
            .unwrap()
        };
        vec![
            g("alpha", &self.env.p1, "demo", exit_args(7)),
            g("beta", &self.env.p2, "live", wait_args()),
        ]
    }

    /// The demo's plugin set, configured for the local stack. The launcher updates from
    /// project 1's `launcher_channel`, verified with `updater_pubkey`. Insecure (http)
    /// transport is allowed here only: the local CDN has no TLS.
    fn app(&self, launcher_channel: &str, updater_pubkey: &str) -> App<MockRuntime> {
        let cfg: Config = serde_json::from_value(json!({
            "cdn": self.env.cdn,
            "launcher": { "project": self.env.p1.id, "channel": launcher_channel },
        }))
        .unwrap();
        let cfg = Config {
            games: self.games(),
            ..cfg
        };
        let http = Arc::new(HttpFetcher::new(Url::parse(&self.env.cdn).unwrap()));
        let gates = self.gates.clone();
        let plugin = tauri_plugin_ludix::init_with_config_and_fetcher::<MockRuntime>(
            cfg,
            move |_cdn: &Url, project: &str| {
                let gate = gates
                    .get(project)
                    .unwrap_or_else(|| panic!("unexpected project {project}"))
                    .clone();
                Arc::new(GatedHttp {
                    inner: http.clone(),
                    gate,
                }) as Arc<dyn Fetcher>
            },
        );
        let mut ctx = mock_context(noop_assets());
        ctx.config_mut().plugins.0.insert(
            "updater".into(),
            json!({ "pubkey": updater_pubkey, "dangerousInsecureTransportProtocol": true }),
        );
        for c in ALLOWED {
            ctx.runtime_authority_mut().__allow_command(
                format!("plugin:ludix|{c}"),
                tauri::utils::acl::ExecutionContext::Local,
            );
        }
        demo_launcher_lib::with_plugins(mock_builder(), plugin)
            .build(ctx)
            .unwrap()
    }
}

/// Invoke a plugin command through real IPC (command name `plugin:ludix|<cmd>`), as
/// `@ludix/sdk` does. Blocks until the command returns.
fn ipc(w: &WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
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

/// `update`/`repair` through IPC; the per-call channel goes to the (mock) page.
fn ipc_sync(
    w: &WebviewWindow<MockRuntime>,
    cmd: &str,
    id: &str,
    channel: u32,
) -> Result<Value, Value> {
    ipc(
        w,
        cmd,
        json!({ "gameId": id, "onEvent": format!("__CHANNEL__:{channel}") }),
    )
}

fn kind(r: Result<Value, Value>) -> String {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e["kind"]
            .as_str()
            .unwrap_or_else(|| panic!("no kind in {e}"))
            .to_string(),
    }
}

type Events = Arc<Mutex<Vec<Value>>>;

/// `ludix://game-state` and `ludix://game-exited` in delivery order, as `{ event, payload }`.
fn app_events(app: &App<MockRuntime>) -> Events {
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

fn events_of(events: &Events, id: &str) -> Vec<Value> {
    events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e["payload"]["gameId"] == id)
        .cloned()
        .collect()
}

fn wait_until(what: &str, secs: u64, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(
            start.elapsed() < Duration::from_secs(secs),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn state(id: &str, s: &str) -> Value {
    json!({ "event": "ludix://game-state", "payload": { "gameId": id, "state": s } })
}

fn exited(id: &str, code: i32) -> Value {
    json!({ "event": "ludix://game-exited", "payload": { "gameId": id, "code": code } })
}

/// Wait for the game's exit event and the state change back to idle that follows it.
fn wait_exit(events: &Events, id: &str) -> Value {
    wait_until(&format!("{id} to exit"), 60, || {
        let ev = events_of(events, id);
        ev.iter().any(|e| e["event"] == "ludix://game-exited")
            && ev.last() == Some(&state(id, "idle"))
    });
    events_of(events, id)
        .into_iter()
        .find(|e| e["event"] == "ludix://game-exited")
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// The test
// ---------------------------------------------------------------------------------------------

#[test]
#[ignore = "needs a running Ludix server stack (E2E=1)"]
fn demo_launcher_end_to_end() {
    assert_eq!(
        std::env::var("E2E").as_deref(),
        Ok("1"),
        "needs a running Ludix server stack"
    );
    let env = Env::load();
    let tmp = tempfile::tempdir().unwrap();
    let gates = [
        (env.p1.id.clone(), Gate::new()),
        (env.p2.id.clone(), Gate::new()),
    ]
    .into_iter()
    .collect();
    let h = Harness { env, tmp, gates };
    let env = &h.env;
    let (g1, g2) = (h.gates[&env.p1.id].clone(), h.gates[&env.p2.id].clone());

    // ---- Releases and launcher bundles, pushed with `ldx` -----------------------------------
    let alpha = release("a", 40);
    let beta = release("b", 24);
    let src = h.tmp.path().join("src");
    write_files(&src.join("alpha"), &alpha);
    write_files(&src.join("beta"), &beta);
    // Project 1 also holds the CLI e2e releases (1.0.0, 1.1.0): versions are unique per project.
    env.push(&env.p1, &src.join("alpha"), "3.0.0", "demo");
    env.push(&env.p2, &src.join("beta"), "2.0.0", "live");

    let signer = Signer::new();
    let bundle = noise(77, 200 * 1024);
    let good = src.join("launcher-good");
    fs::create_dir_all(&good).unwrap();
    fs::write(good.join("demo-launcher-setup.exe"), &bundle).unwrap();
    fs::write(
        good.join("demo-launcher-setup.exe.sig"),
        signer.sig_file(&bundle),
    )
    .unwrap();
    env.push_launcher(
        "0.2.0",
        "demo",
        &good.join("demo-launcher-setup.exe"),
        &good.join("demo-launcher-setup.exe.sig"),
    );
    // Signed by the right key, but the uploaded bytes are not the signed ones.
    let tampered = src.join("launcher-tampered");
    fs::create_dir_all(&tampered).unwrap();
    let mut evil = bundle.clone();
    evil[1000] ^= 0xff;
    fs::write(tampered.join("demo-launcher-setup.exe"), &evil).unwrap();
    fs::write(
        tampered.join("demo-launcher-setup.exe.sig"),
        signer.sig_file(&bundle),
    )
    .unwrap();
    env.push_launcher(
        "0.3.0",
        "tampered",
        &tampered.join("demo-launcher-setup.exe"),
        &tampered.join("demo-launcher-setup.exe.sig"),
    );

    let app = h.app("demo", &signer.updater_pubkey());
    let events = app_events(&app);
    let w = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();

    // ---- Listing and check ------------------------------------------------------------------
    let games = ipc(&w, "games", json!({})).unwrap();
    let ids: Vec<&str> = games
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["alpha", "beta"], "{games}");
    assert!(
        games
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["launchable"] == true),
        "{games}"
    );
    for (id, version, n) in [
        ("alpha", "3.0.0", alpha.len()),
        ("beta", "2.0.0", beta.len()),
    ] {
        let c = ipc(&w, "check", json!({ "gameId": id })).unwrap();
        assert_eq!(c["status"], "updateAvailable", "{id}: {c}");
        assert_eq!(c["version"], version, "{id}: {c}");
        assert_eq!(c["downloadFiles"], n, "{id}: {c}");
    }

    // ---- 1. Both games update at the same time ----------------------------------------------
    g1.hold_after(0);
    g2.hold_after(0);
    let (wa, wb) = (w.clone(), w.clone());
    let ta = std::thread::spawn(move || ipc_sync(&wa, "update", "alpha", 1));
    let tb = std::thread::spawn(move || ipc_sync(&wb, "update", "beta", 2));
    wait_until("both games downloading", 60, || {
        g1.held() > 0 && g2.held() > 0
    });
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "alpha" })),
        Ok(json!("updating"))
    );
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "beta" })),
        Ok(json!("updating"))
    );
    g1.release();
    g2.release();
    let (ra, rb) = (ta.join().unwrap().unwrap(), tb.join().unwrap().unwrap());
    assert_eq!(
        (ra["status"].as_str(), ra["version"].as_str()),
        (Some("updated"), Some("3.0.0")),
        "{ra}"
    );
    assert_eq!(
        (rb["status"].as_str(), rb["version"].as_str()),
        (Some("updated"), Some("2.0.0")),
        "{rb}"
    );
    assert_installed(&h.dir("alpha"), &alpha, "alpha after concurrent update");
    assert_installed(&h.dir("beta"), &beta, "beta after concurrent update");
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "alpha" })).unwrap()["status"],
        "upToDate"
    );
    println!("concurrent update: ok");

    // ---- 2. Cancel mid-update, then resume --------------------------------------------------
    fs::remove_dir_all(h.dir("alpha")).unwrap();
    g1.hold_after(12);
    let wa = w.clone();
    let ta = std::thread::spawn(move || ipc_sync(&wa, "update", "alpha", 3));
    wait_until("alpha mid-download", 60, || g1.held() > 0);
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "alpha" })),
        Ok(json!("updating"))
    );
    assert_eq!(
        ipc(&w, "cancel", json!({ "gameId": "alpha" })),
        Ok(Value::Null)
    );
    g1.release();
    assert_eq!(kind(ta.join().unwrap()), "Cancelled");
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "alpha" })),
        Ok(json!("idle"))
    );
    let c = ipc(&w, "check", json!({ "gameId": "alpha" })).unwrap();
    assert_eq!(c["status"], "updateAvailable", "{c}");
    let left = c["downloadFiles"].as_u64().unwrap();
    // Some blobs completed before the cancel, and resuming must not fetch them again.
    assert!(left >= 1 && left < alpha.len() as u64, "{c}");
    println!(
        "cancelled with {left} of {} files still to download",
        alpha.len()
    );
    // Resume through the Rust twin of `update` to observe the event stream as well.
    let seen: Arc<Mutex<Vec<Value>>> = Default::default();
    let s2 = seen.clone();
    let out = tauri::async_runtime::block_on(app.ludix().update("alpha", move |e| {
        s2.lock().unwrap().push(serde_json::to_value(e).unwrap())
    }))
    .unwrap();
    let out = serde_json::to_value(out).unwrap();
    assert_eq!(out["status"], "updated", "{out}");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen.first().map(|e| e["event"].clone()),
        Some(json!("checking")),
        "{seen:?}"
    );
    assert_eq!(
        seen.last().map(|e| e["event"].clone()),
        Some(json!("done")),
        "{seen:?}"
    );
    let planned = seen
        .iter()
        .find(|e| e["event"] == "planned")
        .expect("planned event");
    assert_eq!(
        planned["data"]["downloadFiles"].as_u64(),
        Some(left),
        "{planned}"
    );
    let last_progress = seen
        .iter()
        .rev()
        .find(|e| e["event"] == "progress")
        .expect("progress event");
    assert_eq!(
        last_progress["data"]["doneBytes"], last_progress["data"]["totalBytes"],
        "{last_progress}"
    );
    assert_installed(&h.dir("alpha"), &alpha, "alpha after resume");
    println!("cancel + resume: ok");

    // ---- 3. Repair after corrupting a file --------------------------------------------------
    let victim = h.dir("alpha").join("data/a005.bin");
    let mtime = fs::metadata(&victim).unwrap().modified().unwrap();
    let mut bad = fs::read(&victim).unwrap();
    bad[10] ^= 0x55; // same length, same mtime: size + mtime checks cannot notice
    fs::write(&victim, &bad).unwrap();
    fs::File::options()
        .write(true)
        .open(&victim)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    fs::remove_file(h.dir("alpha").join("data/a006.bin")).unwrap();
    let v = ipc(&w, "verify", json!({ "gameId": "alpha" })).unwrap();
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["mismatched"], json!(["data/a005.bin"]), "{v}");
    assert_eq!(v["missing"], json!(["data/a006.bin"]), "{v}");
    let r = ipc_sync(&w, "repair", "alpha", 4).unwrap();
    assert_eq!(r["status"], "updated", "{r}");
    assert_installed(&h.dir("alpha"), &alpha, "alpha after repair");
    assert_eq!(
        ipc(&w, "verify", json!({ "gameId": "alpha" })).unwrap()["ok"],
        true
    );
    println!("repair: ok");

    // ---- 4. Launch: exit code through ludix://game-exited -----------------------------------
    let l = ipc(&w, "launch", json!({ "gameId": "alpha" })).unwrap();
    assert!(l["pid"].as_u64().unwrap() > 0, "{l}");
    assert_eq!(wait_exit(&events, "alpha"), exited("alpha", 7));
    assert_eq!(
        events_of(&events, "alpha")
            .iter()
            .filter(|e| e["event"] == "ludix://game-exited")
            .count(),
        1
    );
    println!("launch + exit code: ok");

    // ---- 5. Update refused while the game runs ----------------------------------------------
    let before = events_of(&events, "beta").len();
    // Ends the waiting game even if an assertion below fails first.
    let stop = StopOnDrop(h.dir("beta").join("stop"));
    ipc(&w, "launch", json!({ "gameId": "beta" })).unwrap();
    assert_eq!(
        ipc(&w, "status", json!({ "gameId": "beta" })),
        Ok(json!("running"))
    );
    assert_eq!(kind(ipc_sync(&w, "update", "beta", 5)), "GameRunning");
    assert_eq!(kind(ipc_sync(&w, "repair", "beta", 6)), "GameRunning");
    assert_eq!(kind(ipc(&w, "launch", json!({ "gameId": "beta" }))), "Busy");
    // Read-only check is fine while it runs, and the other game is unaffected.
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "beta" })).unwrap()["status"],
        "upToDate"
    );
    assert_eq!(
        ipc(&w, "check", json!({ "gameId": "alpha" })).unwrap()["status"],
        "upToDate"
    );
    drop(stop);
    assert_eq!(wait_exit(&events, "beta"), exited("beta", 9));
    assert_eq!(
        ipc_sync(&w, "update", "beta", 7).unwrap()["status"],
        "upToDate"
    );
    assert_installed(&h.dir("beta"), &beta, "beta after running");
    assert_eq!(
        events_of(&events, "beta")[before..],
        [
            state("beta", "running"),
            exited("beta", 9),
            state("beta", "idle"),
            state("beta", "updating"),
            state("beta", "idle")
        ]
    );
    println!("update refused while running: ok");

    // ---- 6. Launcher self-update: check, download + signature verification ------------------
    let lc = ipc(&w, "launcher_check", json!({})).unwrap();
    assert_eq!(
        lc,
        json!({ "available": true, "version": "0.2.0", "notes": "demo e2e 0.2.0" })
    );
    let n = tauri::async_runtime::block_on(app.ludix().launcher_download()).unwrap();
    assert_eq!(n, Some(bundle.len() as u64));
    // The bytes on the CDN do not match the signature.
    let app_t = h.app("tampered", &signer.updater_pubkey());
    let lc = tauri::async_runtime::block_on(app_t.ludix().launcher_check()).unwrap();
    assert_eq!((lc.available, lc.version.as_deref()), (true, Some("0.3.0")));
    let e = tauri::async_runtime::block_on(app_t.ludix().launcher_download()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BadSignature, "{e:?}");
    // A good bundle checked against another key.
    let app_k = h.app("demo", &Signer::new().updater_pubkey());
    let e = tauri::async_runtime::block_on(app_k.ludix().launcher_download()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BadSignature, "{e:?}");
    println!("launcher check + download/verify: ok");
}

/// Decrement `n` unless it is already 0; true if it was decremented. (A compare-exchange loop rather than
/// `fetch_update`, which newer Rust deprecates in favour of `try_update`, unavailable on older toolchains.)
fn take_one(n: &std::sync::atomic::AtomicUsize) -> bool {
    let mut cur = n.load(std::sync::atomic::Ordering::SeqCst);
    while cur > 0 {
        match n.compare_exchange(
            cur,
            cur - 1,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        ) {
            Ok(_) => return true,
            Err(actual) => cur = actual,
        }
    }
    false
}
