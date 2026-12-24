//! A `languages` option's value: the shared cases in `spec/vectors/languages.json` (also run by the kit's
//! `languagesProblems`), and the check as part of `check_values`.

use ludix_spec::template::{check_values, languages_problems};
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
    let vectors = spec("vectors/languages.json");
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 25);
    for c in cases {
        let got: Vec<Value> = languages_problems(&c["value"], "")
            .into_iter()
            .map(|(path, message)| json!({ "path": path, "message": message }))
            .collect();
        assert_eq!(Value::Array(got), c["errors"], "{}", c["name"]);
    }
}

#[test]
fn check_values_accepts_texts_of_any_language_only_next_to_a_languages_option() {
    let dir = tempfile::tempdir().unwrap();
    let paths = |template: &str, values: Value| -> Vec<String> {
        check_values(&spec(template), &values, None, dir.path())
            .into_iter()
            .map(|i| i.path)
            .collect()
    };
    let texts =
        json!({ "serverName": "Aurora", "textOverrides": { "nl": { "play.ready": "SPELEN" } } });
    assert!(paths("templates/valid/languages.json", texts.clone()).is_empty());
    assert_eq!(
        paths("templates/valid/launcher-text.json", texts),
        ["/values/textOverrides/nl"]
    );
    let bad = json!({ "serverName": "Aurora", "languages": { "offered": [{ "id": "en" }], "fallback": "nl" } });
    assert_eq!(
        paths("templates/valid/languages.json", bad),
        ["/values/languages/fallback"]
    );
}
