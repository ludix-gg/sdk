use ludix_launcher::args::{build_args, Choices};
use ludix_launcher::spec::{BakedConfig, LaunchOption};
use ludix_launcher::PluginConfig;
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("fixtures/launcher.config.json");

fn fixture_value() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn parse_value(v: &Value) -> Result<BakedConfig, ludix_launcher::spec::SpecError> {
    BakedConfig::parse(&serde_json::to_string(v).unwrap())
}

#[test]
fn baked_parses_fixture() {
    let b = BakedConfig::parse(FIXTURE).unwrap();
    assert_eq!(b.template.as_ref().unwrap().id, "hero");
    assert_eq!(b.system.cdn.as_str(), "https://cdn.ludix.gg/");
    assert_eq!(b.game_ids(), ["main", "tools"]);
    assert_eq!(b.first_game_id(), "main");
    assert_eq!(b.system.games[1].install_dir, "{localData}/tools");
    assert_eq!(b.system.launcher.project, "prj_launcher");
    assert_eq!(b.values["serverName"], "Fixture Realm");
    assert_eq!(b.launch_options.len(), 3);
    assert!(matches!(
        &b.launch_options[2],
        LaunchOption::Text { max_length: 64, .. }
    ));
    assert_eq!(
        build_args(&b.launch_options, &Choices::new()).unwrap(),
        ["-quality", "high", "-connect", "play.example.com"]
    );

    let c = b.plugin_config();
    assert_eq!(c.cdn.as_str(), "https://cdn.ludix.gg/");
    let l = c.launcher.unwrap();
    assert_eq!(
        (l.project.as_str(), l.channel.as_str()),
        ("prj_launcher", "live")
    );
    assert_eq!(c.games.len(), 2);
    let main = &c.games[0];
    assert_eq!(
        (
            main.id.as_str(),
            main.project.as_str(),
            main.public_key.as_str()
        ),
        ("main", "prj_main", "PUBKEY-MAIN-SHOULD-NOT-LEAK")
    );
    assert_eq!(main.install_dir, "game");
    let launch = main.launch.as_ref().unwrap();
    assert_eq!(launch.exe, "bin/game.exe");
    assert!(launch.args.is_empty() && launch.allow_extra_args && launch.cwd.is_none());
    let tools = &c.games[1];
    assert_eq!(tools.channel, "beta");
    assert!(!tools.launch.as_ref().unwrap().allow_extra_args);
}

#[test]
fn public_config_has_no_keys() {
    let b = BakedConfig::parse(FIXTURE).unwrap();
    let v = serde_json::to_value(b.public_config("1.2.3")).unwrap();
    let text = v.to_string();
    for banned in [
        "publicKey",
        "updaterPubkey",
        "SHOULD-NOT-LEAK",
        "prj_main",
        "prj_launcher",
    ] {
        assert!(
            !text.contains(banned),
            "public config leaks {banned:?}: {text}"
        );
    }
    assert_eq!(v["launcherVersion"], "1.2.3");
    // The CDN origin is deliberately public (the page checks news images against it).
    assert_eq!(v["cdn"], "https://cdn.ludix.gg");
    assert_eq!(v["games"], json!([{ "id": "main" }, { "id": "tools" }]));
    assert_eq!(v["values"]["statusUrl"], "https://status.example.com/api");
    assert_eq!(v["template"], json!({ "id": "hero", "version": "1.0.0" }));
    assert_eq!(v["launchOptions"][1]["kind"], "select");
    assert_eq!(
        v["launchOptions"][2]["argTemplate"],
        json!(["-connect", "{value}"])
    );
}

#[test]
fn baked_without_launch_options_is_valid() {
    let mut v = fixture_value();
    v.as_object_mut().unwrap().remove("launchOptions");
    assert!(parse_value(&v).unwrap().launch_options.is_empty());
}

#[test]
fn bad_pattern_fails_at_startup() {
    let mut v = fixture_value();
    v["launchOptions"][2]["pattern"] = json!("[a-z");
    let err = parse_value(&v).unwrap_err().to_string();
    assert!(
        err.contains("\"server\"") && err.contains("pattern"),
        "{err}"
    );
}

type Mutation = Box<dyn Fn(&mut Value)>;

#[test]
fn invalid_configs_rejected() {
    let cases: Vec<(&str, Mutation)> = vec![
        ("no games", Box::new(|v| v["system"]["games"] = json!([]))),
        (
            "duplicate game",
            Box::new(|v| {
                let g = v["system"]["games"][0].clone();
                v["system"]["games"][1] = g;
            }),
        ),
        (
            "duplicate option id",
            Box::new(|v| v["launchOptions"][1]["id"] = json!("windowed")),
        ),
        (
            "select default not a choice",
            Box::new(|v| v["launchOptions"][1]["default"] = json!("ultra")),
        ),
        (
            "text default fails pattern",
            Box::new(|v| v["launchOptions"][2]["default"] = json!("UPPER")),
        ),
        (
            "two value holes",
            Box::new(|v| v["launchOptions"][2]["argTemplate"] = json!(["{value}", "{value}"])),
        ),
        (
            "no value hole",
            Box::new(|v| v["launchOptions"][2]["argTemplate"] = json!(["-connect"])),
        ),
        (
            "unknown kind",
            Box::new(|v| v["launchOptions"][0]["kind"] = json!("slider")),
        ),
        (
            "unknown field",
            Box::new(|v| v["launchOptions"][0]["shell"] = json!("cmd")),
        ),
        ("missing system", Box::new(|v| v["system"] = json!(null))),
        (
            "eleven options",
            Box::new(|v| {
                let opts: Vec<Value> = (0..11)
                    .map(|i| {
                        json!({ "id": format!("o{i}"), "label": "x", "kind": "checkbox",
                                "argsOn": [], "default": false })
                    })
                    .collect();
                v["launchOptions"] = json!(opts);
            }),
        ),
    ];
    for (name, mutate) in cases {
        let mut v = fixture_value();
        mutate(&mut v);
        assert!(parse_value(&v).is_err(), "{name} should be rejected");
    }
}

#[test]
fn check_lists_every_problem_with_its_pointer() {
    let mut v = fixture_value();
    v["launchOptions"][2]["pattern"] = json!("[[a-z]+");
    v["values"]["statusUrl"] = json!("file:///C:/x");
    let issues = BakedConfig::check(&v.to_string()).unwrap_err();
    let paths: Vec<&str> = issues.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        ["/values/statusUrl", "/launchOptions/2"],
        "{issues:?}"
    );
    assert!(issues[1].to_string().starts_with("/launchOptions/2: "));
}

#[test]
fn hostname_pattern_and_status_url_are_accepted() {
    let mut v = fixture_value();
    v["launchOptions"][2]["pattern"] = json!(r"[\w.-]{1,253}");
    v["launchOptions"][2]["maxLength"] = json!(200);
    v["values"]["statusUrl"] = json!("https://status.example.com/s.json");
    let baked = BakedConfig::check(&v.to_string()).unwrap();
    assert_eq!(
        baked.status_url().unwrap().as_str(),
        "https://status.example.com/s.json"
    );
}
