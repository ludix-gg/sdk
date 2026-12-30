use std::fs;
use std::path::Path;

use ludix_core::hash::sha256_bytes;
use ludix_core::model::{BlobInfo, Encoding, FileEntry, Manifest, Policy};
use ludix_core::plan::build_plan;
use ludix_core::state::{mtime_ns, FileRecord, LocalState};

fn entry(path: &str, data: &[u8], policy: Policy) -> FileEntry {
    FileEntry {
        path: path.into(),
        size: data.len() as u64,
        sha256: sha256_bytes(data),
        blob: BlobInfo {
            encoding: Encoding::Identity,
            size: data.len() as u64,
        },
        policy,
        exec: false,
    }
}

fn manifest(files: Vec<FileEntry>, remove: Vec<&str>) -> Manifest {
    Manifest {
        schema: 1,
        project_id: "p".into(),
        release_id: "r".into(),
        version: "1".into(),
        created_at: "t".into(),
        files,
        remove: remove.into_iter().map(String::from).collect(),
        system: None,
        links: Vec::new(),
    }
}

fn write(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn record(root: &Path, rel: &str, sha: &str, policy: Policy) -> FileRecord {
    let m = fs::metadata(root.join(rel)).unwrap();
    FileRecord {
        size: m.len(),
        mtime_ns: mtime_ns(&m),
        sha256: sha.into(),
        policy,
        exec: false,
    }
}

#[test]
fn plan_fresh_install_downloads_all() {
    let d = tempfile::tempdir().unwrap();
    let m = manifest(
        vec![
            entry("a.bin", b"aaa", Policy::Managed),
            entry("cfg.ini", b"x", Policy::Preserve),
        ],
        vec![],
    );
    let p = build_plan(d.path(), &m, &LocalState::default(), false).unwrap();
    assert_eq!(p.download.len(), 2);
    assert!(p.delete.is_empty() && p.keep.is_empty());
}

#[test]
fn plan_unchanged_quick_check_keeps() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a.bin", b"aaa");
    let e = entry("a.bin", b"aaa", Policy::Managed);
    let mut st = LocalState::default();
    st.files.insert(
        "a.bin".into(),
        record(d.path(), "a.bin", &e.sha256, Policy::Managed),
    );
    let p = build_plan(d.path(), &manifest(vec![e], vec![]), &st, false).unwrap();
    assert!(p.download.is_empty());
    assert_eq!(p.keep, vec!["a.bin".to_string()]);
}

#[test]
fn plan_hash_fallback_keeps_without_state() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a.bin", b"aaa");
    let e = entry("a.bin", b"aaa", Policy::Managed);
    let p = build_plan(
        d.path(),
        &manifest(vec![e], vec![]),
        &LocalState::default(),
        false,
    )
    .unwrap();
    assert!(p.download.is_empty());
    assert_eq!(p.keep.len(), 1);
}

#[test]
fn plan_changed_hash_downloads() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a.bin", b"old");
    let e = entry("a.bin", b"new", Policy::Managed);
    let p = build_plan(
        d.path(),
        &manifest(vec![e], vec![]),
        &LocalState::default(),
        false,
    )
    .unwrap();
    assert_eq!(p.download.len(), 1);
}

#[test]
fn plan_full_repair_detects_corruption() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a.bin", b"bbb");
    let e = entry("a.bin", b"aaa", Policy::Managed);
    let mut st = LocalState::default();
    // State claims the manifest hash, with metadata matching the corrupted file.
    st.files.insert(
        "a.bin".into(),
        record(d.path(), "a.bin", &e.sha256, Policy::Managed),
    );
    let m = manifest(vec![e], vec![]);
    let quick = build_plan(d.path(), &m, &st, false).unwrap();
    assert!(quick.download.is_empty());
    let full = build_plan(d.path(), &m, &st, true).unwrap();
    assert_eq!(full.download.len(), 1);
}

#[test]
fn plan_preserve_not_overwritten() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "cfg.ini", b"user edited");
    let e = entry("cfg.ini", b"default", Policy::Preserve);
    let p = build_plan(
        d.path(),
        &manifest(vec![e.clone()], vec![]),
        &LocalState::default(),
        true,
    )
    .unwrap();
    assert!(p.download.is_empty());
    assert_eq!(p.keep, vec!["cfg.ini".to_string()]);
    fs::remove_file(d.path().join("cfg.ini")).unwrap();
    let p = build_plan(
        d.path(),
        &manifest(vec![e], vec![]),
        &LocalState::default(),
        false,
    )
    .unwrap();
    assert_eq!(p.download.len(), 1);
}

#[test]
fn plan_deletes_dropped_managed() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "old.bin", b"o");
    write(d.path(), "pref.ini", b"p");
    let mut st = LocalState::default();
    st.files.insert(
        "old.bin".into(),
        record(d.path(), "old.bin", "x", Policy::Managed),
    );
    st.files.insert(
        "pref.ini".into(),
        record(d.path(), "pref.ini", "x", Policy::Preserve),
    );
    st.files.insert(
        "gone.bin".into(),
        FileRecord {
            size: 1,
            mtime_ns: 1,
            sha256: "x".into(),
            policy: Policy::Managed,
            exec: false,
        },
    );
    let p = build_plan(d.path(), &manifest(vec![], vec![]), &st, false).unwrap();
    assert_eq!(p.delete, vec!["old.bin".to_string()]);
}

#[test]
fn plan_never_deletes_unshipped() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "player/save.dat", b"s");
    write(d.path(), "a.bin", b"aaa");
    let m = manifest(vec![entry("a.bin", b"aaa", Policy::Managed)], vec![]);
    let p = build_plan(d.path(), &m, &LocalState::default(), false).unwrap();
    assert!(p.delete.is_empty());
}

#[test]
fn plan_remove_list_deletes_dir() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "Old/x.bin", b"x");
    write(d.path(), "junk.txt", b"j");
    write(d.path(), ".ludix/state.json", b"{}");
    let m = manifest(
        vec![],
        vec!["old/", "junk.txt", "missing.txt", "missingdir/"],
    );
    let p = build_plan(d.path(), &m, &LocalState::default(), false).unwrap();
    let mut del = p.delete.clone();
    del.sort();
    assert_eq!(del, vec!["Old/".to_string(), "junk.txt".to_string()]);
    assert!(p.delete.iter().all(|x| !x.starts_with(".ludix")));
}

#[test]
fn plan_case_only_rename_does_not_delete() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "Data/item.bmd", b"i");
    let mut st = LocalState::default();
    st.files.insert(
        "Data/item.bmd".into(),
        record(
            d.path(),
            "Data/item.bmd",
            &sha256_bytes(b"i"),
            Policy::Managed,
        ),
    );
    let m = manifest(vec![entry("Data/Item.bmd", b"i", Policy::Managed)], vec![]);
    let p = build_plan(d.path(), &m, &st, false).unwrap();
    assert!(p.delete.is_empty());
}

#[test]
fn plan_zero_byte_file() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "empty.bin", b"");
    let m = manifest(
        vec![
            entry("empty.bin", b"", Policy::Managed),
            entry("empty2.bin", b"", Policy::Managed),
        ],
        vec![],
    );
    let p = build_plan(d.path(), &m, &LocalState::default(), false).unwrap();
    assert_eq!(p.keep, vec!["empty.bin".to_string()]);
    assert_eq!(p.download.len(), 1);
    assert_eq!(p.download[0].path, "empty2.bin");
}

#[test]
fn state_roundtrip() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(LocalState::load(d.path()).unwrap(), LocalState::default());
    let mut st = LocalState {
        release_id: Some("r1".into()),
        ..Default::default()
    };
    st.last_seq.insert("stable".into(), 7);
    st.files.insert(
        "a.bin".into(),
        FileRecord {
            size: 3,
            mtime_ns: 123_456_789,
            sha256: "ab".into(),
            policy: Policy::Preserve,
            exec: false,
        },
    );
    st.save(d.path()).unwrap();
    st.save(d.path()).unwrap();
    assert_eq!(LocalState::load(d.path()).unwrap(), st);
    assert!(!d.path().join(".ludix/state.json.tmp").exists());
}

#[test]
fn plan_ignores_unsafe_state_keys() {
    let d = tempfile::tempdir().unwrap();
    let install = d.path().join("inst");
    fs::create_dir_all(&install).unwrap();
    write(d.path(), "outside.bin", b"o");
    write(&install, ".ludix/state.json", b"{}");
    let mut st = LocalState::default();
    for key in [
        "../outside.bin",
        "a/../../outside.bin",
        r"a\b.bin",
        ".LUDIX/state.json",
    ] {
        st.files.insert(
            key.into(),
            FileRecord {
                size: 1,
                mtime_ns: 1,
                sha256: "x".into(),
                policy: Policy::Managed,
                exec: false,
            },
        );
    }
    let p = build_plan(&install, &manifest(vec![], vec![]), &st, false).unwrap();
    assert!(p.delete.is_empty(), "{:?}", p.delete);
}

#[test]
fn plan_prunes_children_of_removed_dir() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "Old/x.bin", b"x");
    write(d.path(), "Old/sub/y.bin", b"y");
    let mut st = LocalState::default();
    for rel in ["Old/x.bin", "Old/sub/y.bin"] {
        st.files
            .insert(rel.into(), record(d.path(), rel, "x", Policy::Managed));
    }
    let m = manifest(vec![], vec!["old/"]);
    let p = build_plan(d.path(), &m, &st, false).unwrap();
    assert_eq!(p.delete, vec!["Old/".to_string()]);
}

#[test]
fn plan_preserve_directory_is_not_a_file() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir_all(d.path().join("cfg.ini")).unwrap();
    let e = entry("cfg.ini", b"default", Policy::Preserve);
    let p = build_plan(
        d.path(),
        &manifest(vec![e], vec![]),
        &LocalState::default(),
        false,
    )
    .unwrap();
    assert_eq!(p.download.len(), 1);
}

#[test]
fn state_save_leaves_no_temp_files() {
    let d = tempfile::tempdir().unwrap();
    let st = LocalState {
        release_id: Some("r1".into()),
        ..Default::default()
    };
    st.save(d.path()).unwrap();
    st.save(d.path()).unwrap();
    let names: Vec<String> = fs::read_dir(d.path().join(".ludix"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["state.json".to_string()]);
    assert_eq!(LocalState::load(d.path()).unwrap(), st);
}
