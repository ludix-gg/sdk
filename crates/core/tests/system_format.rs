//! The per-system format: shared vectors for links and system choice, and what stays as it was for Windows.

use ludix_core::links::LinkEntry;
use ludix_core::model::{Manifest, Pointer};
use ludix_core::system::{pick, Arch, Computer, NoBuild, Os};
use ludix_core::CoreError;
use serde_json::{json, Value};

fn vectors(name: &str) -> Vec<Value> {
    let path = format!("{}/../../spec/vectors/{name}", env!("CARGO_MANIFEST_DIR"));
    let v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    v["cases"].as_array().unwrap().clone()
}

fn manifest(system: Option<&str>, files: &[&str], links: &[(&str, &str)]) -> Value {
    let files: Vec<Value> = files
        .iter()
        .map(|p| {
            json!({"path": p, "size": 1, "sha256": "0".repeat(64),
                   "blob": {"encoding": "identity", "size": 1}, "policy": "managed"})
        })
        .collect();
    let mut m = json!({"schema": 1, "project_id": "p", "release_id": "r", "version": "1",
                       "created_at": "t", "files": files, "remove": []});
    if let Some(s) = system {
        m["system"] = s.into();
    }
    if !links.is_empty() {
        m["links"] = links
            .iter()
            .map(|(path, target)| json!({"path": path, "target": target}))
            .collect();
    }
    m
}

fn parse(m: &Value) -> Result<Manifest, CoreError> {
    Manifest::parse(&serde_json::to_vec(m).unwrap())
}

#[test]
fn link_vectors() {
    for c in vectors("links.json") {
        let files: Vec<&str> = c["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .collect();
        let links: Vec<(&str, &str)> = c["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l[0].as_str().unwrap(), l[1].as_str().unwrap()))
            .collect();
        let r = parse(&manifest(Some("macos"), &files, &links));
        assert_eq!(
            r.is_ok(),
            c["ok"].as_bool().unwrap(),
            "{}: {r:?}",
            c["name"]
        );
    }
}

/// macOS follows 32 links in a row.
#[test]
fn long_chains_of_links() {
    for (n, ok) in [(32, true), (33, false)] {
        let names: Vec<(String, String)> = (0..n)
            .map(|i| {
                (
                    format!("l{i}"),
                    if i == 0 {
                        "a".into()
                    } else {
                        format!("l{}", i - 1)
                    },
                )
            })
            .collect();
        let links: Vec<(&str, &str)> = names.iter().map(|(p, t)| (&p[..], &t[..])).collect();
        assert_eq!(
            parse(&manifest(Some("macos"), &["a"], &links)).is_ok(),
            ok,
            "{n}"
        );
    }
}

#[test]
fn system_vectors() {
    for c in vectors("systems.json") {
        let computer = Computer {
            os: match c["os"].as_str().unwrap() {
                "windows" => Os::Windows,
                "mac" => Os::Mac,
                "linux" => Os::Linux,
                o => panic!("{o}"),
            },
            arch: match c["arch"].as_str().unwrap() {
                "x86" => Arch::X86,
                "x64" => Arch::X64,
                "arm64" => Arch::Arm64,
                a => panic!("{a}"),
            },
        };
        let offered: Vec<&str> = c["offered"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        let mut asked = false;
        let got = pick(computer, &offered, || {
            asked = true;
            c["runs_intel"].as_bool().expect("must not be asked")
        });
        let want = c["gets"].as_str().ok_or(match c["why"].as_str() {
            Some("needs_rosetta") => NoBuild::NeedsRosetta,
            Some("other_processor") => NoBuild::OtherProcessor,
            _ => NoBuild::NotOffered,
        });
        assert_eq!(got, want, "{c}");
        assert_eq!(asked, c["asked"].as_bool().unwrap_or(false), "{c}");
    }
}

/// The three files signed by the released server still read and write as the same JSON: no new field shows up.
#[test]
fn windows_lists_and_pointers_are_written_as_before() {
    let m = manifest(None, &["game.exe", "data/a"], &[]);
    let back = serde_json::to_value(parse(&m).unwrap()).unwrap();
    assert_eq!(back, m);
    let p = json!({"schema": 1, "project_id": "p", "channel": "live", "seq": 3, "release_id": "r",
                   "version": "1", "manifest_sha256": "x", "published_at": "t"});
    let parsed = Pointer::parse(p.to_string().as_bytes()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), p);
    let entries = parsed.entries();
    assert_eq!(entries.keys().collect::<Vec<_>>(), ["windows"]);
    assert_eq!(entries["windows"].manifest_sha256, "x");
}

#[test]
fn pointer_formats() {
    let mut p = json!({"schema": 2, "project_id": "p", "channel": "live", "seq": 3, "release_id": "r",
                       "version": "1", "manifest_sha256": "x", "published_at": "t"});
    let parse = |p: &Value| Pointer::parse(p.to_string().as_bytes());
    assert!(
        matches!(parse(&p), Err(CoreError::Invalid(_))),
        "format 2 without systems"
    );
    p["systems"] = json!({"macos": {"release_id": "r2", "version": "2", "manifest_sha256": "y"}});
    let entries = parse(&p).unwrap().entries();
    assert_eq!(
        entries.keys().collect::<Vec<_>>(),
        ["macos"],
        "the older fields don't count"
    );
    p["schema"] = 3.into();
    assert!(matches!(parse(&p), Err(CoreError::UnsupportedSchema(3))));
}

#[test]
fn windows_lists_take_no_links_or_run_permission() {
    for system in [None, Some("windows"), Some("windows-x86")] {
        assert!(parse(&manifest(system, &["a"], &[("b", "a")])).is_err());
        let mut m = manifest(system, &["a"], &[]);
        assert!(parse(&m).is_ok());
        m["files"][0]["exec"] = true.into();
        assert!(parse(&m).is_err());
        m["system"] = "linux".into();
        assert!(parse(&m).unwrap().files[0].exec);
    }
}

/// Two encodings of one accent are one name on a Mac. A Windows list may have both, and may be published already.
#[test]
fn accent_encodings() {
    let names = ["caf\u{e9}.pak", "cafe\u{301}.pak"];
    assert!(parse(&manifest(None, &names, &[])).is_ok());
    assert!(parse(&manifest(Some("windows-x86"), &names, &[])).is_ok());
    assert!(parse(&manifest(Some("macos"), &names, &[])).is_err());
    assert!(parse(&manifest(Some("linux"), &names, &[])).is_err());
}

#[test]
fn remove_entries_are_checked_against_links() {
    for (entry, ok) in [("l", false), ("d2/", false), ("L", false), ("x", true)] {
        let mut m = manifest(Some("linux"), &["d/a"], &[("l", "d"), ("d2/l", "../d")]);
        m["remove"] = json!([entry]);
        assert_eq!(parse(&m).is_ok(), ok, "{entry}");
    }
    let l = LinkEntry {
        path: "l".into(),
        target: "d".into(),
    };
    assert_eq!(
        serde_json::to_value(l).unwrap(),
        json!({"path": "l", "target": "d"})
    );
}
