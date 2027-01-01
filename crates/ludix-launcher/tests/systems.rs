//! Which system's build a launcher built on the core installs: this computer's, or the Windows build where the baked
//! game says `system: "windows"`.

use std::path::Path;
use std::sync::Arc;

use ludix_core::fetch::DirFetcher;
use ludix_core::sign::SigningKey;
use ludix_core::system::{Family, LINUX, MACOS, WINDOWS};
use ludix_core::testkit::{publish_systems, TestBuild};
use ludix_launcher::spec::BakedConfig;
use ludix_launcher::PluginConfig;
use serde_json::{json, Value};
use tauri::async_runtime::block_on;
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::App;
use tauri_plugin_ludix::LudixExt;

fn key() -> SigningKey {
    SigningKey::from_seed([9; 32])
}

fn publish(cdn: &Path, seq: u64, builds: &[(&str, &str)]) {
    let builds: Vec<TestBuild> = builds
        .iter()
        .map(|&(system, version)| TestBuild {
            system,
            version,
            files: &[("game.txt", b"game")],
            ..Default::default()
        })
        .collect();
    publish_systems(cdn, &key(), "prj_a", "live", seq, &builds);
}

/// A launcher whose one game is installed in `dir`, with `system` in its baked settings when given.
fn launcher(cdn: &Path, dir: &Path, system: Option<&str>) -> App<MockRuntime> {
    let mut game = json!({
        "id": "a", "project": "prj_a", "publicKey": key().public_b64(), "channel": "live",
        "exe": "game.exe", "installDir": dir.to_str().unwrap()
    });
    if let Some(system) = system {
        game["system"] = json!(system);
    }
    let baked = BakedConfig::check(
        &json!({ "system": {
            "cdn": "https://cdn.invalid", "games": [game], "launcher": { "project": "prj_l", "channel": "live" }
        } })
        .to_string(),
    )
    .unwrap();
    let cdn = cdn.to_path_buf();
    mock_builder()
        .plugin(tauri_plugin_ludix::init_with_config_and_fetcher(
            baked.plugin_config(),
            move |_, _| Arc::new(DirFetcher::new(cdn.clone())),
        ))
        .build(mock_context(noop_assets()))
        .unwrap()
}

fn update(app: &App<MockRuntime>) -> Value {
    serde_json::to_value(block_on(app.ludix().update("a", None, |_| {})).unwrap()).unwrap()
}

#[test]
fn a_game_with_system_windows_keeps_getting_the_windows_build() {
    let (cdn, dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = launcher(cdn.path(), &dir.path().join("a"), Some("windows"));
    publish(cdn.path(), 1, &[(WINDOWS, "1.0.0")]);
    assert_eq!(update(&app)["version"], "1.0.0");
    // Also once the game has builds for the other systems.
    let all = [(WINDOWS, "1.1.0"), (MACOS, "2.0.0"), (LINUX, "3.0.0")];
    publish(cdn.path(), 2, &all);
    assert_eq!(update(&app)["version"], "1.1.0");
}

#[test]
fn a_game_without_it_gets_the_build_for_this_computer() {
    let (cdn, dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = launcher(cdn.path(), &dir.path().join("a"), None);
    let own = Family::current().unwrap();
    publish(cdn.path(), 1, &[(WINDOWS, "1.0.0")]);
    let first = update(&app);
    if own == Family::Windows {
        assert_eq!(first["version"], "1.0.0");
    } else {
        assert_eq!(first["status"], "noBuild");
    }
    let all = [(WINDOWS, "1.1.0"), (MACOS, "2.0.0"), (LINUX, "3.0.0")];
    publish(cdn.path(), 2, &all);
    let version = match own {
        Family::Windows => "1.1.0",
        Family::Mac => "2.0.0",
        Family::Linux => "3.0.0",
    };
    assert_eq!(update(&app)["version"], version);
}
