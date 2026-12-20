//! The values checks and `resolve`, ported from the kit's `templates/tests/test_validate.py`.

use image::{GrayImage, ImageFormat, RgbImage};
use ludix_spec::template::{
    check_values, is_reserved_name, resolve, sanitise_product_name, Issue, Resolved, Source,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn spec_fixture(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/templates/valid")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn make(path: &Path, (w, h): (u32, u32), fmt: ImageFormat) -> PathBuf {
    RgbImage::from_pixel(w, h, image::Rgb([10, 20, 30]))
        .save_with_format(path, fmt)
        .unwrap();
    path.to_path_buf()
}

fn png(path: &Path, size: (u32, u32)) -> PathBuf {
    make(path, size, ImageFormat::Png)
}

fn paths(issues: &[Issue]) -> Vec<String> {
    issues.iter().map(|i| i.path.clone()).collect()
}

fn sorted(issues: &[Issue]) -> Vec<String> {
    let mut p = paths(issues);
    p.sort();
    p.dedup();
    p
}

/// A template dir and a config dir in a temp dir, with a valid baseline (the kit's `conftest.Env`).
struct Env {
    root: TempDir,
    template: Value,
    config: Value,
}

impl Env {
    fn new() -> Env {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("tpl")).unwrap();
        std::fs::create_dir(root.path().join("cfg")).unwrap();
        let env = Env {
            root,
            template: spec_fixture("hero-like.json"),
            config: json!({
                "template": { "id": "hero", "version": "1.0.0" },
                "values": { "serverName": "My Server", "appIcon": "icon.png" },
                "system": {
                    "cdn": "https://cdn.example.com",
                    "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                                "exe": "game.exe", "installDir": "Game" }],
                    "launcher": { "project": "p1", "channel": "stable" }
                }
            }),
        };
        png(&env.cfg().join("icon.png"), (256, 256));
        env
    }

    fn cfg(&self) -> PathBuf {
        self.root.path().join("cfg")
    }

    fn values(&mut self) -> &mut Value {
        &mut self.config["values"]
    }

    fn option(&mut self, key: &str) -> &mut Value {
        self.template["options"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["key"] == key)
            .unwrap()
    }

    fn run(&self) -> Result<Resolved, Vec<Issue>> {
        let tpl = self.root.path().join("tpl");
        std::fs::write(tpl.join("template.json"), self.template.to_string()).unwrap();
        let cfg = self.cfg().join("config.json");
        std::fs::write(&cfg, self.config.to_string()).unwrap();
        resolve(&tpl, &cfg)
    }

    fn issues(&self) -> Vec<Issue> {
        self.run().err().unwrap_or_default()
    }

    fn realms(mut self) -> Env {
        self.template = spec_fixture("realms-like.json");
        self.config["template"] = json!({ "id": "realms", "version": "1.0.0" });
        let g = self.config["system"]["games"][0].clone();
        let mut vega = g.clone();
        vega["id"] = json!("vega");
        vega["project"] = json!("p2");
        let mut aurora = g;
        aurora["id"] = json!("aurora");
        self.config["system"]["games"] = json!([aurora, vega]);
        std::fs::create_dir(self.cfg().join("aurora")).unwrap();
        png(&self.cfg().join("aurora/bg.png"), (1280, 720));
        png(&self.cfg().join("aurora/emblem.png"), (256, 256));
        self.config["values"] = json!({
            "serverName": "Realms",
            "appIcon": "icon.png",
            "games": {
                "aurora": { "name": "Aurora Online", "background": "aurora/bg.png", "emblem": "aurora/emblem.png" },
                "vega": {
                    "name": "Vega Rift",
                    "accent": "#00ccff",
                    "launchOptions": [
                        { "id": "fast", "label": "Fast", "kind": "checkbox", "argsOn": ["-fast"], "default": true }
                    ]
                }
            }
        });
        self
    }
}

fn has(issues: &[Issue], path: &str) -> bool {
    issues.iter().any(|i| i.path == path)
}

#[test]
fn valid_baseline() {
    let res = Env::new().run().unwrap();
    assert_eq!(res.product_name, "My Server");
    assert_eq!(res.values["accent"], "#ff8800");
    assert_eq!(res.values["language"], "en");
    assert_eq!(res.values["launchOptions"].as_array().unwrap().len(), 3);
    assert!(res.image_paths["appIcon"].is_absolute());
    assert!(res.config_path.is_absolute() && res.config_path.ends_with("config.json"));
    assert_eq!(res.system["cdn"], "https://cdn.example.com");
}

#[test]
fn unknown_key_and_missing_required() {
    let mut env = Env::new();
    env.values()["nope"] = json!(1);
    assert!(has(&env.issues(), "/values/nope"));
    let mut env = Env::new();
    env.values().as_object_mut().unwrap().remove("appIcon");
    assert!(has(&env.issues(), "/values/appIcon"));
}

#[test]
fn missing_template_ref_and_mismatch() {
    let mut env = Env::new();
    env.config.as_object_mut().unwrap().remove("template");
    assert!(has(&env.issues(), "/template"));
    env.config["template"] = json!({ "id": "other", "version": "1.0.0" });
    assert!(has(&env.issues(), "/template/id"));
    env.config["template"] = json!({ "id": "hero", "version": "9.0.0" });
    assert!(has(&env.issues(), "/template/version"));
}

#[test]
fn color_and_url_values() {
    for (val, ok) in [
        ("#8b5cf6", true),
        ("8b5cf6", false),
        ("#ggg", false),
        ("#8b5cf6\n", false),
    ] {
        let mut env = Env::new();
        env.values()["accent"] = json!(val);
        assert_eq!(!has(&env.issues(), "/values/accent"), ok, "{val:?}");
    }
    for (url, ok) in [
        ("https://example.com/s", true),
        ("http://example.com", true),
        ("file:///etc/passwd", false),
        ("javascript:alert(1)", false),
        ("https://example.com\n", false),
    ] {
        let mut env = Env::new();
        env.values()["statusUrl"] = json!(url);
        assert_eq!(!has(&env.issues(), "/values/statusUrl"), ok, "{url:?}");
    }
    let mut env = Env::new();
    env.values()["links"] = json!([{ "label": "x", "url": "file:///c:/x" }]);
    assert!(has(&env.issues(), "/values/links/0/url"));
    let mut env = Env::new();
    env.config["system"]["cdn"] = json!("ftp://x");
    assert!(env
        .issues()
        .iter()
        .any(|i| i.path.starts_with("/system/cdn")));
}

#[test]
fn image_size_limit() {
    let mut env = Env::new();
    env.option("logo")["maxBytes"] = json!(100);
    png(&env.cfg().join("logo.png"), (256, 256));
    env.values()["logo"] = json!("logo.png");
    let issues = env.issues();
    assert!(has(&issues, "/values/logo"));
    assert!(issues.iter().any(|i| i.message.contains("bytes")));
}

#[test]
fn image_pixels_limit() {
    let mut env = Env::new();
    GrayImage::new(6000, 5000)
        .save_with_format(env.cfg().join("big.png"), ImageFormat::Png)
        .unwrap();
    let opt = env.option("logo");
    opt["maxBytes"] = json!(20971520);
    opt.as_object_mut().unwrap().remove("maxWidth");
    opt.as_object_mut().unwrap().remove("maxHeight");
    env.values()["logo"] = json!("big.png");
    let issues = env.issues();
    assert!(has(&issues, "/values/logo"));
    assert!(
        issues.iter().any(|i| i.message.contains("pixel")),
        "{issues:?}"
    );
}

#[test]
fn image_magic_mismatch() {
    for kind in ["jpeg", "text", "gif", "truncated"] {
        let mut env = Env::new();
        let f = env.cfg().join("logo.png");
        match kind {
            "jpeg" => {
                make(&f, (256, 256), ImageFormat::Jpeg);
            }
            "gif" => std::fs::write(&f, b"GIF89a\x01\x00\x01\x00\x00\x00\x00;").unwrap(),
            "truncated" => {
                png(&f, (256, 256));
                let bytes = std::fs::read(&f).unwrap();
                std::fs::write(&f, &bytes[..bytes.len() / 2]).unwrap();
            }
            _ => std::fs::write(&f, "not an image at all").unwrap(),
        }
        env.values()["logo"] = json!("logo.png"); // logo accepts png/webp only
        assert!(has(&env.issues(), "/values/logo"), "{kind}");
    }
}

#[test]
fn image_format_by_magic_not_extension() {
    // A JPEG named .png is fine where jpeg is accepted: the bytes decide.
    let mut env = Env::new();
    make(&env.cfg().join("bg.png"), (1280, 720), ImageFormat::Jpeg);
    env.values()["background"] = json!("bg.png");
    assert_eq!(env.issues(), []);
    // A WebP is read as WebP.
    let mut env = Env::new();
    make(&env.cfg().join("logo.webp"), (256, 256), ImageFormat::WebP);
    env.values()["logo"] = json!("logo.webp");
    assert_eq!(env.issues(), []);
}

#[test]
fn image_dimensions_and_missing_file() {
    let mut env = Env::new();
    png(&env.cfg().join("small.png"), (64, 64));
    env.values()["logo"] = json!("small.png"); // minWidth 128
    env.values()["background"] = json!("absent.png");
    let issues = env.issues();
    assert!(has(&issues, "/values/logo"));
    assert!(has(&issues, "/values/background"));
}

#[test]
fn image_path_must_stay_inside_config_dir() {
    for rel in ["../outside.png", "sub/../../outside.png"] {
        let mut env = Env::new();
        png(&env.root.path().join("outside.png"), (256, 256));
        env.values()["logo"] = json!(rel);
        assert_eq!(paths(&env.issues()), ["/values/logo"], "{rel}");
    }
    let mut env = Env::new();
    let abs = png(&env.root.path().join("outside.png"), (256, 256));
    for rel in [abs.to_str().unwrap(), "/etc/x.png", "\\x.png", "C:x.png"] {
        env.values()["logo"] = json!(rel);
        let issues = env.issues();
        assert_eq!(paths(&issues), ["/values/logo"], "{rel}");
        assert!(issues[0].message.contains("relative"), "{rel}: {issues:?}");
    }
    let mut env = Env::new();
    env.values()["appIcon"] = json!("icon\u{0}.png");
    assert!(has(&env.issues(), "/values/appIcon"));
}

#[test]
fn icon_square_256_png() {
    let env = Env::new();
    let icon = env.cfg().join("icon.png");
    png(&icon, (300, 256));
    assert!(has(&env.issues(), "/values/appIcon"));
    png(&icon, (128, 128));
    assert!(has(&env.issues(), "/values/appIcon"));
    make(&icon, (256, 256), ImageFormat::Jpeg);
    assert!(has(&env.issues(), "/values/appIcon")); // icon must be PNG
    png(&icon, (512, 512));
    assert_eq!(env.issues(), []);
}

#[test]
fn list_and_launch_option_limits() {
    let mut env = Env::new();
    let links: Vec<Value> = (0..6)
        .map(|i| json!({ "label": i.to_string(), "url": "https://e.com" }))
        .collect();
    env.values()["links"] = json!(links);
    assert!(has(&env.issues(), "/values/links"));
    env.values()["links"] = json!(links[..5]);
    assert_eq!(env.issues(), []);

    let lo = |i: usize| json!({ "id": format!("o{i}"), "label": "L", "kind": "checkbox", "argsOn": ["-x"], "default": false });
    let mut env = Env::new();
    env.values()["launchOptions"] = json!((0..11).map(lo).collect::<Vec<_>>());
    assert!(has(&env.issues(), "/values/launchOptions"));
    env.values()["launchOptions"] = json!((0..10).map(lo).collect::<Vec<_>>());
    assert_eq!(env.issues(), []);

    let mut env = Env::new();
    env.values()["launchOptions"] = json!([
        lo(1),
        lo(1),
        { "id": "s", "label": "S", "kind": "select", "choices": [{ "id": "a", "label": "A", "args": [] }], "default": "zz" },
        { "id": "t", "label": "T", "kind": "text", "argTemplate": ["-c", "{value}"],
          "pattern": "[a-z]+", "maxLength": 10, "default": "abc1" },
        { "id": "bad", "label": "B", "kind": "checkbox", "argsOn": [], "default": false, "extra": 1 }
    ]);
    let p = paths(&env.issues());
    for want in [
        "/values/launchOptions/1/id",
        "/values/launchOptions/2/default",
        "/values/launchOptions/3/default",
    ] {
        assert!(p.iter().any(|x| x == want), "{want}: {p:?}");
    }
    assert!(
        p.iter().any(|x| x.starts_with("/values/launchOptions/4")),
        "{p:?}"
    );
}

#[test]
fn redos_default_reports_quickly() {
    let mut env = Env::new();
    env.values()["launchOptions"] = json!([{ "id": "t", "label": "T", "kind": "text", "argTemplate": ["-c", "{value}"],
        "pattern": "(a+)+b", "maxLength": 200, "default": format!("{}c", "a".repeat(199)) }]);
    let start = std::time::Instant::now();
    let issues = env.issues();
    assert!(start.elapsed().as_secs_f64() < 1.0);
    assert!(has(&issues, "/values/launchOptions/0/pattern"));
}

#[test]
fn text_select_bool() {
    let mut env = Env::new();
    env.values()["serverName"] = json!("x".repeat(41));
    assert!(has(&env.issues(), "/values/serverName"));
    let mut env = Env::new();
    env.values()["serverName"] = json!("é".repeat(40)); // characters, not bytes
    assert_eq!(env.issues(), []);
    let mut env = Env::new();
    env.values()["language"] = json!("fr");
    env.values()["showNews"] = json!("yes");
    assert_eq!(
        sorted(&env.issues()),
        ["/values/language", "/values/showNews"]
    );
}

#[test]
fn server_name_sanitised() {
    for (raw, out) in [
        ("My<Game>:.", "MyGame"),
        ("  Cool/Game\\|?*  ", "CoolGame"),
        ("A.B.", "A.B"),
        ("My Server", "My Server"),
        ("Aurora: Online?", "Aurora Online"),
    ] {
        assert_eq!(sanitise_product_name(raw), out);
        let mut env = Env::new();
        env.values()["serverName"] = json!(raw);
        assert_eq!(env.run().unwrap().product_name, out);
    }
    for raw in ["<>:.", "...", "   ", "CON", "con.txt", "LPT9"] {
        let mut env = Env::new();
        env.values()["serverName"] = json!(raw);
        assert_eq!(sorted(&env.issues()), ["/values/serverName"], "{raw:?}");
    }
    assert!(is_reserved_name("CON"));
    assert!(is_reserved_name("aux.log"));
    assert!(!is_reserved_name("CONSOLE"));
}

#[test]
fn collects_all_errors() {
    let mut env = Env::new();
    env.values()["accent"] = json!("red");
    env.values()["statusUrl"] = json!("javascript:1");
    env.values()["nope"] = json!(true);
    let issues = env.issues();
    assert_eq!(
        sorted(&issues),
        ["/values/accent", "/values/nope", "/values/statusUrl"]
    );
    assert!(issues.iter().all(|i| i.source == Source::Config));

    let mut env = Env::new();
    env.config["system"]["games"] = json!([]);
    env.values()["accent"] = json!("red");
    let p = paths(&env.issues());
    assert!(
        p.contains(&"/system/games".to_string()) && p.contains(&"/values/accent".to_string()),
        "{p:?}"
    );

    let mut env = Env::new();
    let g = env.config["system"]["games"][0].clone();
    env.config["system"]["games"]
        .as_array_mut()
        .unwrap()
        .push(g);
    assert!(has(&env.issues(), "/system/games/1/id"));

    let mut env = Env::new();
    env.template["options"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "key": "serverName", "type": "bool", "label": "dup" }));
    assert!(env.issues().iter().any(|i| i.source == Source::Template));
}

#[test]
fn unreadable_files_are_issues() {
    let env = Env::new();
    let tpl = env.root.path().join("tpl");
    let missing = resolve(&tpl, &env.cfg().join("config.json")).unwrap_err();
    assert!(missing
        .iter()
        .any(|i| i.source == Source::Template && i.message.contains("not found")));
    assert!(missing
        .iter()
        .any(|i| i.source == Source::Config && i.message.contains("not found")));
    std::fs::write(tpl.join("template.json"), "{oops").unwrap();
    let bad = resolve(&tpl, &env.cfg().join("config.json")).unwrap_err();
    assert!(bad
        .iter()
        .any(|i| i.source == Source::Template && i.message.contains("not readable JSON")));
}

#[test]
fn template_needs_a_server_name_text_option() {
    let mut env = Env::new();
    env.option("serverName")["key"] = json!("title");
    env.values()["title"] = json!("My Server");
    env.values().as_object_mut().unwrap().remove("serverName");
    let issues = env.issues();
    assert!(
        issues
            .iter()
            .any(|i| i.source == Source::Template && i.path == "/options"),
        "{issues:?}"
    );
}

#[test]
fn per_game_values_resolve_with_item_defaults() {
    let res = Env::new().realms().run().unwrap();
    let (aurora, vega) = (&res.values["games"]["aurora"], &res.values["games"]["vega"]);
    assert_eq!(aurora["accent"], "#7c5cff");
    assert_eq!(vega["accent"], "#00ccff");
    assert_eq!(aurora["launchOptions"][0]["id"], "windowed");
    assert_eq!(vega["launchOptions"][0]["id"], "fast");
    assert!(res.image_paths["games/aurora/background"].ends_with("bg.png"));
    assert!(res.image_paths["games/aurora/emblem"].ends_with("emblem.png"));
    assert!(res.image_paths["appIcon"].ends_with("icon.png"));
}

#[test]
fn per_game_keys_equal_the_game_ids() {
    let mut env = Env::new().realms();
    let games = env.values()["games"].as_object_mut().unwrap();
    let vega = games.remove("vega").unwrap();
    games.insert("ghost".into(), vega);
    assert_eq!(
        sorted(&env.issues()),
        ["/values/games/ghost", "/values/games/vega"]
    );
}

#[test]
fn per_game_entries_are_checked_against_item() {
    let mut env = Env::new().realms();
    png(&env.cfg().join("small.png"), (100, 100));
    let g = &mut env.values()["games"];
    g["aurora"].as_object_mut().unwrap().remove("name");
    g["aurora"]["accent"] = json!("red");
    g["vega"]["nope"] = json!(1);
    let first = g["vega"]["launchOptions"][0].clone();
    g["vega"]["launchOptions"]
        .as_array_mut()
        .unwrap()
        .push(first);
    g["vega"]["background"] = json!("small.png");
    assert_eq!(
        sorted(&env.issues()),
        [
            "/values/games/aurora/accent",
            "/values/games/aurora/name",
            "/values/games/vega/background",
            "/values/games/vega/launchOptions/1/id",
            "/values/games/vega/nope",
        ]
    );
}

#[test]
fn per_game_value_required_and_object() {
    let mut env = Env::new().realms();
    env.values().as_object_mut().unwrap().remove("games");
    assert_eq!(paths(&env.issues()), ["/values/games"]);
    env.values()["games"] = json!([]);
    assert_eq!(paths(&env.issues()), ["/values/games"]);
    env.values()["games"] = json!({ "aurora": "x", "vega": { "name": "Vega" } });
    assert_eq!(paths(&env.issues()), ["/values/games/aurora"]);
}

#[test]
fn check_values_takes_the_game_ids() {
    let env = Env::new().realms();
    let (t, v, dir) = (&env.template, &env.config["values"], env.cfg());
    assert_eq!(check_values(t, v, Some(&["aurora", "vega"]), &dir), []);
    assert_eq!(
        paths(&check_values(t, v, Some(&["aurora"]), &dir)),
        ["/values/games/vega"]
    );
    // Without ids: keys only checked as game ids.
    assert_eq!(check_values(t, v, None, &dir), []);
    let mut bad = v.clone();
    bad["games"]["Bad Id"] = json!({ "name": "x" });
    assert_eq!(
        paths(&check_values(t, &bad, None, &dir)),
        ["/values/games/Bad Id"]
    );
    // A game id with a `/` is escaped in the pointer.
    let mut slash = v.clone();
    slash["games"]["a/b"] = json!({ "name": "x" });
    assert_eq!(
        paths(&check_values(t, &slash, None, &dir)),
        ["/values/games/a~1b"]
    );
}

#[test]
fn check_values_reports_paths_and_reserved_names() {
    let env = Env::new();
    let dir = env.cfg();
    let mut v = env.config["values"].clone();
    v["accent"] = json!("red");
    v["x"] = json!(1);
    assert_eq!(
        sorted(&check_values(&env.template, &v, None, &dir)),
        ["/values/accent", "/values/x"]
    );
    let mut v = env.config["values"].clone();
    v["serverName"] = json!("CON");
    assert_eq!(
        paths(&check_values(&env.template, &v, None, &dir)),
        ["/values/serverName"]
    );
    // An invalid template is reported, and values are not checked against it.
    let mut t = env.template.clone();
    t["sdk"] = json!(">>=x.y");
    assert!(check_values(&t, &v, None, &dir)
        .iter()
        .all(|i| i.source == Source::Template));
}

fn gradient() -> Value {
    json!({ "angle": 90, "stops": [{ "color": "#ff3366", "at": 0 }, { "color": "#6633ff", "at": 100 }] })
}

#[test]
fn gradient_values_top_level_and_per_game() {
    let mut env = Env::new();
    env.values()["accentGradient"] = gradient();
    assert!(env.issues().is_empty(), "{:?}", env.issues());
    env.values()["accentGradient"] = json!("#ff0000");
    let issues = env.issues();
    assert_eq!(paths(&issues), ["/values/accentGradient"]);
    assert_eq!(issues[0].message, "must be a gradient: {angle, stops}");

    let mut env = Env::new().realms();
    env.values()["games"]["aurora"]["accentGradient"] = gradient();
    assert!(env.issues().is_empty(), "{:?}", env.issues());
    let mut bad = gradient();
    bad["angle"] = json!(400);
    env.values()["games"]["vega"]["accentGradient"] = bad;
    let issues = env.issues();
    assert_eq!(paths(&issues), ["/values/games/vega/accentGradient/angle"]);
    assert_eq!(
        issues[0].message,
        "must be a whole number of degrees from 0 to 359"
    );
}

#[test]
fn gradient_option_has_no_default() {
    let t: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../spec/templates/invalid/gradient-default.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        paths(&ludix_spec::template::check_template(&t)),
        ["/options/0"]
    );
}

/// The config's key order is the order a launcher shows its games in, so `resolve` keeps it (as the kit's Python did).
#[test]
fn per_game_values_keep_the_config_s_order() {
    let env = Env::new().realms();
    let games = &env.config["values"]["games"];
    let raw = format!(
        r#""games":{{"vega":{},"aurora":{}}}"#,
        games["vega"], games["aurora"]
    );
    let mut config = env.config.clone();
    config["values"]["games"] = Value::Null;
    let text = config.to_string().replacen(r#""games":null"#, &raw, 1);
    let tpl = env.root.path().join("tpl");
    std::fs::write(tpl.join("template.json"), env.template.to_string()).unwrap();
    let cfg = env.cfg().join("config.json");
    std::fs::write(&cfg, text).unwrap();
    let res = resolve(&tpl, &cfg).unwrap();
    let keys: Vec<&String> = res.values["games"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["vega", "aurora"]);
}

/// `spec/vectors/winnames.json`, shared with the server's port (`server/app/winnames.py`).
#[test]
fn windows_name_vectors() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/vectors/winnames.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    for case in v["sanitise"].as_array().unwrap() {
        let (raw, out) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        assert_eq!(sanitise_product_name(raw), out, "{raw:?}");
    }
    for case in v["reserved"].as_array().unwrap() {
        let (name, want) = (case[0].as_str().unwrap(), case[1].as_bool().unwrap());
        assert_eq!(is_reserved_name(name), want, "{name:?}");
    }
}

#[test]
fn system_site_is_optional_and_https_like_cdn() {
    let site = |v: Value| {
        let mut env = Env::new();
        env.config["system"]["site"] = v;
        env.issues()
            .into_iter()
            .filter(|i| i.path.starts_with("/system/site"))
            .count()
    };
    assert_eq!(Env::new().issues().len(), 0);
    for ok in [
        "https://ludix.dev.example",
        "https://ludix.gg/",
        "http://localhost:5173",
    ] {
        assert_eq!(site(json!(ok)), 0, "{ok}");
    }
    for bad in [
        json!("http://ludix.gg"),
        json!("ftp://x"),
        json!("not a url"),
        json!(3),
    ] {
        assert!(site(bad.clone()) > 0, "{bad}");
    }
}
