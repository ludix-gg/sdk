//! The shared template fixtures in `spec/templates/` (also run by the kit's `checkTemplate()`): every valid one
//! passes, every invalid one has at least one issue.

use ludix_spec::template::{check_template, sdk_in_range};
use std::path::PathBuf;

fn fixtures(dir: &str) -> Vec<(String, serde_json::Value)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/templates")
        .join(dir);
    let mut out: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let v = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            (p.file_name().unwrap().to_string_lossy().into_owned(), v)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(!out.is_empty(), "no fixtures in {}", root.display());
    out
}

#[test]
fn valid_templates_pass() {
    for (name, t) in fixtures("valid") {
        let issues = check_template(&t);
        assert!(issues.is_empty(), "{name}: {issues:?}");
    }
}

#[test]
fn invalid_templates_fail() {
    for (name, t) in fixtures("invalid") {
        assert!(!check_template(&t).is_empty(), "{name} passed");
    }
}

#[test]
fn sdk_ranges_use_npm_semantics() {
    let tpl = |r: &str| serde_json::json!({ "id": "t", "sdk": r });
    for (range, ok) in [
        ("^0.2.0", true),
        ("^0.2.1", false),
        ("~0.2.0", true),
        ("0.2.0", true),
        ("0.2.x", true),
        ("*", true),
        (">=0.2.0 <0.3.0", true),
        (">=0.3.0", false),
        ("^0.3.0 || ^0.2.0", true),
        ("0.1.0 - 0.1.9", false),
        ("^1.0.0", false),
        ("<0.2.0", false),
    ] {
        assert_eq!(sdk_in_range(&tpl(range), "0.2.0").is_ok(), ok, "{range}");
    }
}

#[test]
fn unparseable_sdk_range_is_an_error() {
    let err = sdk_in_range(
        &serde_json::json!({ "id": "t", "sdk": "not a range >>" }),
        "0.2.0",
    );
    assert!(matches!(
        err,
        Err(ludix_spec::template::SdkRangeError::Invalid)
    ));
}
