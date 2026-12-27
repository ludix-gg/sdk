//! `ldx launcher check` and `ldx launcher check-template`: exit codes and output (the server's save check reads
//! `--json`).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn mini() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini-template")
}

fn ldx() -> Command {
    Command::cargo_bin("ldx").unwrap()
}

fn stdout(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn check_ok_config_exits_0_and_prints_nothing() {
    let o = ldx()
        .args(["launcher", "check"])
        .arg(mini())
        .arg("--config")
        .arg(mini().join("ok.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(stdout(&o), "");
}

#[test]
fn check_bad_config_exits_2_with_issue_lines() {
    let o = ldx()
        .args(["launcher", "check"])
        .arg(mini())
        .arg("--config")
        .arg(mini().join("bad.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(
        stderr(&o)
            .lines()
            .any(|l| l.starts_with("config:/values/serverName: ")),
        "{}",
        stderr(&o)
    );
    assert!(!stderr(&o).contains("error:"), "{}", stderr(&o));
}

#[test]
fn check_json_prints_issues_on_stdout() {
    let o = ldx()
        .args(["launcher", "check"])
        .arg(mini())
        .arg("--config")
        .arg(mini().join("bad.json"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    let issues = v["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i["path"] == "/values/serverName" && i["source"] == "config"),
        "{v}"
    );

    let o = ldx()
        .args(["launcher", "check"])
        .arg(mini())
        .arg("--config")
        .arg(mini().join("ok.json"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout(&o)).unwrap()["issues"],
        serde_json::json!([])
    );
}

/// A copy of the mini template whose `sdk` range is `range`.
fn with_sdk(range: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for f in ["ok.json", "icon.png", "logo.png"] {
        std::fs::copy(mini().join(f), d.path().join(f)).unwrap();
    }
    let mut t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(mini().join("template.json")).unwrap())
            .unwrap();
    t["sdk"] = range.into();
    std::fs::write(d.path().join("template.json"), t.to_string()).unwrap();
    d
}

/// The SDK's version: `[workspace.package].version` in the root Cargo.toml. ldx (ludix-cli) has its own version.
fn sdk_version() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let t: toml::Value = std::fs::read_to_string(root).unwrap().parse().unwrap();
    t["workspace"]["package"]["version"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn check_sdk_range_is_against_the_sdk_version_not_ldx_s() {
    let d = with_sdk(&format!("={}", sdk_version()));
    let o = ldx()
        .args(["launcher", "check"])
        .arg(d.path())
        .arg("--config")
        .arg(d.path().join("ok.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
}

#[test]
fn check_sdk_out_of_range_exits_3() {
    let d = with_sdk(">=99.0.0");
    let o = ldx()
        .args(["launcher", "check"])
        .arg(d.path())
        .arg("--config")
        .arg(d.path().join("ok.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(stderr(&o).contains(">=99.0.0"), "{}", stderr(&o));
    let o = ldx()
        .args(["launcher", "check"])
        .arg(d.path())
        .arg("--config")
        .arg(d.path().join("ok.json"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(3));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["issues"][0]["path"], "/sdk", "{v}");
}

#[test]
fn check_missing_config_exits_2() {
    let o = ldx()
        .args(["launcher", "check"])
        .arg(mini())
        .arg("--config")
        .arg(mini().join("absent.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(
        stderr(&o).contains("absent.json not found"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn check_template_valid_and_invalid() {
    let o = ldx()
        .args(["launcher", "check-template"])
        .arg(mini())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));

    let d = tempfile::tempdir().unwrap();
    let spec = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/templates/invalid/pergame-two-launch-options.json");
    std::fs::copy(spec, d.path().join("template.json")).unwrap();
    let o = ldx()
        .args(["launcher", "check-template"])
        .arg(d.path())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(
        stderr(&o)
            .lines()
            .any(|l| l.starts_with("template:/options/1/item/1: ")),
        "{}",
        stderr(&o)
    );
    let o = ldx()
        .args(["launcher", "check-template", "--json"])
        .arg(d.path())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["issues"][0]["source"], "template");
}

fn vector(kind: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/templates")
        .join(kind)
        .join(name)
}

/// A temp dir with `values.json` and an `images/` folder holding a square PNG icon of `icon` pixels.
fn look(values: serde_json::Value, icon: u32) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("values.json"), values.to_string()).unwrap();
    std::fs::create_dir(tmp.path().join("images")).unwrap();
    image::RgbImage::new(icon, icon)
        .save(tmp.path().join("images/icon.png"))
        .unwrap();
    tmp
}

fn check_values(template: &Path, dir: &Path, values: &str) -> std::process::Output {
    ldx()
        .args(["launcher", "check-values", "--json", "--template"])
        .arg(template)
        .arg("--values")
        .arg(dir.join(values))
        .arg("--images")
        .arg(dir.join("images"))
        .output()
        .unwrap()
}

fn issues(o: &std::process::Output) -> Vec<(String, String, String)> {
    let v: serde_json::Value =
        serde_json::from_str(&stdout(o)).unwrap_or_else(|e| panic!("{e}: {}", stdout(o)));
    v["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let s = |k: &str| i[k].as_str().unwrap().to_string();
            (s("source"), s("path"), s("message"))
        })
        .collect()
}

#[test]
fn check_values_good_and_bad() {
    let hero = vector("valid", "hero-like.json");
    let good = look(
        serde_json::json!({ "serverName": "My Server", "appIcon": "icon.png" }),
        256,
    );
    let o = check_values(&hero, good.path(), "values.json");
    assert_eq!(o.status.code(), Some(0), "{}{}", stdout(&o), stderr(&o));
    assert!(issues(&o).is_empty());
    let bad = look(serde_json::json!({ "serverName": "My Server" }), 256);
    let o = check_values(&hero, bad.path(), "values.json");
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        issues(&o),
        [(
            "config".into(),
            "/values/appIcon".into(),
            "required value missing".into()
        )]
    );
}

#[test]
fn check_values_reads_blocks() {
    let look_with = |placed: serde_json::Value| {
        look(
            serde_json::json!({
                "serverName": "My Server",
                "games": { "main": {} },
                "page": {
                    "start": "hero",
                    "blocks": { "p": { "type": "play" }, "l": { "type": "logo", "settings": { "picture": "icon.png" } } },
                    "sizes": { "large": { "page": { "children": placed } } }
                }
            }),
            64,
        )
    };
    let blocks = vector("valid", "blocks.json");
    let good = look_with(serde_json::json!([{ "id": "l" }, { "id": "p" }]));
    let o = check_values(&blocks, good.path(), "values.json");
    assert_eq!(o.status.code(), Some(0), "{}{}", stdout(&o), stderr(&o));
    let bad = look_with(serde_json::json!([{ "id": "l" }]));
    let o = check_values(&blocks, bad.path(), "values.json");
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        issues(&o),
        [(
            "config".into(),
            "/values/page/sizes/large".into(),
            "needs a Play button".into()
        )]
    );
}

#[test]
fn check_values_reads_images_by_name() {
    let small = look(
        serde_json::json!({ "serverName": "My Server", "appIcon": "icon.png" }),
        255,
    );
    let o = check_values(
        &vector("valid", "hero-like.json"),
        small.path(),
        "values.json",
    );
    assert_eq!(o.status.code(), Some(2));
    let found = issues(&o);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1, "/values/appIcon");
}

#[test]
fn check_values_bad_template_is_template_issues() {
    let dir = look(serde_json::json!({}), 256);
    let mut t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vector("valid", "hero-like.json")).unwrap())
            .unwrap();
    let first = t["options"][0].clone();
    t["options"].as_array_mut().unwrap().push(first);
    let tpl = dir.path().join("template.json");
    std::fs::write(&tpl, t.to_string()).unwrap();
    let o = check_values(&tpl, dir.path(), "values.json");
    assert_eq!(o.status.code(), Some(2));
    assert!(
        issues(&o).iter().all(|i| i.0 == "template"),
        "{:?}",
        issues(&o)
    );
}

#[test]
fn check_values_unreadable_input() {
    let dir = look(serde_json::json!({}), 256);
    let o = check_values(
        &vector("valid", "hero-like.json"),
        dir.path(),
        "absent.json",
    );
    assert_eq!(o.status.code(), Some(2));
    let found = issues(&o);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].0.as_str(), found[0].1.as_str()),
        ("args", "--values")
    );
}

#[test]
fn check_template_file() {
    let o = ldx()
        .args(["launcher", "check-template", "--json", "--file"])
        .arg(vector("invalid", "gradient-default.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        issues(&o).iter().map(|i| i.1.as_str()).collect::<Vec<_>>(),
        ["/options/0"]
    );
    let o = ldx()
        .args(["launcher", "check-template", "--file"])
        .arg(vector("valid", "hero-like.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
}

#[test]
fn check_json_success_prints_the_resolved_look() {
    let o = ldx()
        .args(["launcher", "check", "--json"])
        .arg(mini())
        .arg("--config")
        .arg(mini().join("ok.json"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["issues"], serde_json::json!([]));
    let r = &v["resolved"];
    assert_eq!(r["template"]["id"], "mini");
    assert_eq!(r["productName"], "Mini Server");
    assert_eq!(r["system"]["launcher"]["project"], "prj_dev_mini");
    // Defaults are filled in.
    assert_eq!(r["values"]["accent"], "#ff8800", "{r}");
    // Image values resolved to files next to the config.
    assert!(
        r["imagePaths"]["logo"]
            .as_str()
            .unwrap()
            .ends_with("logo.png"),
        "{r}"
    );
}

#[test]
fn check_values_with_games_checks_args_and_targets() {
    let dir = look(serde_json::json!({ "serverName": "X" }), 256);
    let games = dir.path().join("games.json");
    let run = |g: serde_json::Value| {
        std::fs::write(&games, g.to_string()).unwrap();
        ldx()
            .args(["launcher", "check-values", "--json", "--template"])
            .arg(vector("valid", "settings-targets.json"))
            .arg("--values")
            .arg(dir.path().join("values.json"))
            .arg("--images")
            .arg(dir.path().join("images"))
            .arg("--games")
            .arg(&games)
            .output()
            .unwrap()
    };
    let o = run(
        serde_json::json!([{ "id": "main", "args": ["{language}"], "registryKey": r"Studio\Game" }]),
    );
    assert_eq!(o.status.code(), Some(0), "{}{}", stdout(&o), stderr(&o));
    let o = run(serde_json::json!([{ "id": "main", "args": ["{nope}"] }]));
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        issues(&o),
        [
            (
                "config".into(),
                "/games/0/args/0".into(),
                "unknown setting \"nope\"".into()
            ),
            (
                "config".into(),
                "/values/launchOptions/2/target".into(),
                "the game has no registry key".into()
            ),
        ]
    );
    let o = run(serde_json::json!({ "id": "main" }));
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(issues(&o)[0].1, "--games");
}

#[test]
fn check_template_features() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/templates");
    let run = |p: PathBuf| {
        ldx()
            .args(["launcher", "check-template", "--file"])
            .arg(p)
            .output()
            .unwrap()
    };
    let o = run(spec.join("valid/features-private-channels.json"));
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    for bad in [
        "features-not-array",
        "features-duplicate",
        "features-empty-entry",
    ] {
        let o = run(spec.join(format!("invalid/{bad}.json")));
        assert_eq!(o.status.code(), Some(2), "{bad}: {}", stderr(&o));
        assert!(
            stderr(&o)
                .lines()
                .any(|l| l.starts_with("template:/features")),
            "{bad}: {}",
            stderr(&o)
        );
    }
}
