use std::fs;
use std::io::Write;
use std::path::Path;

use ludix_cli::config::Config;
use ludix_cli::scan::{scan, scan_all};
use ludix_core::model::Policy;

fn write(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn paths(v: &[ludix_cli::scan::ScannedFile]) -> Vec<&str> {
    v.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn scan_dir_applies_ignore_and_preserve() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "game.exe", b"exe");
    write(d.path(), "Data/Config.ini", b"cfg");
    write(d.path(), "Data/a.log", b"log");
    write(d.path(), "Screenshots/1.png", b"png");
    write(d.path(), "sub/Screenshots/2.png", b"png");
    let cfg =
        Config::parse("ignore = [\"*.log\", \"Screenshots/\"]\npreserve = [\"Data/Config.ini\"]")
            .unwrap();
    let files = scan(d.path(), &cfg).unwrap();
    assert_eq!(paths(&files), vec!["Data/Config.ini", "game.exe"]);
    assert_eq!(files[0].policy, Policy::Preserve);
    assert_eq!(files[1].policy, Policy::Managed);
    assert_eq!(files[1].size, 3);
    assert_eq!(files[1].sha256, ludix_core::hash::sha256_bytes(b"exe"));
}

fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let f = fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn scan_zip_strips_single_top_folder() {
    let d = tempfile::tempdir().unwrap();
    let zp = d.path().join("g.zip");
    make_zip(&zp, &[("MyGame/a.txt", b"a"), ("MyGame/bin/b.txt", b"bb")]);
    let files = scan(&zp, &Config::default()).unwrap();
    assert_eq!(paths(&files), vec!["a.txt", "bin/b.txt"]);
    assert_eq!(files[1].size, 2);

    let zp2 = d.path().join("h.zip");
    make_zip(&zp2, &[("one/a.txt", b"a"), ("two/b.txt", b"b")]);
    let files = scan(&zp2, &Config::default()).unwrap();
    assert_eq!(paths(&files), vec!["one/a.txt", "two/b.txt"]);
}

#[test]
fn scan_rejects_bad_paths_lists_all() {
    let d = tempfile::tempdir().unwrap();
    let zp = d.path().join("bad.zip");
    make_zip(
        &zp,
        &[
            ("ok.txt", b"1"),
            ("../evil.txt", b"2"),
            ("a/CON.txt", b"3"),
            (r"x\y.txt", b"4"),
        ],
    );
    let err = format!("{:#}", scan(&zp, &Config::default()).unwrap_err());
    assert!(err.contains("../evil.txt"), "{err}");
    assert!(err.contains("a/CON.txt"), "{err}");
    assert!(err.contains(r"x\y.txt"), "{err}");
    assert!(!err.contains("ok.txt"), "{err}");
}

#[test]
fn scan_skips_launcher_toml_and_state_dir() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "ludix.toml", b"ignore=[]");
    write(d.path(), ".ludix/state.json", b"{}");
    write(d.path(), "real.txt", b"r");
    write(d.path(), "sub/ludix.toml", b"nested stays");
    let files = scan(d.path(), &Config::default()).unwrap();
    assert_eq!(paths(&files), vec!["real.txt", "sub/ludix.toml"]);
}

#[test]
fn ignore_globs_are_case_insensitive() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "A.LOG", b"x");
    write(d.path(), "SCREENSHOTS/1.png", b"x");
    write(d.path(), "keep.txt", b"x");
    let cfg = Config::parse("ignore = [\"*.log\", \"Screenshots/\"]").unwrap();
    let files = scan(d.path(), &cfg).unwrap();
    assert_eq!(paths(&files), vec!["keep.txt"]);
}

#[test]
fn zip_root_ludix_toml_is_loaded_and_skipped() {
    let d = tempfile::tempdir().unwrap();
    let zp = d.path().join("g.zip");
    make_zip(
        &zp,
        &[
            (
                "Game/ludix.toml",
                b"ignore=[\"*.log\"]\npreserve=[\"a.txt\"]",
            ),
            ("Game/a.txt", b"a"),
            ("Game/x.log", b"l"),
        ],
    );
    let cfg = ludix_cli::scan::zip_config(&zp).unwrap().unwrap();
    assert_eq!(cfg.preserve, vec!["a.txt".to_string()]);
    let files = scan(&zp, &cfg).unwrap();
    assert_eq!(paths(&files), vec!["a.txt"]);
    assert_eq!(files[0].policy, Policy::Preserve);
    let plain = d.path().join("p.zip");
    make_zip(&plain, &[("a.txt", b"a")]);
    assert!(ludix_cli::scan::zip_config(&plain).unwrap().is_none());
}

/// Version control and files that usually hold secrets stay out of a release, and are reported (a folder once).
#[test]
fn version_control_env_files_and_keys_are_skipped_and_reported() {
    let d = tempfile::tempdir().unwrap();
    for rel in [
        ".git/config",
        ".git/objects/ab/cdef",
        "tools/.svn/entries",
        ".env",
        ".env.production",
        "server/.ENV",
        "certs/server.pem",
        "certs/server.key",
        "game.exe",
        "Data/keyboard.cfg",
        "Data/monkey.txt",
        "environment.dat",
    ] {
        write(d.path(), rel, b"x");
    }
    let s = scan_all(d.path(), &Config::default()).unwrap();
    assert_eq!(
        paths(&s.files),
        vec![
            "Data/keyboard.cfg",
            "Data/monkey.txt",
            "environment.dat",
            "game.exe"
        ]
    );
    assert_eq!(
        s.skipped,
        vec![
            ".env",
            ".env.production",
            ".git/",
            "certs/server.key",
            "certs/server.pem",
            "server/.ENV",
            "tools/.svn/",
        ]
    );
}

#[test]
fn include_ships_what_the_default_list_skips() {
    let d = tempfile::tempdir().unwrap();
    for rel in [
        ".env",
        ".env.local",
        "Data/save.key",
        "keys/other.key",
        ".git/HEAD",
        "game.exe",
    ] {
        write(d.path(), rel, b"x");
    }
    let cfg = Config::parse("include = [\".env.local\", \"Data/*.key\"]").unwrap();
    let s = scan_all(d.path(), &cfg).unwrap();
    assert_eq!(
        paths(&s.files),
        vec![".env.local", "Data/save.key", "game.exe"]
    );
    assert_eq!(s.skipped, vec![".env", ".git/", "keys/other.key"]);

    // `ignore` still wins, and what it leaves out is not reported.
    let cfg = Config::parse("ignore = [\".env*\"]\ninclude = [\".env.local\"]").unwrap();
    let s = scan_all(d.path(), &cfg).unwrap();
    assert!(!paths(&s.files).contains(&".env.local"));
    assert!(!s.skipped.contains(&".env".to_string()));
}

#[test]
fn a_zip_skips_the_same_files() {
    let d = tempfile::tempdir().unwrap();
    let zp = d.path().join("g.zip");
    make_zip(
        &zp,
        &[
            ("Game/game.exe", b"e"),
            ("Game/.git/HEAD", b"h"),
            ("Game/.git/refs/main", b"r"),
            ("Game/.env", b"s"),
        ],
    );
    let s = scan_all(&zp, &Config::default()).unwrap();
    assert_eq!(paths(&s.files), vec!["game.exe"]);
    assert_eq!(s.skipped, vec![".env", ".git/"]);
}
