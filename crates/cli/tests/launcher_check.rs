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
        serde_json::from_str::<serde_json::Value>(&stdout(&o)).unwrap(),
        serde_json::json!({ "issues": [] })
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
