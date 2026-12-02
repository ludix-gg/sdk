use ludix_core::paths::{fold, validate_file_path, validate_remove_path};

fn list(v: &serde_json::Value, a: &str, b: &str) -> Vec<String> {
    v[a][b]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn paths_vectors() {
    let raw = include_str!("../../../spec/vectors/paths.json");
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    for p in list(&v, "file", "valid") {
        assert!(
            validate_file_path(&p).is_ok(),
            "file should be valid: {p:?}"
        );
    }
    for p in list(&v, "file", "invalid") {
        assert!(
            validate_file_path(&p).is_err(),
            "file should be invalid: {p:?}"
        );
    }
    for p in list(&v, "remove", "valid") {
        assert!(
            validate_remove_path(&p).is_ok(),
            "remove should be valid: {p:?}"
        );
    }
    for p in list(&v, "remove", "invalid") {
        assert!(
            validate_remove_path(&p).is_err(),
            "remove should be invalid: {p:?}"
        );
    }
}

#[test]
fn fold_lowercases() {
    assert_eq!(fold("Data/ÄB.TXT"), "data/äb.txt");
}
