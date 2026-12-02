//! The `ludix-config-check` tool the template build runs on the generated config.

use serde_json::json;
use std::process::Command;

const FIXTURE: &str = include_str!("fixtures/launcher.config.json");

fn run(text: &str) -> (i32, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("launcher.config.json");
    std::fs::write(&path, text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ludix-config-check"))
        .arg(&path)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
    )
}

#[test]
fn accepts_a_valid_config() {
    assert_eq!(run(FIXTURE), (0, String::new()));
}

#[test]
fn refuses_a_pattern_the_core_cannot_compile() {
    let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    v["launchOptions"][2]["pattern"] = json!("[[a-z]+");
    let (code, out) = run(&v.to_string());
    assert_eq!(code, 1);
    assert!(
        out.starts_with("/launchOptions/2: launch option \"server\": pattern"),
        "{out}"
    );
    // One line per problem, even though the regex error spans several.
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(out.contains("unclosed character class"), "{out}");
}

#[test]
fn bad_usage_exits_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_ludix-config-check"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
