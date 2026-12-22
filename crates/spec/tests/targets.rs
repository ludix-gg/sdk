//! Fixed game args, registry keys and settings targets in the template checks, `check_values_with_games` (a look's
//! games) and `resolve` (a build config's `system.games`). Ported from `templates/tests/test_targets.py`; the pure
//! settings rules run over `spec/vectors/targets.json` in `ludix-launcher`'s `tests/vectors.rs`.

use ludix_spec::template::{check_template, check_values_with_games, resolve, Issue};
use serde_json::{json, Value};
use std::path::Path;

fn spec(rel: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec")
        .join(rel);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn template() -> Value {
    spec("templates/valid/settings-targets.json")
}

fn pm(issues: &[Issue]) -> Vec<(String, String)> {
    issues
        .iter()
        .map(|i| (i.path.clone(), i.message.clone()))
        .collect()
}

/// `option` as the default of the template's `launchOptions` option.
fn with_option(option: &Value) -> Value {
    let mut t = template();
    t["options"][1]["default"] = json!([option]);
    t
}

#[test]
fn option_vectors_valid_pass_the_template_check() {
    for o in spec("vectors/targets.json")["option"]["valid"]
        .as_array()
        .unwrap()
    {
        assert_eq!(pm(&check_template(&with_option(o))), [], "{o}");
    }
}

#[test]
fn option_vectors_invalid_fail_the_template_check() {
    for c in spec("vectors/targets.json")["option"]["invalid"]
        .as_array()
        .unwrap()
    {
        let want = (
            format!("/options/1/default/0{}", c["path"].as_str().unwrap()),
            c["message"].as_str().unwrap().to_string(),
        );
        let got = pm(&check_template(&with_option(&c["option"])));
        assert!(got.contains(&want), "{c}: {got:?}");
    }
}

#[test]
fn look_save_checks_args_registry_key_and_targets() {
    let t = template();
    let dir = tempfile::tempdir().unwrap();
    let values = json!({ "serverName": "X" });
    let good = [
        json!({ "id": "main", "args": ["connect", "/p11901", "{language}"], "registryKey": r"Studio\Game" }),
    ];
    assert_eq!(
        pm(&check_values_with_games(&t, &values, &good, dir.path())),
        []
    );
    let bad = [
        json!({ "id": "main", "args": ["connect", "{language}", "{nope}", "{"], "registryKey": "Microsoft" }),
    ];
    assert_eq!(
        pm(&check_values_with_games(&t, &values, &bad, dir.path())),
        [
            (
                "/games/0/args/2".to_string(),
                "unknown setting \"nope\"".to_string()
            ),
            ("/games/0/args/3".to_string(), "unmatched brace".to_string()),
            (
                "/games/0/registryKey".to_string(),
                "\"Microsoft\" is reserved for Windows or Ludix".to_string()
            ),
        ]
    );
    // The template's text option writes to the registry: the game needs a key. null (no key) counts as absent.
    for g in [
        json!({ "id": "main" }),
        json!({ "id": "main", "registryKey": null }),
    ] {
        assert_eq!(
            pm(&check_values_with_games(&t, &values, &[g], dir.path())),
            [(
                "/values/launchOptions/2/target".to_string(),
                "the game has no registry key".to_string()
            )]
        );
    }
}

#[test]
fn games_give_the_per_game_ids() {
    let t = spec("templates/valid/realms-like.json");
    let dir = tempfile::tempdir().unwrap();
    let values = json!({ "serverName": "X", "games": { "aurora": {}, "vega": {} } });
    let games = [json!({ "id": "aurora" })];
    let got: Vec<String> = check_values_with_games(&t, &values, &games, dir.path())
        .into_iter()
        .map(|i| i.path)
        .collect();
    assert!(
        got.iter().any(|p| p.starts_with("/values/games")),
        "{got:?}"
    );
}

#[test]
fn build_checks_system_games() {
    let root = tempfile::tempdir().unwrap();
    let (tpl, cfg) = (root.path().join("tpl"), root.path().join("config.json"));
    std::fs::create_dir(&tpl).unwrap();
    std::fs::write(tpl.join("template.json"), template().to_string()).unwrap();
    let mut config = json!({
        "template": { "id": "settings-targets", "version": "0.1.0" },
        "values": { "serverName": "My Server" },
        "system": {
            "cdn": "https://cdn.example.com",
            "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                        "exe": "game.exe", "installDir": "Game", "args": ["connect", "{language}", "{ghost}"] }],
            "launcher": { "project": "p1", "channel": "stable" }
        }
    });
    let run = |c: &Value| {
        std::fs::write(&cfg, c.to_string()).unwrap();
        resolve(&tpl, &cfg)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.path)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run(&config),
        ["/system/games/0/args/2", "/values/launchOptions/2/target"]
    );
    let g = &mut config["system"]["games"][0];
    g["args"] = json!(["connect", "{language}"]);
    g["registryKey"] = json!(r"Studio\Game");
    assert_eq!(run(&config), Vec::<String>::new());
}

#[test]
fn look_save_checks_channel_values() {
    let t = template();
    let dir = tempfile::tempdir().unwrap();
    let values = json!({ "serverName": "X" });
    let key = r"Studio\Game";
    let good = [json!({
        "id": "main", "registryKey": key,
        "args": ["--server={channel.server}", "{language}"],
        "launchVars": [{ "key": "server", "default": "live.example.com" }]
    })];
    assert_eq!(
        pm(&check_values_with_games(&t, &values, &good, dir.path())),
        []
    );
    let bad = [json!({
        "id": "main", "registryKey": key,
        "args": ["{channel.server}", "{channel.nope}"],
        "launchVars": [{ "key": "server", "default": "a\nb" }, { "key": "server", "default": "" }, { "key": 5 }]
    })];
    assert_eq!(
        pm(&check_values_with_games(&t, &values, &bad, dir.path())),
        [
            (
                "/games/0/launchVars/0/default".to_string(),
                "must be at most 200 characters with no control characters".to_string()
            ),
            (
                "/games/0/launchVars/1/key".to_string(),
                "duplicate key".to_string()
            ),
            (
                "/games/0/launchVars/2/key".to_string(),
                "must be 1-64 letters, digits, underscores or hyphens, starting with a letter"
                    .to_string()
            ),
            (
                "/games/0/args/1".to_string(),
                "unknown channel value \"nope\"".to_string()
            ),
        ]
    );
}

#[test]
fn build_checks_channel_values() {
    let root = tempfile::tempdir().unwrap();
    let (tpl, cfg) = (root.path().join("tpl"), root.path().join("config.json"));
    std::fs::create_dir(&tpl).unwrap();
    std::fs::write(tpl.join("template.json"), template().to_string()).unwrap();
    let mut config = json!({
        "template": { "id": "settings-targets", "version": "0.1.0" },
        "values": { "serverName": "My Server" },
        "system": {
            "cdn": "https://cdn.example.com",
            "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                        "exe": "game.exe", "installDir": "Game", "registryKey": r"Studio\Game",
                        "args": ["--server={channel.server}", "{channel.ghost}"],
                        "launchVars": [{ "key": "server", "default": "live.example.com" }] }],
            "launcher": { "project": "p1", "channel": "stable" }
        }
    });
    let run = |c: &Value| {
        std::fs::write(&cfg, c.to_string()).unwrap();
        resolve(&tpl, &cfg)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.path)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(&config), ["/system/games/0/args/1"]);
    let g = &mut config["system"]["games"][0];
    g["args"] = json!(["--server={channel.server}"]);
    assert_eq!(run(&config), Vec::<String>::new());
    // A bad key is reported, and the placeholder naming it is then unknown.
    config["system"]["games"][0]["launchVars"][0]["key"] = json!("has.dot");
    assert_eq!(
        run(&config),
        ["/system/games/0/launchVars/0/key", "/system/games/0/args/0"]
    );
}
