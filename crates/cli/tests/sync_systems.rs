//! `ldx sync`, `verify` and `diff` with builds for several systems.

use std::path::Path;
use std::sync::{Arc, Mutex};

use ludix_cli::diff::{run_diff_at, DiffArgs, Label, Reports, Target, ToUpload};
use ludix_cli::game_build::Input;
use ludix_cli::syncing::{run_sync_at, run_verify_at, Endpoints, RemoteArgs};
use ludix_core::sign::SigningKey;
use ludix_core::system::{pick, runs_intel, Computer};
use ludix_core::testkit::{publish_systems, TestBuild};
use serde_json::{json, Value};

mod fake;
use fake::*;

/// The fake API (channels and releases) and CDN, one server.
struct World {
    cdn: tempfile::TempDir,
    key: SigningKey,
    releases: Arc<Mutex<Value>>,
    base: String,
}

const WIN: TestBuild = TestBuild {
    system: "windows",
    version: "1",
    files: &[("Game.exe", b"windows game"), ("a.pak", b"shared")],
    exec: &[],
    preserve: &[],
    links: &[],
    remove: &[],
};
const LINUX: TestBuild = TestBuild {
    system: "linux",
    files: &[("game", b"\x7fELF linux game"), ("a.pak", b"shared")],
    exec: &["game"],
    ..WIN
};
const MAC: TestBuild = TestBuild {
    system: "macos",
    files: &[("Game.app/Contents/MacOS/Game", b"mac game")],
    exec: &["Game.app/Contents/MacOS/Game"],
    ..WIN
};
const LINKED: TestBuild = TestBuild {
    links: &[("lib/libfoo.so", "libfoo.so.1")],
    files: &[("game", b"\x7fELF linux game"), ("lib/libfoo.so.1", b"foo")],
    ..LINUX
};

fn world(builds: &[TestBuild]) -> World {
    let cdn = tempfile::tempdir().unwrap();
    let key = SigningKey::from_seed([5; 32]);
    let releases = Arc::new(Mutex::new(json!([])));
    let (root, list, public_key) = (cdn.path().to_path_buf(), releases.clone(), key.public_b64());
    let (base, _) = fake_server(move |_, req| {
        let ok = |v: Value| (200, vec![], v.to_string());
        if req.path == p("") {
            return ok(json!({"project_id": PID, "name": "Test", "public_key": public_key}));
        }
        if req.path == p("/channels") {
            return ok(json!([]));
        }
        if req.path == p("/releases") {
            return ok(list.lock().unwrap().clone());
        }
        if req.path == p("/blobs/missing") {
            return ok(json!({"missing": req.body["sha256"]}));
        }
        // Blobs here are small and stored as they are, so every file is text.
        match std::fs::read(root.join(req.path.trim_start_matches('/'))) {
            Ok(b) => (200, vec![], String::from_utf8(b).expect("text")),
            Err(_) => (404, vec![], String::new()),
        }
    });
    let w = World {
        cdn,
        key,
        releases,
        base,
    };
    w.publish(1, builds);
    w
}

impl World {
    fn publish(&self, seq: u64, builds: &[TestBuild]) {
        publish_systems(self.cdn.path(), &self.key, PID, "live", seq, builds);
    }

    fn endpoints(&self) -> Endpoints {
        Endpoints {
            api: self.base.clone(),
            cdn: self.base.clone(),
        }
    }

    fn remote(&self, system: Option<&'static str>) -> RemoteArgs {
        RemoteArgs {
            project: PID.into(),
            public_key: self.key.public_b64(),
            channel: "live".into(),
            token: None,
            system,
        }
    }

    async fn sync(&self, dir: &Path, system: Option<&'static str>) -> Result<(), String> {
        run_sync_at(&self.endpoints(), &self.remote(system), dir, false)
            .await
            .map_err(|e| format!("{e:#}"))
    }

    async fn verify(&self, dir: &Path, system: Option<&'static str>) -> Result<usize, String> {
        run_verify_at(&self.endpoints(), &self.remote(system), dir)
            .await
            .map_err(|e| format!("{e:#}"))
    }

    async fn diff(&self, target: Target) -> anyhow::Result<Reports> {
        self.diff_with(target, None).await
    }

    /// Remembering the files' hashes in the folder `cache`.
    async fn diff_with(&self, target: Target, cache: Option<&Path>) -> anyhow::Result<Reports> {
        let args = DiffArgs {
            project: PID.into(),
            token: Some("ldx_t".into()),
            public_key: None,
            channel: "live".into(),
            config: None,
            json: false,
            verbose: false,
            rehash: false,
            hash_cache: cache.map(Path::to_path_buf),
        };
        run_diff_at(&self.endpoints(), &args, &target, &Captured::default()).await
    }
}

fn has(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

#[tokio::test]
async fn the_build_that_is_asked_for() {
    let w = world(&[WIN, MAC, LINUX]);
    for (system, file) in [
        ("windows", "Game.exe"),
        ("macos", "Game.app/Contents/MacOS/Game"),
        ("linux", "game"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        w.sync(dir.path(), Some(system)).await.unwrap();
        assert!(has(dir.path(), file), "{system}");
        assert_eq!(
            w.verify(dir.path(), None).await,
            Ok(0),
            "{system}: what the folder holds"
        );
        w.sync(dir.path(), None).await.unwrap();
        assert!(has(dir.path(), file), "{system}: syncing again keeps it");
    }
    let dir = tempfile::tempdir().unwrap();
    let none = w.sync(dir.path(), Some("macos-x64")).await.unwrap_err();
    assert_eq!(
        none,
        "channel live has no build for Mac (Intel). It has: Windows (windows), Mac (mac), Linux (linux)"
    );
    assert!(
        std::fs::read_dir(dir.path()).unwrap().next().is_none(),
        "nothing is touched"
    );
}

/// A folder made by an older `ldx` on any system, or a Windows build on another one, names no system.
#[tokio::test]
async fn a_folder_without_a_system_holds_the_windows_build() {
    let w = world(&[WIN]);
    let dir = tempfile::tempdir().unwrap();
    w.sync(dir.path(), None).await.unwrap(); // the only one there is
    let state = dir.path().join(".ludix/state.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("system");
    std::fs::write(&state, v.to_string()).unwrap();
    w.publish(
        2,
        &[
            TestBuild {
                version: "2",
                ..WIN
            },
            LINUX,
            MAC,
        ],
    );
    w.sync(dir.path(), None).await.unwrap();
    assert!(has(dir.path(), "Game.exe") && !has(dir.path(), "game"));
}

/// An old copy of the channel's pointer, from before it had a Linux build: said, and not an error.
#[tokio::test]
async fn an_old_pointer_is_not_a_missing_build() {
    let w = world(&[WIN, LINUX]);
    w.publish(
        3,
        &[
            TestBuild {
                version: "3",
                ..WIN
            },
            TestBuild {
                version: "3",
                ..LINUX
            },
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    w.sync(dir.path(), Some("linux")).await.unwrap();
    w.publish(1, &[WIN]);
    for asked in [Some("linux"), None] {
        w.sync(dir.path(), asked).await.unwrap();
        assert!(has(dir.path(), "game") && !has(dir.path(), "Game.exe"));
    }
}

/// A Windows copy, on a channel without a Windows build.
#[tokio::test]
async fn a_windows_copy_is_never_replaced() {
    let w = world(&[WIN]);
    let dir = tempfile::tempdir().unwrap();
    w.sync(dir.path(), None).await.unwrap();
    let state = dir.path().join(".ludix/state.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("system"); // as older versions wrote it
    std::fs::write(&state, v.to_string()).unwrap();
    w.publish(2, &[LINUX]);
    for asked in [None, Some("linux")] {
        let e = w.sync(dir.path(), asked).await.unwrap_err();
        assert!(e.contains("this folder holds the Windows build"), "{e}");
        assert!(has(dir.path(), "Game.exe") && !has(dir.path(), "game"));
    }
}

#[tokio::test]
async fn without_a_choice_this_computers_build_or_the_only_one() {
    let w = world(&[LINUX]);
    let dir = tempfile::tempdir().unwrap();
    w.sync(dir.path(), None).await.unwrap();
    assert!(
        has(dir.path(), "game"),
        "a mirror of the only build there is"
    );

    let w = world(&[WIN, MAC, LINUX]);
    let dir = tempfile::tempdir().unwrap();
    w.sync(dir.path(), None).await.unwrap();
    let own = pick(
        Computer::current(),
        &["windows", "macos", "linux"],
        runs_intel,
    )
    .unwrap();
    let file = match own {
        "windows" => "Game.exe",
        "macos" => "Game.app/Contents/MacOS/Game",
        _ => "game",
    };
    assert!(has(dir.path(), file), "{own}");

    // Two builds, neither for this computer.
    let others: Vec<TestBuild> = match own {
        "windows" => vec![MAC, LINUX],
        "macos" => vec![WIN, LINUX],
        _ => vec![WIN, MAC],
    };
    let dir = tempfile::tempdir().unwrap();
    let e = world(&others).sync(dir.path(), None).await.unwrap_err();
    assert!(
        e.contains("no build for this computer") && e.ends_with("Choose one with --system"),
        "{e}"
    );
}

#[tokio::test]
async fn a_folder_of_another_system_is_left_alone() {
    let w = world(&[WIN, MAC, LINUX]);
    let dir = tempfile::tempdir().unwrap();
    w.sync(dir.path(), Some("linux")).await.unwrap();
    let e = w.sync(dir.path(), Some("macos")).await.unwrap_err();
    assert!(e.contains("use another folder"), "{e}");
    assert!(has(dir.path(), "game"));
}

#[cfg(windows)]
#[tokio::test]
async fn links_on_windows_are_refused_and_not_called_missing() {
    let w = world(&[WIN, LINKED]);
    let dir = tempfile::tempdir().unwrap();
    for e in [
        w.sync(dir.path(), Some("linux")).await.unwrap_err(),
        w.verify(dir.path(), Some("linux")).await.unwrap_err(),
    ] {
        assert!(e.contains("sync it on a Mac or Linux computer"), "{e}");
    }
}

fn write(dir: &Path, files: &[(&str, &[u8])]) {
    for (name, data) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }
}

#[tokio::test]
async fn diff_compares_each_system_with_its_own_build() {
    // The channel's Linux build is an older version than its Windows one, and there is no Mac build.
    let w = world(&[
        TestBuild {
            version: "2",
            ..WIN
        },
        LINUX,
    ]);
    let game = tempfile::tempdir().unwrap();
    write(
        game.path(),
        &[
            ("win/Game.exe", b"windows game"),
            ("win/a.pak", b"new shared"),
            ("linux/game", b"\x7fELF linux game"),
            ("linux/a.pak", b"new shared"),
            ("linux/start.sh", b"#!/bin/sh\n"),
        ],
    );
    let input = Input::Systems {
        builds: vec![
            ("windows", game.path().join("win")),
            ("linux", game.path().join("linux")),
        ],
        common: None,
    };
    // Old files: their hashes are remembered. The second time they are taken from there.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for name in [
        "win/Game.exe",
        "win/a.pak",
        "linux/game",
        "linux/a.pak",
        "linux/start.sh",
    ] {
        let f = std::fs::File::options()
            .write(true)
            .open(game.path().join(name))
            .unwrap();
        f.set_modified(old).unwrap();
    }
    let cache = tempfile::tempdir().unwrap();
    let target = Target::Builds(input);
    let first = w
        .diff_with(target.clone(), Some(cache.path()))
        .await
        .unwrap();
    assert!(
        std::fs::read_dir(cache.path()).unwrap().next().is_some(),
        "remembered"
    );
    let r = w.diff_with(target, Some(cache.path())).await.unwrap();
    assert_eq!(first.json(), r.json());
    let Reports::Systems { list, upload, .. } = &r else {
        panic!("{r:?}")
    };
    let versions: Vec<_> = (list.iter())
        .map(|r| match &r.old {
            Label::Channel { version, .. } => (r.system.as_str(), version.as_str()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(versions, [("windows", "2"), ("linux", "1")]);
    let (win, linux) = (&list[0].diff, &list[1].diff);
    assert_eq!(
        (win.added.len(), win.changed.len(), win.unchanged.len()),
        (0, 1, 1)
    );
    assert_eq!((linux.added.len(), linux.changed.len()), (1, 1));
    assert!(
        linux.exec.is_empty(),
        "the program was found again: it still may run"
    );
    // "new shared" once, and the script.
    assert_eq!(
        *upload,
        Some(ToUpload::Exact {
            files: 2,
            bytes: 20
        })
    );
    assert!(r.differs());

    let lines = r.lines(false);
    assert!(
        lines[0].starts_with("Windows: ") && lines[0].ends_with("compared with channel live (2)")
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Linux: ") && l.ends_with("(1)")),
        "{lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("To upload")).count(),
        1
    );
    let v = r.json();
    assert_eq!(v["differs"], true);
    assert_eq!(v["upload"], json!({"files": 2, "bytes": 20, "exact": true}));
    assert_eq!(v["systems"]["linux"]["added"][0]["path"], "start.sh");
    assert_eq!(v["systems"]["linux"]["links_added"], json!([]));
    assert_eq!(v["systems"]["windows"].get("links_added"), None);
}

#[tokio::test]
async fn diff_with_a_channel_that_has_no_such_build() {
    let w = world(&[WIN]);
    let game = tempfile::tempdir().unwrap();
    write(game.path(), &[("game", b"\x7fELF linux game")]);
    let input = Input::Systems {
        builds: vec![("linux", game.path().into())],
        common: None,
    };
    let r = w.diff(Target::Builds(input)).await.unwrap();
    let text = r.lines(false).join("\n");
    assert!(
        text.contains("channel live (no Linux build yet)") && text.contains("1 new file"),
        "{text}"
    );

    // `--windows` alone is an ordinary Windows push, and so is its report.
    write(
        game.path(),
        &[("win/Game.exe", b"windows game"), ("win/a.pak", b"shared")],
    );
    let input = Input::Systems {
        builds: vec![("windows", game.path().join("win"))],
        common: None,
    };
    let r = w.diff(Target::Builds(input)).await.unwrap();
    assert!(matches!(&r, Reports::One(_)) && !r.differs(), "{r:?}");
}

#[tokio::test]
async fn diff_of_two_versions() {
    let w = world(&[WIN, LINKED]);
    let two = |b: TestBuild<'static>| TestBuild { version: "2", ..b };
    w.publish(
        2,
        &[
            two(WIN),
            two(MAC),
            two(TestBuild {
                exec: &[],
                files: &[
                    ("game", b"\x7fELF linux game"),
                    ("lib/libfoo.so.1", b"foo"),
                    ("lib/libfoo.so.2", b"foo"),
                ],
                links: &[
                    ("lib/libbar.so", "libfoo.so.1"),
                    ("lib/libfoo.so", "libfoo.so.2"),
                ],
                ..LINKED
            }),
        ],
    );
    let release = |v: &str, systems: Value| json!({"release_id": format!("rel_{v}"), "version": v, "status": "published", "systems": systems});
    *w.releases.lock().unwrap() = json!([
        release("2", json!(["windows", "macos", "linux"])),
        release("1", json!(["windows", "linux"])),
    ]);
    let versions = || Target::Releases {
        old: "1".into(),
        new: "2".into(),
    };
    let r = w.diff(versions()).await.unwrap();
    let text = r.lines(false).join("\n");
    for want in [
        "Windows: 2 compared with 1",
        "Mac: only 2 has a build",
        "! game  can't be run any more",
        "+ lib/libbar.so -> libfoo.so.1",
        "~ lib/libfoo.so -> libfoo.so.2 (was libfoo.so.1)",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    assert!(!text.contains("To upload"));
    let v = r.json();
    assert_eq!(v["only_in"], json!({"macos": "2"}));
    assert_eq!(
        v["systems"]["linux"]["run_permission_changed"],
        json!([{"path": "game", "to": false}])
    );

    // An older server names no systems: Windows alone, reported as it always was.
    let old =
        |v: &str| json!({"release_id": format!("rel_{v}"), "version": v, "status": "published"});
    *w.releases.lock().unwrap() = json!([old("2"), old("1")]);
    let r = w.diff(versions()).await.unwrap();
    assert!(matches!(&r, Reports::One(_)) && !r.differs(), "{r:?}");
}
