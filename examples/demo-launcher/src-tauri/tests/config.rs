//! The shipped configuration: secure, valid, and loadable by the launcher core as the app would.
//! Needs no frontend build and no network.

use ludix_launcher::spec::BakedConfig;
use serde_json::Value;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::Manager;
use tauri_plugin_ludix::LudixExt;

fn path(rel: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn text(rel: &str) -> String {
    let p = path(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn read(rel: &str) -> Value {
    serde_json::from_str(&text(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn baked() -> BakedConfig {
    BakedConfig::parse(&text("launcher.config.json")).unwrap()
}

/// The baked config: https CDN, two games, a launcher channel, and no customer options (the demo
/// is not a template). Neither file allows insecure updater transport.
#[test]
fn shipped_config_is_secure() {
    let b = baked();
    assert_eq!(b.system.cdn.scheme(), "https");
    assert_eq!(b.game_ids(), ["alpha", "beta"]);
    assert!(b.template.is_none());
    assert!(b.launch_options.is_empty());
    assert_eq!(b.values, serde_json::json!({}));
    for rel in ["launcher.config.json", "tauri.conf.json"] {
        assert!(
            !text(rel).contains("dangerousInsecureTransportProtocol"),
            "{rel} allows insecure updater transport"
        );
    }
    let conf = read("tauri.conf.json");
    let pubkey = conf["plugins"]["updater"]["pubkey"].as_str();
    assert!(pubkey.is_some_and(|k| !k.is_empty()), "{conf}");
    assert!(
        conf["plugins"].get("ludix").is_none(),
        "games come from launcher.config.json"
    );
    assert_eq!(conf["build"]["devUrl"], "http://localhost:5174");
    let win = &conf["app"]["windows"][0];
    assert_eq!(
        win["decorations"], false,
        "frameless: the kit draws the title bar"
    );
    assert_eq!(win["label"].as_str().unwrap_or("main"), "main");
}

/// The core's registration accepts the shipped config (valid install dirs, updater config), as
/// `run()` does at startup, and registers both games.
#[test]
fn shipped_config_loads_in_the_core() {
    let conf = read("tauri.conf.json");
    let mut ctx = mock_context(noop_assets());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    ctx.config_mut().identifier = format!("gg.ludix.test.demo{}x{nanos}", std::process::id());
    ctx.config_mut()
        .plugins
        .0
        .insert("updater".into(), conf["plugins"]["updater"].clone());
    let app = ludix_launcher::with_plugins(mock_builder(), baked())
        .build(ctx)
        .unwrap();
    let data = app.path().app_data_dir().unwrap();
    let ids: Vec<String> = app.ludix().games().into_iter().map(|g| g.id).collect();
    let _ = std::fs::remove_dir_all(data);
    assert_eq!(ids, ["alpha", "beta"]);
}

fn permissions() -> Vec<String> {
    read("capabilities/default.json")["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect()
}

/// Page script must not start games itself: the core's `play` builds the argv. `ludix:default`
/// is not granted either, so the list stays explicit.
#[test]
fn capabilities_have_no_plugin_launch() {
    let perms = permissions();
    for p in ["ludix:allow-launch", "ludix:default"] {
        assert!(!perms.iter().any(|x| x == p), "{p} granted: {perms:?}");
    }
    assert!(!perms.iter().any(|p| p.contains("register")), "{perms:?}");
    assert!(!perms.iter().any(|p| p.starts_with("opener:")), "{perms:?}");
    assert!(
        !perms.iter().any(|p| p.starts_with("updater:")),
        "{perms:?}"
    );
}

/// Exactly the capability the launcher core documents for a page built with the kit.
#[test]
fn capabilities_grant_what_the_kit_uses() {
    let mut perms = permissions();
    perms.sort();
    let mut want = [
        "core:default",
        "core:window:allow-start-dragging",
        "core:window:allow-internal-toggle-maximize",
        "core:window:allow-minimize",
        "core:window:allow-toggle-maximize",
        "core:window:allow-close",
        "ludix-launcher:default",
        "ludix:allow-games",
        "ludix:allow-status",
        "ludix:allow-check",
        "ludix:allow-update",
        "ludix:allow-verify",
        "ludix:allow-repair",
        "ludix:allow-cancel",
        "ludix:allow-launcher-check",
        "ludix:allow-launcher-install",
        "dialog:allow-open",
        "process:allow-restart",
    ];
    want.sort();
    assert_eq!(perms, want);
}
