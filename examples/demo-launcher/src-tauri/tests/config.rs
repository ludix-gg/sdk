//! The shipped configuration: secure, valid, and loadable by the plugin as the app would.
//! Needs no frontend build and no network.

use serde_json::Value;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_ludix::LudixExt;

fn read(rel: &str) -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// https CDN, no insecure updater transport, two launchable games and a launcher channel.
#[test]
fn shipped_config_is_secure() {
    let conf = read("tauri.conf.json");
    let plugins = &conf["plugins"];
    let ludix: tauri_plugin_ludix::config::Config =
        serde_json::from_value(plugins["ludix"].clone()).unwrap();
    assert_eq!(ludix.cdn.scheme(), "https");
    assert_eq!(ludix.games.len(), 2);
    assert!(ludix.launcher.is_some());
    assert!(ludix.games.iter().all(|g| g.launch.is_some()));
    let updater = plugins["updater"].as_object().unwrap();
    assert!(updater["pubkey"].as_str().is_some_and(|k| !k.is_empty()));
    assert!(updater
        .get("dangerousInsecureTransportProtocol")
        .is_none_or(|v| v == &Value::Bool(false)));
    assert_eq!(conf["build"]["devUrl"], "http://localhost:5174");
}

/// The app's own plugin registration accepts the shipped `plugins` section (valid keys and
/// install dirs), exactly as `run()` would at startup.
#[test]
fn shipped_plugin_config_loads() {
    let conf = read("tauri.conf.json");
    let mut ctx = mock_context(noop_assets());
    for name in ["ludix", "updater"] {
        ctx.config_mut()
            .plugins
            .0
            .insert(name.into(), conf["plugins"][name].clone());
    }
    let app = demo_launcher_lib::with_plugins(mock_builder(), tauri_plugin_ludix::init())
        .build(ctx)
        .unwrap();
    let ids: Vec<String> = app.ludix().games().into_iter().map(|g| g.id).collect();
    assert_eq!(ids, ["alpha", "beta"]);
}

#[test]
fn capabilities_grant_what_the_page_uses_and_not_register() {
    let cap = read("capabilities/default.json");
    let perms: Vec<&str> = cap["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for p in [
        "core:default",
        "ludix:default",
        "ludix:allow-launch",
        "process:allow-restart",
    ] {
        assert!(perms.contains(&p), "missing {p}: {perms:?}");
    }
    assert!(!perms.iter().any(|p| p.contains("register")), "{perms:?}");
    // The ludix plugin drives the updater from Rust; the page needs no updater command.
    assert!(
        !perms.iter().any(|p| p.starts_with("updater:")),
        "{perms:?}"
    );
}
