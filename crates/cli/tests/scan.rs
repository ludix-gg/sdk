use std::fs;
use std::io::Write;
use std::path::Path;

use ludix_cli::config::Config;
use ludix_cli::scan::{scan, scan_all};
use ludix_core::model::Policy;

const KEY: &[u8] = b"-----BEGIN EC PRIVATE KEY-----\nMHc...\n-----END EC PRIVATE KEY-----\n";
const CERT: &[u8] = b"-----BEGIN CERTIFICATE-----\nMIID...\n-----END CERTIFICATE-----\n";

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
        "game.exe",
        "Data/keyboard.cfg",
        "Data/monkey.txt",
        "environment.dat",
    ] {
        write(d.path(), rel, b"x");
    }
    write(d.path(), "certs/server.pem", KEY);
    write(d.path(), "certs/server.key", KEY);
    // A CA bundle and game data named .key ship.
    write(d.path(), "certs/cacert.pem", CERT);
    write(d.path(), "Data/level.key", b"\x00\x01binary");
    let s = scan_all(d.path(), &Config::default()).unwrap();
    assert_eq!(
        paths(&s.files),
        vec![
            "Data/keyboard.cfg",
            "Data/level.key",
            "Data/monkey.txt",
            "certs/cacert.pem",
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
    for rel in [".env", ".env.local", ".git/HEAD", "game.exe"] {
        write(d.path(), rel, b"x");
    }
    write(d.path(), "Data/save.key", KEY);
    write(d.path(), "keys/other.key", KEY);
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

/// A `.git` file (worktrees, submodules) is left out too; a key file is read whole up to the limit, so a key after a
/// long certificate chain is found.
#[test]
fn a_git_file_and_a_key_after_a_long_chain_are_skipped() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "mods/sub/.git", b"gitdir: ../../.git/modules/sub");
    let mut chain = CERT.repeat(5000);
    chain.extend_from_slice(KEY);
    assert!(chain.len() > 64 * 1024);
    write(d.path(), "tls/chain.pem", &chain);
    write(d.path(), "a.txt", b"a");
    let s = scan_all(d.path(), &Config::default()).unwrap();
    assert_eq!(paths(&s.files), vec!["a.txt"]);
    assert_eq!(s.skipped, vec!["mods/sub/.git", "tls/chain.pem"]);
}

/// The cases the console's browser upload runs too (spec/vectors/push-filter.json), each as a folder and as a zip
/// with one top folder.
#[test]
fn shared_push_filter_vectors() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/vectors/push-filter.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let strings = |x: &serde_json::Value| -> Vec<String> {
        x.as_array()
            .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    };
    for case in v["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let toml_list = |k: &str| serde_json::to_string(&strings(&case["config"][k])).unwrap();
        let cfg = Config::parse(&format!(
            "ignore = {}\ninclude = {}",
            toml_list("ignore"),
            toml_list("include")
        ))
        .unwrap();
        let files: Vec<(String, Vec<u8>)> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let content = f["content"]
                    .as_str()
                    .unwrap_or_default()
                    .as_bytes()
                    .to_vec();
                (f["path"].as_str().unwrap().to_string(), content)
            })
            .collect();
        let (kept, skipped) = (strings(&case["kept"]), strings(&case["skipped"]));

        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("folder");
        std::fs::create_dir(&dir).unwrap();
        for (p, c) in &files {
            write(&dir, p, c);
        }
        let s = scan_all(&dir, &cfg).unwrap();
        assert_eq!(paths(&s.files), kept, "{name} (folder): kept");
        assert_eq!(s.skipped, skipped, "{name} (folder): skipped");

        let zp = d.path().join("g.zip");
        let entries: Vec<(String, &[u8])> = files
            .iter()
            .map(|(p, c)| (format!("Game/{p}"), c.as_slice()))
            .collect();
        let refs: Vec<(&str, &[u8])> = entries.iter().map(|(p, c)| (p.as_str(), *c)).collect();
        make_zip(&zp, &refs);
        let s = scan_all(&zp, &cfg).unwrap();
        assert_eq!(paths(&s.files), kept, "{name} (zip): kept");
        assert_eq!(s.skipped, skipped, "{name} (zip): skipped");
    }
}
