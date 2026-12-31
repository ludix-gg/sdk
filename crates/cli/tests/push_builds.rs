//! One push with builds for several systems: what is sent, what is refused before anything is sent, and what the user
//! is told. Folders have no links or permissions on Windows, so those come from zips here; `folder_links` covers Unix.

use std::io::Write;
use std::path::{Path, PathBuf};

use ludix_cli::api::Api;
use ludix_cli::game_build::{self, Build, Contents, Input};
use ludix_cli::programs::sample;
use ludix_cli::push::{push, PushArgs};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;

mod fake;
use fake::*;

const ELF: &[u8] = b"\x7fELF the game";

const PLIST: &[u8] = b"<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>Game</string></dict></plist>";

struct Dir(tempfile::TempDir);

impl Dir {
    fn new() -> Dir {
        Dir(tempfile::tempdir().unwrap())
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    /// Files in the folder `name`.
    fn folder(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let root = self.at(name);
        std::fs::create_dir_all(&root).unwrap();
        for (path, content) in files {
            let f = root.join(path);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, content).unwrap();
        }
        root
    }

    /// A zip as a Mac or Linux computer makes it. `links` are (path, target).
    fn zip(&self, name: &str, files: &[(&str, &[u8])], links: &[(&str, &str)]) -> PathBuf {
        let path = self.at(name);
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (path, content) in files {
            let mode = if path.ends_with("run-me") {
                0o755
            } else {
                0o644
            };
            z.start_file(*path, SimpleFileOptions::default().unix_permissions(mode))
                .unwrap();
            z.write_all(content).unwrap();
        }
        for (path, target) in links {
            z.add_symlink(*path, *target, SimpleFileOptions::default())
                .unwrap();
        }
        z.finish().unwrap();
        path
    }
}

fn systems(builds: &[(&'static str, &Path)], common: Option<&Path>) -> Input {
    Input::Systems {
        builds: (builds.iter())
            .map(|(s, p)| (*s, p.to_path_buf()))
            .collect(),
        common: common.map(Path::to_path_buf),
    }
}

fn scan(input: &Input) -> Result<(Vec<Build>, Vec<String>), String> {
    let s = game_build::scan(input, None, None, false).map_err(|e| format!("{e:#}"))?;
    Ok(match s.contents {
        Contents::Plain(b) => (vec![b], s.warnings),
        Contents::Systems(b) => (b, s.warnings),
    })
}

/// One system's build and the warnings.
fn one(system: &'static str, path: &Path) -> (Build, Vec<String>) {
    let (mut builds, warnings) = scan(&systems(&[(system, path)], None)).unwrap();
    (builds.remove(0), warnings)
}

fn refused(system: &'static str, path: &Path) -> String {
    scan(&systems(&[(system, path)], None)).unwrap_err()
}

fn paths(b: &Build) -> Vec<&str> {
    b.files.iter().map(|f| f.path.as_str()).collect()
}

fn args(input: Input) -> PushArgs {
    PushArgs {
        input,
        version: "1.0.0".into(),
        channel: None,
        private: false,
        part: false,
        config: None,
        notes: None,
        hash_cache: None,
    }
}

type Files = Vec<(&'static str, Vec<u8>)>;
type Links = Vec<(&'static str, &'static str)>;

/// A Mac app that passes every check, as a zip's files and links.
fn app() -> (Files, Links) {
    let both = |kind| {
        sample::universal(&[
            sample::mac(0x0100_0007, kind, true),
            sample::mac(0x0100_000c, kind, true),
        ])
    };
    (
        vec![
            ("Game.app/Contents/Info.plist", PLIST.to_vec()),
            ("Game.app/Contents/CodeResources", b"ticket".to_vec()),
            ("Game.app/Contents/MacOS/Game", both(2)),
            (
                "Game.app/Contents/Frameworks/Eng.framework/Versions/A/Eng",
                both(6),
            ),
        ],
        vec![
            (
                "Game.app/Contents/Frameworks/Eng.framework/Versions/Current",
                "A",
            ),
            (
                "Game.app/Contents/Frameworks/Eng.framework/Eng",
                "Versions/Current/Eng",
            ),
        ],
    )
}

fn borrowed<'a>(files: &'a [(&'static str, Vec<u8>)]) -> Vec<(&'a str, &'a [u8])> {
    files.iter().map(|(p, c)| (*p, c.as_slice())).collect()
}

#[tokio::test]
async fn one_push_sends_every_systems_build() {
    let d = Dir::new();
    let windows = d.folder(
        "win",
        &[
            ("Game.exe", b"MZ"),
            ("Data/shared.pak", b"levels"),
            ("ludix.toml", b"remove = [\"old.dll\"]"),
        ],
    );
    let (files, links) = app();
    let mac = d.zip("mac.zip", &borrowed(&files), &links);
    let linux = d.folder("linux", &[("Game", ELF), ("readme.txt", b"Linux")]);
    let common = d.folder(
        "common",
        &[("Data/shared.pak", b"levels"), ("README.txt", b"all")],
    );

    let (base, seen) = push_server(|_, _| (200, String::new()));
    let out = Captured::default();
    let input = systems(
        &[("windows", &windows), ("macos", &mac), ("linux", &linux)],
        Some(&common),
    );
    push(&Api::with_base(&base, PID, "ldx_test"), args(input), &out)
        .await
        .unwrap();

    let seen = seen.lock().unwrap();
    let body = &(seen.iter())
        .find(|r| r.method == "POST" && r.path == p("/releases"))
        .unwrap()
        .body;
    assert!(body.get("files").is_none() && body.get("remove").is_none());
    assert_eq!(body["private"], json!(false));
    let builds = body["builds"].as_array().unwrap();
    let list = |b: &Value| -> Vec<String> {
        (b["files"].as_array().unwrap().iter())
            .map(|f| {
                let run = if f.get("exec").is_some() {
                    " (runs)"
                } else {
                    ""
                };
                format!("{}{run}", f["path"].as_str().unwrap())
            })
            .collect()
    };
    let systems: Vec<&Value> = builds.iter().map(|b| &b["system"]).collect();
    assert_eq!(systems, ["windows", "macos", "linux"]);
    assert_eq!(
        list(&builds[0]),
        ["Data/shared.pak", "Game.exe", "README.txt"]
    );
    assert_eq!(builds[0]["remove"], json!(["old.dll"]));
    assert_eq!(
        list(&builds[1]),
        [
            "Data/shared.pak",
            "Game.app/Contents/CodeResources",
            "Game.app/Contents/Frameworks/Eng.framework/Versions/A/Eng (runs)",
            "Game.app/Contents/Info.plist",
            "Game.app/Contents/MacOS/Game (runs)",
            "README.txt",
        ]
    );
    assert_eq!(
        builds[1]["links"],
        json!([
            {"path": "Game.app/Contents/Frameworks/Eng.framework/Eng", "target": "Versions/Current/Eng"},
            {"path": "Game.app/Contents/Frameworks/Eng.framework/Versions/Current", "target": "A"},
        ])
    );
    assert_eq!(
        builds[1]["remove"],
        Value::Null,
        "another system's list isn't used"
    );
    // Its own readme.txt, not the common README.txt: one name on Windows and Mac.
    assert_eq!(
        list(&builds[2]),
        ["Data/shared.pak", "Game (runs)", "readme.txt"]
    );

    // Every content is uploaded once, whichever folders and zips it is in.
    let mut puts: Vec<&str> = (seen.iter())
        .filter(|r| r.method == "PUT")
        .map(|r| r.path.split(['/', '?']).nth(2).unwrap())
        .collect();
    puts.sort();
    let all = puts.len();
    puts.dedup();
    assert_eq!((all, puts.len()), (9, 9));
    assert!(out.warned.lock().unwrap().is_empty(), "{:?}", out.warned);
    assert_eq!(
        out.out.lock().unwrap()[0],
        "scanned Windows: 3 files (11 bytes)"
    );
}

#[tokio::test]
async fn an_older_server_is_named_as_the_reason() {
    let d = Dir::new();
    let linux = d.folder("linux", &[("Game", ELF)]);
    let (base, _) = fake_server(|_, req| {
        match req.method.as_str() {
        "GET" => (200, vec![], "[]".into()),
        _ => (
            422,
            vec![],
            r#"{"detail":[{"type":"missing","loc":["body","files"],"msg":"Field required","input":{}}]}"#.into(),
        ),
    }
    });
    let input = systems(&[("linux", &linux)], None);
    let end = push(
        &Api::with_base(&base, PID, "t"),
        args(input),
        &Captured::default(),
    )
    .await;
    assert_eq!(
        format!("{:#}", end.unwrap_err()),
        "this server can't take Mac and Linux builds yet"
    );
}

#[test]
fn a_zip_made_on_a_mac() {
    let d = Dir::new();
    let (mut files, links) = app();
    files.push(("Game.app/Contents/Resources/é.txt", b"accent".to_vec()));
    files.push(("Game.app/.DS_Store", b"finder".to_vec()));
    files.push(("__MACOSX/Game.app/._Contents", b"finder".to_vec()));
    let (b, warnings) = one("macos", &d.zip("a.zip", &borrowed(&files), &links));
    assert!(
        paths(&b)
            .iter()
            .all(|p| p.starts_with("Game.app/Contents/")),
        "{:?}",
        paths(&b)
    );
    assert_eq!((b.files.len(), b.links.len()), (5, 2));
    assert_eq!(warnings, [""; 0]);

    // The same inside one more folder, which isn't part of the game.
    let outer: Vec<(String, Vec<u8>)> = (files.iter())
        .filter(|(p, _)| !p.starts_with("__MACOSX"))
        .map(|(p, c)| (format!("Build 7/{p}"), c.clone()))
        .collect();
    let outer: Vec<(&str, &[u8])> = outer
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_slice()))
        .collect();
    let outer_links: Vec<(String, &str)> = (links.iter())
        .map(|(p, t)| (format!("Build 7/{p}"), *t))
        .collect();
    let outer_links: Vec<(&str, &str)> =
        outer_links.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let (b2, _) = one("macos", &d.zip("b.zip", &outer, &outer_links));
    assert_eq!((paths(&b2), &b2.links), (paths(&b), &b.links));
}

/// `ditto` puts a file's extra attributes beside it, and the Finder a folder's icon in it.
#[test]
fn a_macs_own_files_are_left_out() {
    let d = Dir::new();
    let double = b"\x00\x05\x16\x07 attributes";
    let zip = d.zip(
        "l.zip",
        &[
            ("._Build", double),
            ("Build/Game", ELF),
            ("Build/._Game", double),
            ("Build/Icon\r", b""),
            ("Build/._real", b"a file of the game"),
            ("Build/ludix.toml", b"remove = [\"old\"]"),
        ],
        &[],
    );
    let (b, _) = one("linux", &zip);
    assert_eq!(paths(&b), ["._real", "Game"]);
    assert_eq!(
        b.remove,
        Some(vec!["old".to_string()]),
        "its ludix.toml is found"
    );
    let folder = d.folder(
        "f",
        &[("Game", ELF), ("._Game", double), ("a/.DS_Store", b"x")],
    );
    assert_eq!(paths(&one("linux", &folder).0), ["Game"]);
}

#[test]
fn folders_mixed_up() {
    let d = Dir::new();
    let arm = sample::arm64();
    let win = d.folder("win", &[("Game.exe", b"MZ"), ("a.dll", b"MZ")]);
    let linux = d.folder(
        "linux",
        &[
            ("Game", ELF),
            ("Managed/a.dll", b"MZ"),
            ("tools/fix.exe", b"MZ"),
        ],
    );
    let mac = d.folder("mac", &[("Game", &arm)]);
    for (system, path, says, flag) in [
        (
            "macos",
            &win,
            "Mac: this looks like a Windows build",
            "--windows",
        ),
        (
            "macos-arm64",
            &linux,
            "Mac (Apple silicon): this looks like a Linux build",
            "--linux",
        ),
        (
            "linux",
            &win,
            "Linux: this looks like a Windows build",
            "--windows",
        ),
        (
            "linux",
            &mac,
            "Linux: this looks like a Mac build",
            "--mac-arm64",
        ),
        (
            "windows",
            &mac,
            "Windows: this looks like a Mac build",
            "--mac-arm64",
        ),
    ] {
        let e = refused(system, path);
        assert!(
            e.starts_with(says) && e.ends_with(&format!("Push it with {flag}")),
            "{e}"
        );
    }
    // A Linux build may carry a few Windows tools; so may a Mac one.
    assert_eq!(one("linux", &linux).1, [""; 0]);
    let with_tool = d.folder("mac2", &[("Game", &arm), ("fix.exe", b"MZ")]);
    assert_eq!(one("macos-arm64", &with_tool).1, [""; 0]);

    // Common files never make a folder look wrong, and may hold the program itself.
    let data = d.folder("data", &[("data.pak", b"x")]);
    let (_, w) = scan(&systems(&[("linux", &data)], Some(&win))).unwrap();
    assert_eq!(
        w,
        ["Linux: no program for Linux found in this build. Check that it is the right folder"]
    );
    let (_, w) = scan(&systems(
        &[("windows", &data), ("linux", &data)],
        Some(&linux),
    ))
    .unwrap();
    assert_eq!(w, [""; 0]);

    // Started by a script, as Java games are: only a warning.
    let java = d.folder("java", &[("start.sh", b"#!/bin/sh"), ("Game.exe", b"MZ")]);
    let (_, w) = one("linux", &java);
    assert!(
        w.len() == 1 && w[0].contains("If it is one, push it with --windows"),
        "{w:?}"
    );

    let raspberry = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0\xb7\0";
    let e = refused("linux", &d.folder("pi", &[("Game", raspberry)]));
    assert!(e.contains("only programs for ARM"), "{e}");
}

/// No computer can have both. In both directions, also when only the case differs.
#[test]
fn a_file_and_a_folder_of_the_same_name() {
    let d = Dir::new();
    let with_folder = d.folder(
        "a",
        &[
            ("Game", ELF),
            ("data/1", b"x"),
            ("data/2", b"x"),
            ("data/b/3", b"x"),
        ],
    );
    let file = d.folder("b", &[("Data", b"x")]);
    let e = scan(&systems(&[("linux", &with_folder)], Some(&file))).unwrap_err();
    assert_eq!(
        e,
        "Linux: Data is a file, and data/1 needs a folder of that name"
    );
    let with_file = d.folder("c", &[("Game.exe", b"MZ"), ("data", b"x")]);
    let folder = d.folder("d", &[("data/b/3", b"x")]);
    let e = scan(&systems(&[("windows", &with_file)], Some(&folder))).unwrap_err();
    assert_eq!(
        e,
        "Windows: data is a file, and data/b/3 needs a folder of that name"
    );
}

#[test]
fn remove_entries_are_checked_for_every_system() {
    let d = Dir::new();
    let l = d.folder("l", &[("Game", ELF), ("data/a", b"x")]);
    let with = |remove: &str| {
        std::fs::write(l.join("ludix.toml"), format!("remove = [{remove:?}]")).unwrap();
        scan(&systems(&[("linux", &l)], None)).map(|_| ())
    };
    assert_eq!(with("old/"), Ok(()));
    for bad in ["game", "Data/", "data/a", "../x"] {
        let e = with(bad).unwrap_err();
        assert!(
            e.starts_with("Linux: `remove` in ludix.toml") && e.contains(bad),
            "{e}"
        );
    }
}

/// `--windows` alone is `ldx push ./Game`: every server takes it.
#[test]
fn windows_alone_is_a_plain_push() {
    let d = Dir::new();
    let w = d.folder("w", &[("Game.exe", b"MZ")]);
    let s = game_build::scan(&systems(&[("windows", &w)], None), None, None, false).unwrap();
    assert!(matches!(s.contents, Contents::Plain(_)));
}

#[test]
fn preserve_finds_a_name_with_its_accent_written_the_other_way() {
    let d = Dir::new();
    let zip = d.zip(
        "l.zip",
        &[
            ("Game", ELF),
            ("Re\u{301}glages.ini", b"x"),
            (
                "ludix.toml",
                "preserve = [\"r\u{e9}glages.ini\"]".as_bytes(),
            ),
        ],
        &[],
    );
    let (b, _) = one("linux", &zip);
    assert_eq!(b.files[1].policy, ludix_core::model::Policy::Preserve);
}

/// The Finder's zips hold UTF-8 names without the flag that says so.
#[test]
fn accents_in_a_zip_without_the_utf8_flag() {
    let d = Dir::new();
    let zip = d.zip("a.zip", &[("Game", ELF), ("é.txt", b"x")], &[]);
    let mut bytes = std::fs::read(&zip).unwrap();
    // Bit 11 of the flags, in each local (offset 6) and central (offset 8) header.
    for i in 0..bytes.len() - 10 {
        match &bytes[i..i + 4] {
            b"PK\x03\x04" => bytes[i + 7] &= !8,
            b"PK\x01\x02" => bytes[i + 9] &= !8,
            _ => {}
        }
    }
    std::fs::write(&zip, bytes).unwrap();
    assert_eq!(paths(&one("linux", &zip).0), ["Game", "é.txt"]);
}

#[test]
fn an_app_folder_is_stored_under_its_name() {
    let d = Dir::new();
    let (files, _) = app();
    let inside: Vec<(&str, &[u8])> = (files.iter())
        .filter(|(p, _)| !p.contains(".framework"))
        .map(|(p, c)| (p.strip_prefix("Game.app/").unwrap(), c.as_slice()))
        .collect();
    let app = d.folder("Game.app", &inside);
    let want = [
        "Game.app/Contents/CodeResources",
        "Game.app/Contents/Info.plist",
        "Game.app/Contents/MacOS/Game",
    ];
    assert_eq!(paths(&one("macos", &app).0), want);
    // The folder that holds it gives the same, and its ludix.toml counts.
    std::fs::write(d.at("ludix.toml"), "executable = [\"*.plist\"]").unwrap();
    let (b, _) = one("macos", d.0.path());
    assert_eq!(paths(&b), want);
    assert!(
        b.files
            .iter()
            .find(|f| f.path.ends_with(".plist"))
            .unwrap()
            .exec
    );

    let bare = d.folder("bare", &inside);
    let e = refused("macos", &bare);
    assert!(
        e.starts_with("Mac: this is the inside of a Mac app."),
        "{e}"
    );
}

#[test]
fn what_may_run() {
    let d = Dir::new();
    let zip = d.zip(
        "l.zip",
        &[
            ("Game.x86_64", ELF),
            ("start", b"#!/bin/sh\n"),
            ("tools/run-me", b"has the permission"),
            ("listed.bin", b"?"),
            ("data.pak", b"?"),
            ("ludix.toml", b"executable = [\"listed.bin\"]"),
        ],
        &[],
    );
    let (b, _) = one("linux", &zip);
    let runs: Vec<&str> = (b.files.iter())
        .filter(|f| f.exec)
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(runs, ["Game.x86_64", "listed.bin", "start", "tools/run-me"]);
    let (plain, _) = scan(&Input::Plain(zip)).unwrap();
    assert!(plain[0].files.iter().all(|f| !f.exec));
}

#[test]
fn every_broken_link_is_listed() {
    let d = Dir::new();
    let zip = d.zip(
        "l.zip",
        &[("Game", ELF), ("lib/a.so.1", ELF)],
        &[
            ("lib/a.so", "a.so.1"),
            ("out", "../other"),
            ("root", "/etc/hosts"),
            ("gone", "nothing"),
        ],
    );
    let e = refused("linux", &zip);
    for path in ["out", "root", "gone"] {
        assert!(e.contains(&format!("link {path} -> ")), "{e}");
    }
    assert!(!e.contains("a.so"), "{e}");
}

#[test]
fn links_in_a_windows_zip_stay_text_with_a_warning() {
    let d = Dir::new();
    let zip = d.zip("w.zip", &[("Game.exe", b"MZ")], &[("latest", "Game.exe")]);
    let (b, warnings) = scan(&Input::Plain(zip)).unwrap();
    assert_eq!(paths(&b[0]), ["Game.exe", "latest"]);
    assert_eq!(
        warnings,
        ["1 link in the zip is published as a small text file: Windows builds can't have links"]
    );
}

#[test]
fn a_plain_push_of_another_systems_build_says_so() {
    let d = Dir::new();
    let hint = |path: PathBuf| scan(&Input::Plain(path)).unwrap().1.join("\n");
    let linux = hint(d.folder("l", &[("Game", ELF), ("data.pak", b"x")]));
    assert!(
        linux.starts_with("this looks like a Linux build") && linux.contains("--linux"),
        "{linux}"
    );
    let arm = sample::arm64();
    let mac = hint(d.folder("m", &[("Game.app/Contents/MacOS/Game", &arm)]));
    assert!(mac.contains("--mac-arm64"), "{mac}");
    // Windows games often ship a Linux server or tool beside the game.
    assert_eq!(
        hint(d.folder("w", &[("Game.exe", b"MZ"), ("server", ELF)])),
        ""
    );
    assert_eq!(hint(d.folder("data", &[("LICENSE", b"text")])), "");
}

#[test]
fn mac_builds_that_would_not_run() {
    let d = Dir::new();
    let n = std::cell::Cell::new(0);
    // The good app with `change` made to it, pushed as `system`: the error, or the warnings.
    let end = |system: &'static str, change: &dyn Fn(&mut Files, &mut Links)| {
        let (mut files, mut links) = app();
        change(&mut files, &mut links);
        n.set(n.get() + 1);
        let zip = d.zip(&format!("{}.zip", n.get()), &borrowed(&files), &links);
        scan(&systems(&[(system, &zip)], None)).map(|(_, w)| w.join("\n"))
    };
    let programs = |new: Vec<u8>| move |files: &mut Files, _: &mut Vec<_>| files[2].1 = new.clone();
    let has = |r: Result<String, String>, want: &str| {
        let e = r.expect_err(want);
        assert!(e.starts_with("Mac") && e.contains(want), "{want}: {e}");
    };
    assert_eq!(end("macos", &|_, _| {}), Ok(String::new()));

    has(end("macos", &programs(sample::arm64())), "--mac-arm64");
    assert_eq!(
        end("macos-arm64", &programs(sample::arm64())),
        Ok(String::new())
    );
    has(end("macos-arm64", &programs(sample::x64())), "--mac-intel");
    assert_eq!(
        end("macos-x64", &programs(sample::x64())),
        Ok(String::new())
    );
    has(end("macos-x64", &programs(sample::arm64())), "--mac-arm64");
    let intel = end("macos", &programs(sample::x64())).unwrap();
    assert!(
        intel.starts_with("Mac: this build is for Intel Macs only"),
        "{intel}"
    );

    let unsigned = sample::mac(0x0100_000c, 2, false);
    has(
        end("macos-arm64", &programs(unsigned)),
        "without a signature",
    );
    let library = end("macos", &|f, _| f[3].1 = sample::mac(0x0100_000c, 6, false)).unwrap();
    assert!(
        library.contains("these files have no signature"),
        "{library}"
    );

    has(end("macos", &|_, links| links.clear()), "Eng.framework");
    has(
        end("macos", &programs(sample::mac(18, 2, true))),
        "very old Macs",
    );

    // Helpers for the other kind of Mac don't count: the app's own program does.
    let both = |main: Vec<u8>, helper: Vec<u8>| {
        move |f: &mut Files, _: &mut Links| {
            f[2].1 = main.clone();
            f.push(("Game.app/Contents/MacOS/ffmpeg", helper.clone()));
        }
    };
    has(
        end("macos", &both(sample::arm64(), sample::x64())),
        "--mac-arm64",
    );
    has(
        end("macos-arm64", &both(sample::x64(), sample::arm64())),
        "--mac-intel",
    );
    has(
        end("macos-x64", &both(sample::arm64(), sample::x64())),
        "--mac-arm64",
    );
    let half = sample::universal(&[sample::x64(), sample::mac(0x0100_000c, 2, false)]);
    let intel = end("macos-x64", &both(sample::x64(), half)).unwrap();
    assert!(
        intel.contains("may refuse to load"),
        "only a warning: {intel}"
    );

    // A signature lists its files; one that isn't pushed makes macOS call the app damaged.
    let signed = |env: bool, include: bool| {
        move |f: &mut Files, _: &mut Links| {
            let list = b"<plist version=\"1.0\"><dict><key>files2</key><dict>\
                <key>Resources/a &amp; b.txt</key><dict/>\
                <key>Resources/.env</key><dict/>\
                <key>Frameworks/Eng.framework</key><dict/>\
                <key>Resources/he.lproj/x</key><dict><key>optional</key><true/></dict>\
                </dict></dict></plist>";
            f.push((
                "Game.app/Contents/_CodeSignature/CodeResources",
                list.to_vec(),
            ));
            f.push(("Game.app/Contents/Resources/a & b.txt", b"x".to_vec()));
            if env {
                f.push(("Game.app/Contents/Resources/.env", b"SECRET=1".to_vec()));
            }
            if include {
                f.push(("ludix.toml", b"include = [\".env\"]".to_vec()));
            }
        }
    };
    for env in [true, false] {
        let e = end("macos", &signed(env, false)).unwrap_err();
        assert!(e.contains("Game.app/Contents/Resources/.env"), "{e}");
        assert!(
            !e.contains("a & b") && !e.contains("lproj") && !e.contains("Eng"),
            "{e}"
        );
    }
    assert_eq!(end("macos", &signed(true, true)), Ok(String::new()));
    has(
        end("macos", &|f, _| {
            f.push((
                "ludix.toml",
                b"preserve = [\"Game.app/Contents/Info.plist\"]".to_vec(),
            ))
        }),
        "can't be under `preserve`",
    );
    let no_ticket = end("macos", &|f, _| drop(f.remove(1))).unwrap();
    assert!(
        no_ticket.starts_with("Mac: Game.app has no notarization ticket"),
        "{no_ticket}"
    );
}

#[test]
fn problems_of_every_folder_come_at_once() {
    let d = Dir::new();
    let mac = d.zip(
        "m.zip",
        &[
            (
                "Game",
                &sample::universal(&[sample::x64(), sample::arm64()]),
            ),
            ("e\u{301}", b"1"),
            ("\u{e9}", b"2"),
        ],
        &[],
    );
    let common = d.folder("c", &[("ludix.toml", b"remove = [\"x\"]")]);
    let empty = d.folder("empty", &[]);
    let missing = d.at("nowhere");
    let e = scan(&systems(
        &[("windows", &missing), ("macos", &mac), ("linux", &empty)],
        Some(&common),
    ))
    .unwrap_err();
    let lines: Vec<&str> = e.lines().collect();
    assert_eq!(lines.len(), 4, "{e}");
    assert!(
        lines[0].starts_with("Common files: `remove` belongs in"),
        "{e}"
    );
    assert!(
        lines[1].starts_with("Windows: ") && lines[1].contains("is not a directory or zip file"),
        "{e}"
    );
    assert!(
        lines[2].starts_with("Mac: ") && lines[2].contains("are the same name on some computers"),
        "{e}"
    );
    assert!(lines[3].starts_with("Linux: nothing to push"), "{e}");
}

#[test]
fn a_systems_own_settings_hold_for_the_common_files() {
    let d = Dir::new();
    let linux = d.folder(
        "l",
        &[
            ("Game", ELF),
            (
                "ludix.toml",
                b"preserve = [\"settings.ini\"]\nexecutable = [\"tool\"]",
            ),
        ],
    );
    let windows = d.folder("w", &[("Game.exe", b"MZ")]);
    let common = d.zip(
        "c.zip",
        &[
            ("settings.ini", b"x"),
            ("tool", b"?"),
            ("start", b"#!/bin/sh"),
        ],
        &[("go", "start")],
    );
    let (b, warnings) = scan(&systems(
        &[("windows", &windows), ("linux", &linux)],
        Some(&common),
    ))
    .unwrap();
    let file = |b: &Build, path: &str| b.files.iter().find(|f| f.path == path).unwrap().clone();
    use ludix_core::model::Policy;
    assert_eq!(file(&b[1], "settings.ini").policy, Policy::Preserve);
    assert_eq!(file(&b[0], "settings.ini").policy, Policy::Managed);
    assert!(file(&b[1], "tool").exec && file(&b[1], "start").exec);
    assert!(b[0].files.iter().all(|f| !f.exec) && b[0].links.is_empty());
    assert_eq!(b[1].links.len(), 1);
    assert_eq!(
        warnings,
        ["Windows: the links among the common files are left out: Windows builds can't have links"]
    );
}

#[cfg(unix)]
#[test]
fn folder_links() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let d = Dir::new();
    let l = d.folder("l", &[("Game", ELF), ("lib/a.so.1", b"?"), ("run", b"?")]);
    symlink("a.so.1", l.join("lib/a.so")).unwrap();
    symlink("lib", l.join("libs")).unwrap();
    std::fs::set_permissions(l.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(l.join("lib/a.so.1"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let (b, _) = one("linux", &l);
    assert_eq!(paths(&b), ["Game", "lib/a.so.1", "run"]);
    let links: Vec<(&str, &str)> = (b.links.iter())
        .map(|l| (l.path.as_str(), l.target.as_str()))
        .collect();
    assert_eq!(links, [("lib/a.so", "a.so.1"), ("libs", "lib")]);
    assert!(b.files[2].exec && !b.files[1].exec);
    // The folder may itself be a link to the build.
    symlink(&l, d.at("latest")).unwrap();
    assert_eq!(paths(&one("linux", &d.at("latest")).0), paths(&b));
    // A plain push leaves links out, as it always did.
    assert_eq!(
        paths(&scan(&Input::Plain(l)).unwrap().0[0]),
        ["Game", "lib/a.so.1", "run"]
    );
}

/// Which folders can be named together, checked by the real program before it needs a login.
#[test]
fn arguments() {
    let run = |args: &[&str]| {
        let out = assert_cmd::Command::cargo_bin("ldx")
            .unwrap()
            .args(["push", "--version", "1"])
            .args(args)
            .env("LUDIX_CONFIG_DIR", "no-such-folder")
            .env_remove("LUDIX_TOKEN")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for bad in [
        &[][..],
        &["a", "--mac", "b"],
        &["a", "--common", "b"],
        &["--common", "b"],
    ] {
        assert_eq!(run(bad).0, Some(2), "{bad:?}: {}", run(bad).1);
    }
    for good in [
        &["a"][..],
        &["--mac", "b"],
        &["--windows", "a", "--mac-intel", "b", "--common", "c"],
    ] {
        let (code, err) = run(good);
        assert_eq!(code, Some(1), "{good:?}: {err}");
        assert!(err.contains("not logged in"), "{good:?}: {err}");
    }
}
