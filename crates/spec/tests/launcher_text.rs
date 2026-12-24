//! A `launcherText` option's value (`textOverrides`): the shared cases in `spec/vectors/launcher-text.json` (also
//! run by the kit's `launcherTextProblems`), and the check as part of `check_values`.

use ludix_spec::template::{check_values, launcher_text_problems};
use serde_json::{json, Value};
use std::path::Path;

fn spec(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn shared_vectors() {
    let cases = spec("vectors/launcher-text.json")["cases"]
        .as_array()
        .unwrap()
        .clone();
    assert!(cases.len() > 10);
    for c in cases {
        let got = launcher_text_problems(&c["value"], "", c["anyLanguage"] == true);
        let want: Vec<(String, String)> = c["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["path"].as_str().unwrap().to_string(),
                    e["message"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert_eq!(got, want, "{}", c["name"]);
    }
}

#[test]
fn check_values_reports_each_bad_text_under_the_option() {
    let template = spec("templates/valid/launcher-text.json");
    let dir = tempfile::tempdir().unwrap();
    let good =
        json!({ "serverName": "Aurora", "textOverrides": { "he": { "play.ready": "היכנס" } } });
    assert!(check_values(&template, &good, None, dir.path()).is_empty());
    let bad = json!({
        "serverName": "Aurora",
        "textOverrides": { "en": { "play.ready": "", "nope": "x" }, "fr": {} }
    });
    let got: Vec<(String, String)> = check_values(&template, &bad, None, dir.path())
        .into_iter()
        .map(|i| (i.path, i.message))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "/values/textOverrides/en/play.ready".into(),
                "is empty".into()
            ),
            (
                "/values/textOverrides/en/nope".into(),
                "is not a launcher text".into()
            ),
            (
                "/values/textOverrides/fr".into(),
                "is not a launcher language (en, he, es, pt-BR)".into()
            ),
        ]
    );
}
