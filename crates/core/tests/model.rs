use ludix_core::model::{Encoding, Manifest, Pointer, Policy};
use ludix_core::CoreError;

const H: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn manifest_json(files: &str, remove: &str, extra: &str) -> String {
    format!(
        r#"{{"schema":1,"project_id":"prj_1","release_id":"rel_1","version":"1.94.4","created_at":"2026-12-01T12:00:00Z",{extra}"files":[{files}],"remove":[{remove}]}}"#
    )
}

fn file(path: &str) -> String {
    format!(r#"{{"path":"{path}","size":10,"sha256":"{H}","blob":{{"encoding":"zstd","size":5}}}}"#)
}

#[test]
fn manifest_roundtrip() {
    let json = format!(
        r#"{{"schema":1,"project_id":"prj_1","release_id":"rel_1","version":"1.94.4","created_at":"2026-12-01T12:00:00Z",
        "files":[{{"path":"Data/Item.bmd","size":123456,"sha256":"{H}","blob":{{"encoding":"zstd","size":45678}},"policy":"managed"}},
                 {{"path":"cfg.ini","size":1,"sha256":"{H}","blob":{{"encoding":"identity","size":1}},"policy":"preserve"}}],
        "remove":["Data/OldPatch.dll","Data/Legacy/"]}}"#
    );
    let m = Manifest::parse(json.as_bytes()).unwrap();
    assert_eq!(m.files.len(), 2);
    assert_eq!(m.files[0].blob.encoding, Encoding::Zstd);
    assert_eq!(m.files[0].policy, Policy::Managed);
    assert_eq!(m.files[1].policy, Policy::Preserve);
    assert_eq!(m.remove, vec!["Data/OldPatch.dll", "Data/Legacy/"]);
    let again = Manifest::parse(&serde_json::to_vec(&m).unwrap()).unwrap();
    assert_eq!(again.files.len(), 2);
}

#[test]
fn manifest_defaults() {
    let json = format!(
        r#"{{"schema":1,"project_id":"p","release_id":"r","version":"1","created_at":"t","files":[{}]}}"#,
        file("a.txt")
    );
    let m = Manifest::parse(json.as_bytes()).unwrap();
    assert_eq!(m.files[0].policy, Policy::Managed);
    assert!(m.remove.is_empty());
}

#[test]
fn manifest_rejects_case_dup() {
    let j = manifest_json(&format!("{},{}", file("A.txt"), file("a.txt")), "", "");
    assert!(Manifest::parse(j.as_bytes()).is_err());
}

#[test]
fn manifest_rejects_remove_overlap() {
    let j = manifest_json(&file("data/x"), r#""Data/""#, "");
    assert!(Manifest::parse(j.as_bytes()).is_err());
    let j = manifest_json(&file("data/x"), r#""DATA/X""#, "");
    assert!(Manifest::parse(j.as_bytes()).is_err());
    let j = manifest_json(&file("data/x"), r#""Dat/""#, "");
    assert!(Manifest::parse(j.as_bytes()).is_ok());
}

#[test]
fn manifest_rejects_unknown_encoding() {
    let j = manifest_json(&file("a").replace("zstd", "br"), "", "");
    assert!(Manifest::parse(j.as_bytes()).is_err());
}

#[test]
fn manifest_ignores_unknown_fields() {
    let j = manifest_json(&file("a"), "", r#""chunks":[],"#);
    assert!(Manifest::parse(j.as_bytes()).is_ok());
}

#[test]
fn manifest_rejects_bad_schema_and_path() {
    let j = manifest_json(&file("a"), "", "").replace(r#""schema":1"#, r#""schema":2"#);
    assert!(matches!(
        Manifest::parse(j.as_bytes()),
        Err(CoreError::UnsupportedSchema(2))
    ));
    let j = manifest_json(&file("../a"), "", "");
    assert!(matches!(
        Manifest::parse(j.as_bytes()),
        Err(CoreError::InvalidPath(_))
    ));
}

#[test]
fn pointer_parse() {
    let j = format!(
        r#"{{"schema":1,"project_id":"prj_1","channel":"live","seq":42,"release_id":"rel_1","version":"1.94.4","manifest_sha256":"{H}","published_at":"2026-12-01T12:00:00Z"}}"#
    );
    let p = Pointer::parse(j.as_bytes()).unwrap();
    assert_eq!(p.seq, 42);
    assert_eq!(p.channel, "live");
    assert!(Pointer::parse(j.replace(r#""schema":1"#, r#""schema":3"#).as_bytes()).is_err());
}

#[test]
fn manifest_rejects_remove_dir_equal_to_file() {
    let j = manifest_json(&file("Data"), r#""data/""#, "");
    assert!(Manifest::parse(j.as_bytes()).is_err());
}

#[test]
fn manifest_rejects_seed_policy() {
    let j = manifest_json(
        &file("a").replace(r#""size":5}"#, r#""size":5},"policy":"seed""#),
        "",
        "",
    );
    assert!(Manifest::parse(j.as_bytes()).is_err());
}

#[test]
fn manifest_overlap_vectors() {
    let raw = include_str!("../../../spec/vectors/overlap.json");
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    for c in v["cases"].as_array().unwrap() {
        let quote = |k: &str| -> Vec<String> {
            c[k].as_array()
                .unwrap()
                .iter()
                .map(|s| serde_json::to_string(s.as_str().unwrap()).unwrap())
                .collect()
        };
        let files: Vec<String> = c["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| file(p.as_str().unwrap()))
            .collect();
        let j = manifest_json(&files.join(","), &quote("remove").join(","), "");
        let rejected = Manifest::parse(j.as_bytes()).is_err();
        assert_eq!(
            rejected,
            c["overlaps"].as_bool().unwrap(),
            "case {}",
            c["name"]
        );
    }
}
