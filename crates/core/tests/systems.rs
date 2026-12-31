//! Syncing Mac and Linux builds: links, run permission, spelling changes, and switching builds.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

use ludix_core::fetch::DirFetcher;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::state::LocalState;
use ludix_core::sync::{
    check, sync, verify_install, CheckResult, Remote, SyncOptions, SyncOutcome, VerifyResult,
};
use ludix_core::system::NoBuild;
use ludix_core::testkit::{publish_systems, sync_with_fs, Fs, RealFs, TestBuild};
use ludix_core::CoreError;
use tempfile::TempDir;

const PID: &str = "prj_sys";
const CH: &str = "live";

struct Rig {
    srv: TempDir,
    inst: TempDir,
    key: SigningKey,
    seq: u64,
}

fn rig() -> Rig {
    Rig {
        srv: tempfile::tempdir().unwrap(),
        inst: tempfile::tempdir().unwrap(),
        key: SigningKey::from_seed([3; 32]),
        seq: 0,
    }
}

fn opts(system: &str) -> SyncOptions {
    let mut o = SyncOptions::new(CH);
    o.system = Some(system.into());
    o
}

impl Rig {
    fn publish(&mut self, builds: &[TestBuild]) {
        self.seq += 1;
        publish_systems(self.srv.path(), &self.key, PID, CH, self.seq, builds);
    }
    fn remote(&self) -> Remote {
        let key = PublicKey::from_base64(&self.key.public_b64()).unwrap();
        let mut r = Remote::new(
            Arc::new(DirFetcher::new(self.srv.path().into())),
            PID.into(),
            key,
        );
        r.pointer_retry_delays = vec![];
        r
    }
    async fn sync(&self, system: &str) -> Result<SyncOutcome, CoreError> {
        sync(&self.remote(), self.inst.path(), &opts(system), |_| {}).await
    }
    async fn updated(&self, system: &str) {
        let out = self.sync(system).await.unwrap();
        assert!(matches!(out, SyncOutcome::Updated { .. }), "{out:?}");
        assert_eq!(self.sync(system).await.unwrap(), SyncOutcome::UpToDate);
        let check = check(&self.remote(), self.inst.path(), &opts(system))
            .await
            .unwrap();
        assert_eq!(check, CheckResult::UpToDate);
    }
    async fn problems(&self, system: &str) -> (Vec<String>, Vec<String>) {
        match verify_install(&self.remote(), self.inst.path(), &opts(system))
            .await
            .unwrap()
        {
            VerifyResult::Verified(r) => {
                (r.problems.into_iter().map(|(p, _)| p).collect(), r.extra)
            }
            other => panic!("{other:?}"),
        }
    }
    fn tree(&self) -> BTreeMap<String, String> {
        tree(self.inst.path())
    }
    fn state(&self) -> LocalState {
        LocalState::load(self.inst.path()).unwrap()
    }
}

/// Every entry but `.ludix`: a file's content (`*` first when it may be run), `-> target` or `/`.
fn tree(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for ent in fs::read_dir(dir).unwrap() {
            let p = ent.unwrap().path();
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if rel == ".ludix" {
                continue;
            }
            let meta = fs::symlink_metadata(&p).unwrap();
            let what = if meta.is_symlink() {
                format!("-> {}", fs::read_link(&p).unwrap().display())
            } else if meta.is_dir() {
                walk(root, &p, out);
                "/".into()
            } else {
                let run = if can_run(&meta) { "*" } else { "" };
                format!("{run}{}", String::from_utf8_lossy(&fs::read(&p).unwrap()))
            };
            out.insert(rel, what);
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[cfg(unix)]
fn can_run(m: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
fn can_run(_: &fs::Metadata) -> bool {
    false
}

const WIN: TestBuild = TestBuild {
    system: "windows",
    version: "1",
    files: &[("Game.exe", b"win"), ("data.pak", b"shared")],
    exec: &[],
    preserve: &[],
    links: &[],
    remove: &[],
};
const LINUX: TestBuild = TestBuild {
    system: "linux",
    files: &[("game", b"elf"), ("data.pak", b"shared")],
    exec: &["game"],
    ..WIN
};

#[tokio::test]
async fn each_system_gets_its_own_files() {
    let mut r = rig();
    r.publish(&[WIN, LINUX]);
    r.updated("linux").await;
    assert_eq!(r.tree().keys().collect::<Vec<_>>(), ["data.pak", "game"]);
    #[cfg(unix)]
    assert_eq!(r.tree()["game"], "*elf");
    let raw = fs::read_to_string(r.inst.path().join(".ludix/state.json")).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        (&raw["schema"], &raw["system"]),
        (&2.into(), &"linux".into())
    );
    // Older versions delete what they find under `files`.
    assert!(
        raw["files"].is_null() && raw["release_id"].is_null(),
        "{raw}"
    );
    // The other system moves on alone: nothing to do here.
    r.publish(&[
        TestBuild {
            version: "2",
            files: &[("Game.exe", b"win 2")],
            ..WIN
        },
        LINUX,
    ]);
    assert_eq!(r.sync("linux").await.unwrap(), SyncOutcome::UpToDate);
}

/// With nothing asked for, this computer's own build is taken, or none.
#[tokio::test]
async fn the_computer_picks() {
    let mac = TestBuild {
        system: "macos",
        files: &[("mac", b"m")],
        exec: &[],
        ..LINUX
    };
    let mut r = rig();
    r.publish(&[WIN, LINUX, mac]);
    let auto = SyncOptions::new(CH);
    sync(&r.remote(), r.inst.path(), &auto, |_| {})
        .await
        .unwrap();
    let mine = if cfg!(windows) {
        "Game.exe"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "game"
    };
    if cfg!(any(windows, target_os = "macos", target_arch = "x86_64")) {
        assert!(r.tree().contains_key(mine), "{:?}", r.tree());
    }

    let mut r = rig();
    r.publish(&[if cfg!(windows) { LINUX } else { WIN }]);
    let e = check(&r.remote(), r.inst.path(), &auto).await.unwrap_err();
    assert!(
        matches!(e, CoreError::NoBuild(NoBuild::NotOffered)),
        "{e:?}"
    );
    let e = sync(&r.remote(), r.inst.path(), &auto, |_| {})
        .await
        .unwrap_err();
    assert!(
        matches!(e, CoreError::NoBuild(NoBuild::NotOffered)),
        "{e:?}"
    );
    assert!(r.tree().is_empty());
}

#[tokio::test]
async fn a_folder_with_another_systems_copy_is_refused() {
    let mut r = rig();
    r.publish(&[WIN, LINUX]);
    r.updated("linux").await;
    let before = r.tree();
    for system in ["windows", "macos"] {
        if system == "macos" {
            r.publish(&[TestBuild { system, ..LINUX }]);
        }
        let e = r.sync(system).await.unwrap_err();
        assert!(matches!(e, CoreError::WrongSystem { .. }), "{e:?}");
        assert!(check(&r.remote(), r.inst.path(), &opts(system))
            .await
            .is_err());
    }
    assert_eq!(r.tree(), before);
}

/// State without a system: from an older launcher, an older `ldx`, or a Windows build asked for elsewhere.
#[tokio::test]
async fn an_unmarked_folder_may_take_any_build() {
    let mut r = rig();
    r.publish(&[WIN, LINUX]);
    r.updated("windows").await;
    let mut st = r.state();
    assert_eq!(st.system.as_deref(), cfg!(windows).then_some("windows"));
    st.system = None;
    st.save(r.inst.path()).unwrap();
    // One release id for both, and still an update.
    r.updated("linux").await;
    assert_eq!(r.tree().keys().collect::<Vec<_>>(), ["data.pak", "game"]);
}

/// A 32-bit PC gets the separate 32-bit build of a version it has, and goes back when that is dropped.
#[tokio::test]
async fn the_32_bit_windows_build_replaces_the_common_one() {
    let x86 = TestBuild {
        system: "windows-x86",
        files: &[("Game32.exe", b"win 32"), ("data.pak", b"shared")],
        ..WIN
    };
    let mut r = rig();
    fs::write(r.inst.path().join("mine.sav"), "mine").unwrap();
    r.publish(&[WIN]);
    r.updated("windows").await;
    r.publish(&[WIN, x86]);
    let names = |r: &Rig| r.tree().into_keys().collect::<Vec<_>>();
    // Off Windows the first install has no stamp, which any build may follow too.
    r.updated("windows-x86").await;
    assert_eq!(names(&r), ["Game32.exe", "data.pak", "mine.sav"]);
    r.updated("windows").await;
    assert_eq!(names(&r), ["Game.exe", "data.pak", "mine.sav"]);
}

#[tokio::test]
async fn a_better_mac_build_is_an_update_of_the_same_version() {
    let mut r = rig();
    let intel = TestBuild {
        system: "macos-x64",
        files: &[
            ("Game", b"intel"),
            ("only-intel", b"x"),
            ("data.pak", b"shared"),
            ("user.cfg", b"default"),
        ],
        preserve: &["user.cfg"],
        ..WIN
    };
    let arm = TestBuild {
        system: "macos-arm64",
        files: &[("Game", b"arm"), ("data.pak", b"shared")],
        ..WIN
    };
    r.publish(&[intel, arm]);
    r.updated("macos-x64").await;
    fs::write(r.inst.path().join("user.cfg"), "mine").unwrap();
    fs::write(r.inst.path().join("save.dat"), "save").unwrap();
    let c = check(&r.remote(), r.inst.path(), &opts("macos-arm64"))
        .await
        .unwrap();
    let CheckResult::UpdateAvailable {
        download_files: 1,
        delete: 1,
        ..
    } = c
    else {
        panic!("{c:?}")
    };
    r.updated("macos-arm64").await;
    let t = r.tree();
    assert_eq!(
        t.keys().collect::<Vec<_>>(),
        ["Game", "data.pak", "save.dat", "user.cfg"]
    );
    assert_eq!(
        (t["Game"].as_str(), t["user.cfg"].as_str()),
        ("arm", "mine")
    );
}

#[tokio::test]
async fn names_that_change_only_in_spelling() {
    let v1 = TestBuild {
        system: "macos",
        files: &[
            ("Data/Pack.bin", b"one"),
            ("Data/Same.bin", b"same"),
            ("Data/caf\u{e9}.bin", b"accent"),
            ("Data/User.cfg", b"default"),
        ],
        preserve: &["Data/User.cfg"],
        ..WIN
    };
    let v2 = TestBuild {
        version: "2",
        files: &[
            ("data/pack.bin", b"two"),
            ("data/same.bin", b"same"),
            ("data/cafe\u{301}.bin", b"accent"),
            ("data/user.cfg", b"new default"),
        ],
        preserve: &["data/user.cfg"],
        ..v1
    };
    let mut r = rig();
    r.publish(&[v1]);
    r.updated("macos").await;
    fs::write(r.inst.path().join("Data/User.cfg"), "mine").unwrap();
    r.publish(&[v2]);
    r.updated("macos").await;
    let t = r.tree();
    assert_eq!(
        t.keys().collect::<Vec<_>>(),
        [
            "data",
            "data/cafe\u{301}.bin",
            "data/pack.bin",
            "data/same.bin",
            "data/user.cfg"
        ]
    );
    assert_eq!(
        (t["data/pack.bin"].as_str(), t["data/user.cfg"].as_str()),
        ("two", "mine")
    );
}

/// An update announced a file and stopped before writing it. Whatever is there later isn't ours.
#[tokio::test]
async fn a_file_the_player_makes_after_a_failed_update_is_theirs() {
    let v2 = TestBuild {
        version: "2",
        files: &[("game", b"elf"), ("data.pak", b"shared"), ("new/a", b"new")],
        ..LINUX
    };
    for uninstall in [false, true] {
        let mut r = rig();
        r.publish(&[LINUX]);
        r.updated("linux").await;
        r.publish(&[v2]);
        fs::remove_dir_all(r.srv.path().join("p").join(PID).join("blobs")).unwrap();
        r.sync("linux").await.unwrap_err();
        assert_eq!(r.state().installed_bytes(), 9);
        fs::create_dir_all(r.inst.path().join("new")).unwrap();
        fs::write(r.inst.path().join("new/a"), "mine").unwrap();
        if uninstall {
            ludix_core::uninstall::remove_install(r.inst.path()).unwrap();
        } else {
            r.publish(&[LINUX]);
            r.updated("linux").await;
        }
        assert_eq!(r.tree()["new/a"], "mine");
    }
}

/// The player has a file whose name only differs from ours in spelling: possible where the disk tells them apart.
#[tokio::test]
#[cfg(target_os = "linux")]
async fn the_players_file_with_our_new_spelling_survives_a_failed_update() {
    let v1 = TestBuild {
        files: &[("Data.bin", b"ours")],
        exec: &[],
        ..LINUX
    };
    let v2 = TestBuild {
        version: "2",
        files: &[("data.bin", b"ours 2")],
        ..v1
    };
    let mut r = rig();
    r.publish(&[v1]);
    r.updated("linux").await;
    fs::write(r.inst.path().join("data.bin"), "mine").unwrap();
    r.publish(&[v2]);
    fs::remove_dir_all(r.srv.path().join("p").join(PID).join("blobs")).unwrap();
    r.sync("linux").await.unwrap_err();
    r.publish(&[TestBuild {
        version: "3",
        files: &[("other", b"x")],
        ..v1
    }]);
    r.updated("linux").await;
    assert_eq!(r.tree()["data.bin"], "mine");
}

/// Windows and Linux keep two encodings of an accent apart: the player's file isn't the one to rename.
#[tokio::test]
#[cfg(not(target_os = "macos"))]
async fn a_rename_leaves_the_other_accent_encoding_alone() {
    let v1 = TestBuild {
        files: &[("Cafe\u{301}.pak", b"ours")],
        ..WIN
    };
    let v2 = TestBuild {
        version: "2",
        files: &[("cafe\u{301}.pak", b"ours")],
        ..WIN
    };
    let mut r = rig();
    r.publish(&[v1]);
    r.updated("windows").await;
    fs::write(r.inst.path().join("caf\u{e9}.pak"), "mine").unwrap();
    r.publish(&[v2]);
    r.updated("windows").await;
    let t = r.tree();
    assert_eq!(t.len(), 2, "{t:?}");
    assert_eq!(t["caf\u{e9}.pak"], "mine");
    assert_eq!(t["cafe\u{301}.pak"], "ours");
}

/// A private channel's server is asked for the files by the release alone, not by the manifest's name.
#[tokio::test]
async fn private_channels_name_the_release_not_the_system() {
    use ludix_core::play::PlayFetcher;
    use ludix_core::testkit::FakePlayApi;
    let mut r = rig();
    r.publish(&[WIN, LINUX]);
    let api = FakePlayApi::start(r.srv.path()).await;
    let fetcher = PlayFetcher::with_token(api.api.clone(), "t".into()).for_channel(PID, CH);
    let mut remote = r.remote();
    remote.fetcher = Arc::new(fetcher);
    sync(&remote, r.inst.path(), &opts("linux"), |_| {})
        .await
        .unwrap();
    assert_eq!(r.tree().keys().collect::<Vec<_>>(), ["data.pak", "game"]);
    let asked: Vec<String> = api.url_batches().into_iter().map(|(id, _)| id).collect();
    assert_eq!(asked, ["rel_1"]);
}

/// Stops working at the `left`-th change, for good: what a killed launcher leaves.
struct Dies {
    left: AtomicIsize,
}

impl Dies {
    fn step(&self) -> io::Result<()> {
        if self.left.fetch_sub(1, Ordering::SeqCst) > 0 {
            Ok(())
        } else {
            Err(io::Error::other("killed"))
        }
    }
}

impl Fs for Dies {
    fn write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        if self.step().is_err() {
            // Half a file, as a kill in the middle leaves it.
            let _ = fs::write(path, &data[..data.len() / 2]);
            return Err(io::Error::other("killed"));
        }
        fs::write(path, data) // no fsync: thousands of these
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.rename(from, to))
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.remove_file(path))
    }
    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.remove_dir_all(path))
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.create_dir_all(path))
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.remove_dir(path))
    }
    fn set_exec(&self, path: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.set_exec(path))
    }
    fn symlink(&self, target: &str, link: &Path) -> io::Result<()> {
        self.step().and_then(|_| RealFs.symlink(target, link))
    }
}

/// `from` is installed; the update to `to` is killed at every step in turn; then either the same update or one to
/// `then` runs. The folder must end up as a fresh install, plus the player's own file.
async fn killed_everywhere(
    from: TestBuild<'static>,
    to: TestBuild<'static>,
    then: TestBuild<'static>,
) {
    let what = format!(
        "{} to {} killed, then {}",
        from.version, to.version, then.version
    );
    let sys = from.system;
    let mut fresh = rig();
    fresh.publish(&[then]);
    fresh.updated(sys).await;
    let mut want = fresh.tree();
    want.insert("mine.sav".into(), "mine".into());
    for steps in 0.. {
        let mut r = rig();
        r.publish(&[from]);
        r.sync(sys).await.unwrap();
        fs::write(r.inst.path().join("mine.sav"), "mine").unwrap();
        r.publish(&[to]);
        let dies = Arc::new(Dies {
            left: AtomicIsize::new(steps as isize),
        });
        let first = sync_with_fs(&r.remote(), r.inst.path(), &opts(sys), dies, |_| {}).await;
        let left = r.tree();
        r.publish(&[then]);
        if let Err(e) = r.sync(sys).await {
            panic!(
                "{what}, at step {steps}: {e:?}\nleft by the kill: {left:?}\nnow: {:?}",
                r.tree()
            );
        }
        assert_eq!(
            r.sync(sys).await.unwrap(),
            SyncOutcome::UpToDate,
            "{what}, at step {steps}"
        );
        let mut got = r.tree();
        // An empty folder may stay behind after a kill.
        got.retain(|p, w| w != "/" || want.contains_key(p));
        assert_eq!(got, want, "{what}, at step {steps}");
        let (problems, extra) = r.problems(sys).await;
        assert!(
            problems.is_empty() && extra.is_empty(),
            "{what}: {problems:?} {extra:?}"
        );
        if first.is_ok() {
            assert!(
                steps > 3 || from.version == to.version,
                "{what}: only {steps} steps"
            );
            return;
        }
        assert!(steps < 500, "{what}: never finishes: {first:?}");
    }
}

/// Every pair of versions, followed by a third: with `full` each one, otherwise the first, the second and one more.
async fn all_orders(versions: Vec<TestBuild<'static>>, full: bool) {
    let n = versions.len();
    let mut set = tokio::task::JoinSet::new();
    for from in 0..n {
        for to in (0..n).filter(|to| *to != from) {
            let other = (0..n).find(|v| *v != from && *v != to).unwrap();
            for then in (0..n).filter(|v| full || [from, to, other].contains(v)) {
                // Each keeps several files open.
                if set.len() >= 24 {
                    set.join_next().await.unwrap().unwrap();
                }
                set.spawn(killed_everywhere(
                    versions[from],
                    versions[to],
                    versions[then],
                ));
            }
        }
    }
    while let Some(r) = set.join_next().await {
        r.unwrap();
    }
}

const PLAIN: TestBuild = TestBuild {
    system: "macos",
    version: "plain",
    files: &[
        ("Game.app/Game", b"plain"),
        ("Game.app/Data/one.pak", b"one"),
        ("Game.app/Data/old.pak", b"old"),
    ],
    exec: &["Game.app/Game"],
    preserve: &[],
    links: &[],
    remove: &[],
};
const RESPELLED: TestBuild = TestBuild {
    version: "respelled",
    files: &[
        ("Game.app/Game", b"game 2"),
        ("Game.app/data/One.pak", b"one"),
        ("Game.app/data/new.pak", b"new"),
    ],
    ..PLAIN
};
const BARE: TestBuild = TestBuild {
    version: "bare",
    files: &[("Game.app/Game", b"bare")],
    exec: &[],
    ..PLAIN
};

#[tokio::test(flavor = "multi_thread")]
async fn an_update_killed_at_any_step_leaves_nothing_wrong() {
    all_orders(vec![PLAIN, RESPELLED, BARE], true).await;
}

/// `Data` is a file here, and `Game` a folder.
const SWAPPED: TestBuild = TestBuild {
    version: "swapped",
    files: &[
        ("Game.app/Data", b"one file"),
        ("Game.app/Game/deep/run", b"run"),
        ("Game.app/Game/x", b"x"),
    ],
    exec: &["Game.app/Game/deep/run"],
    ..PLAIN
};

#[tokio::test(flavor = "multi_thread")]
async fn files_that_become_folders_killed_at_any_step() {
    all_orders(vec![PLAIN, SWAPPED, BARE], true).await;
}

#[tokio::test]
async fn files_and_folders_swap_on_every_system() {
    for system in ["windows", "linux"] {
        let (a, b) = (
            TestBuild {
                system,
                exec: &[],
                ..PLAIN
            },
            TestBuild {
                system,
                exec: &[],
                ..SWAPPED
            },
        );
        let mut r = rig();
        for build in [a, b, a] {
            r.publish(&[build]);
            r.updated(system).await;
            let files: Vec<String> = r
                .tree()
                .into_iter()
                .filter(|(_, w)| w != "/")
                .map(|(p, _)| p)
                .collect();
            let mut want: Vec<&str> = build.files.iter().map(|f| f.0).collect();
            want.sort();
            assert_eq!(files, want, "{system} {}", build.version);
        }
    }
}

/// The state of a Windows build doesn't say what an update was about to write, so what a killed one left may be moved
/// aside.
#[tokio::test]
async fn a_swap_on_windows_killed_at_any_step_can_be_retried() {
    let windows = |b| TestBuild {
        system: "windows",
        exec: &[],
        ..b
    };
    let (plain, swapped) = (windows(PLAIN), windows(SWAPPED));
    for (from, to) in [(plain, swapped), (swapped, plain)] {
        for then in [from, to] {
            for steps in 0.. {
                let what = format!(
                    "to {} killed at step {steps}, then {}",
                    to.version, then.version
                );
                let mut r = rig();
                r.publish(&[from]);
                r.sync("windows").await.unwrap();
                r.publish(&[to]);
                let dies = Arc::new(Dies {
                    left: AtomicIsize::new(steps),
                });
                let first =
                    sync_with_fs(&r.remote(), r.inst.path(), &opts("windows"), dies, |_| {}).await;
                r.publish(&[then]);
                r.sync("windows")
                    .await
                    .unwrap_or_else(|e| panic!("{what}: {e:?}"));
                assert_eq!(
                    r.sync("windows").await.unwrap(),
                    SyncOutcome::UpToDate,
                    "{what}"
                );
                let mut got = r.tree();
                got.retain(|p, w| w != "/" && !p.split('/').any(|n| n.contains(".old")));
                let want: BTreeMap<String, String> = then
                    .files
                    .iter()
                    .map(|(p, d)| (p.to_string(), String::from_utf8_lossy(d).into_owned()))
                    .collect();
                assert_eq!(got, want, "{what}");
                assert_eq!(r.problems("windows").await, (vec![], vec![]), "{what}");
                if first.is_ok() {
                    assert!(steps > 3, "{what}");
                    break;
                }
            }
        }
    }
}

/// Windows and a Mac see one folder here, and one file in its place.
#[tokio::test]
#[cfg(not(target_os = "linux"))]
async fn a_file_where_a_folder_with_two_spellings_goes() {
    let mut r = rig();
    fs::write(r.inst.path().join("data"), "mine").unwrap();
    r.publish(&[TestBuild {
        files: &[("Data/a", b"a"), ("data/b", b"b")],
        ..WIN
    }]);
    r.updated("windows").await;
    let mut files = r.tree();
    files.retain(|_, w| w != "/");
    // The folder has the spelling of whichever file was written first.
    let files: BTreeMap<String, String> = files
        .into_iter()
        .map(|(p, w)| (p.to_lowercase(), w))
        .collect();
    let want = [("data.old", "mine"), ("data/a", "a"), ("data/b", "b")];
    assert_eq!(files, want.map(|(p, w)| (p.into(), w.into())).into());
}

/// What isn't ours is kept beside the game, and out of the app.
#[tokio::test]
async fn the_players_files_in_the_way_are_moved_aside() {
    for system in ["windows", "macos"] {
        let mut r = rig();
        r.publish(&[TestBuild {
            system,
            exec: &[],
            ..PLAIN
        }]);
        r.updated(system).await;
        fs::write(r.inst.path().join("Game.app/Data/mine.sav"), "mine").unwrap();
        r.publish(&[TestBuild {
            system,
            exec: &[],
            ..SWAPPED
        }]);
        r.updated(system).await;
        let tree = r.tree();
        assert_eq!(tree["Game.app/Data"], "one file");
        assert_eq!(tree["Data.old/mine.sav"], "mine");

        // Without the state nothing is known to be ours.
        fs::remove_dir_all(r.inst.path().join(".ludix")).unwrap();
        r.publish(&[TestBuild {
            system,
            exec: &[],
            ..PLAIN
        }]);
        r.updated(system).await;
        let tree = r.tree();
        assert_eq!(tree["Game.app/Data/one.pak"], "one");
        assert_eq!(tree["Data.old2"], "one file");
        assert!(tree.keys().any(|p| p == "Game.old/x"), "{tree:?}");
    }
}

#[cfg(unix)]
mod links {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    const FW_A: TestBuild = TestBuild {
        version: "fw-a",
        files: &[
            ("Game.app/Game", b"fw a"),
            ("Game.app/F.framework/Versions/A/F", b"lib a"),
            ("Game.app/F.framework/Versions/A/Res/x", b"res"),
        ],
        exec: &["Game.app/Game", "Game.app/F.framework/Versions/A/F"],
        links: &[
            ("Game.app/F.framework/Versions/Current", "A"),
            ("Game.app/F.framework/F", "Versions/Current/F"),
            ("Game.app/F.framework/Res", "Versions/Current/Res"),
        ],
        ..PLAIN
    };
    const FW_B: TestBuild = TestBuild {
        version: "fw-b",
        files: &[
            ("Game.app/Game", b"fw b"),
            ("Game.app/F.framework/Versions/B/F", b"lib b"),
        ],
        exec: &["Game.app/Game", "Game.app/F.framework/Versions/B/F"],
        links: &[
            ("Game.app/F.framework/Versions/Current", "B"),
            ("Game.app/F.framework/F", "Versions/Current/F"),
        ],
        ..PLAIN
    };
    /// Every link of `FW_A` is a real folder or file here, partly with the same content.
    const COPIES: TestBuild = TestBuild {
        version: "copies",
        files: &[
            ("Game.app/Game", b"fw a"),
            ("Game.app/F.framework/Versions/A/F", b"lib a"),
            ("Game.app/F.framework/Versions/Current/F", b"lib a"),
            ("Game.app/F.framework/Versions/Current/Res/x", b"other"),
            ("Game.app/F.framework/F", b"lib a"),
            ("Game.app/F.framework/Res/x", b"res"),
        ],
        exec: FW_A.exec,
        links: &[],
        ..PLAIN
    };
    /// Links where others have folders, spelled differently.
    const TURNED: TestBuild = TestBuild {
        version: "turned",
        files: &[
            ("Game.app/Game", b"turned"),
            ("Game.app/packs/one.pak", b"one"),
            ("Game.app/packs/old.pak", b"old 2"),
        ],
        links: &[
            ("Game.app/data", "packs"),
            ("Game.app/F.framework", "packs"),
        ],
        ..PLAIN
    };

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_killed_at_any_step_leaves_nothing_wrong() {
        all_orders(vec![PLAIN, FW_A, FW_B, COPIES, TURNED], false).await;
    }

    /// A folder becomes a link to a file, or a link to a folder with a link of the same name; a file becomes a link
    /// spelled differently.
    const NESTED: TestBuild = TestBuild {
        version: "nested",
        files: &[
            ("Game.app/Game", b"nested"),
            ("Game.app/tools/run", b"run"),
            ("Game.app/l/x", b"x"),
            ("Game.app/Libx", b"x"),
        ],
        links: &[("Game.app/l/m", "x")],
        ..PLAIN
    };
    const MOVED: TestBuild = TestBuild {
        version: "moved",
        files: &[("Game.app/Game", b"moved"), ("Game.app/d/x", b"x")],
        links: &[
            ("Game.app/tools", "Game"),
            ("Game.app/l", "d"),
            ("Game.app/d/m", "x"),
            ("Game.app/libx", "d/x"),
        ],
        ..PLAIN
    };

    #[tokio::test(flavor = "multi_thread")]
    async fn folders_that_become_links_killed_at_any_step() {
        all_orders(vec![NESTED, MOVED, SWAPPED, BARE], true).await;
    }

    /// The next version has a folder where this one has a link, and the list of our files is lost. Written through the
    /// link, the folder's files would land in another folder of the app.
    #[tokio::test]
    async fn an_apps_link_is_known_without_the_state() {
        let mut r = rig();
        r.publish(&[FW_B]);
        r.updated("macos").await;
        let state = r.inst.path().join(".ludix");
        let folders = TestBuild {
            version: "folders",
            files: &[
                ("Game.app/Game", b"fw b"),
                ("Game.app/F.framework/Versions/B/F", b"lib b"),
                ("Game.app/F.framework/Versions/Current/F", b"another"),
                ("Game.app/F.framework/F", b"lib b"),
            ],
            links: &[],
            ..FW_B
        };
        fs::remove_dir_all(&state).unwrap();
        r.publish(&[folders]);
        assert!(r
            .problems("macos")
            .await
            .1
            .iter()
            .any(|p| p.ends_with("Versions/Current")));
        r.updated("macos").await;
        let mut fresh = rig();
        fresh.publish(&[folders]);
        fresh.updated("macos").await;
        assert_eq!(r.tree(), fresh.tree());
    }

    /// The player's folder on another disk, in the app and beside it.
    #[tokio::test]
    async fn the_players_linked_folders_stay_without_the_state() {
        let mut r = rig();
        r.publish(&[PLAIN]);
        r.updated("macos").await;
        let elsewhere = tempfile::tempdir().unwrap();
        let (data, theirs) = (
            r.inst.path().join("Game.app/Data"),
            elsewhere.path().join("d"),
        );
        fs::rename(&data, &theirs).unwrap();
        symlink(&theirs, &data).unwrap();
        fs::remove_dir_all(r.inst.path().join(".ludix")).unwrap();
        r.updated("macos").await;
        assert!(fs::symlink_metadata(&data).unwrap().is_symlink());
        assert_eq!(fs::read(theirs.join("one.pak")).unwrap(), b"one");
    }

    /// The player keeps `data.pak` elsewhere. The build needs the file itself.
    #[tokio::test]
    async fn a_file_replaced_by_a_link_is_restored() {
        let mut r = rig();
        r.publish(&[LINUX]);
        r.updated("linux").await;
        let elsewhere = tempfile::tempdir().unwrap();
        let (ours, theirs) = (r.inst.path().join("data.pak"), elsewhere.path().join("d"));
        fs::rename(&ours, &theirs).unwrap();
        symlink(&theirs, &ours).unwrap();
        r.updated("linux").await;
        assert_eq!(r.tree()["data.pak"], "shared");
        assert!(theirs.exists());
    }

    /// `Data` is on another disk, where a rename can't reach; the next version calls it `data`.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn a_respelled_folder_on_another_disk() {
        struct OtherDisk;
        impl Fs for OtherDisk {
            fn write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
                RealFs.write(path, data)
            }
            fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
                let there = |p: &Path| p.components().any(|c| c.as_os_str() == "Data");
                if there(from) != there(to) {
                    return Err(io::ErrorKind::CrossesDevices.into());
                }
                RealFs.rename(from, to)
            }
            fn remove_file(&self, path: &Path) -> io::Result<()> {
                RealFs.remove_file(path)
            }
            fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
                RealFs.remove_dir_all(path)
            }
            fn create_dir_all(&self, path: &Path) -> io::Result<()> {
                RealFs.create_dir_all(path)
            }
        }
        for system in ["linux", "windows"] {
            let v1 = TestBuild {
                system,
                files: &[("Data/a", b"a"), ("Data/user.cfg", b"default")],
                preserve: &["Data/user.cfg"],
                ..WIN
            };
            let v2 = TestBuild {
                version: "2",
                files: &[("data/a", b"a"), ("data/user.cfg", b"default 2")],
                preserve: &["data/user.cfg"],
                ..v1
            };
            let mut r = rig();
            r.publish(&[v1]);
            r.updated(system).await;
            fs::write(r.inst.path().join("Data/user.cfg"), "mine").unwrap();
            r.publish(&[v2]);
            let fs = Arc::new(OtherDisk);
            sync_with_fs(&r.remote(), r.inst.path(), &opts(system), fs, |_| {})
                .await
                .unwrap();
            let t = r.tree();
            assert_eq!((&t["data/a"][..], &t["data/user.cfg"][..]), ("a", "mine"));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "six minutes on a Mac; run by hand after changing the order of steps in sync"]
    async fn an_update_killed_at_any_step_in_every_order() {
        all_orders(
            vec![PLAIN, FW_A, FW_B, COPIES, TURNED, RESPELLED, BARE],
            true,
        )
        .await;
    }

    #[tokio::test]
    async fn repair_restores_links_and_run_permission_without_a_download() {
        let mut r = rig();
        r.publish(&[FW_A]);
        r.updated("macos").await;
        let good = r.tree();
        assert_eq!(good["Game.app/Game"], "*fw a");
        assert_eq!(good["Game.app/F.framework/F"], "-> Versions/Current/F");
        let fw = r.inst.path().join("Game.app/F.framework");
        fs::set_permissions(
            r.inst.path().join("Game.app/Game"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        fs::remove_file(fw.join("F")).unwrap();
        fs::remove_file(fw.join("Versions/Current")).unwrap();
        symlink("/", fw.join("Versions/Current")).unwrap();
        let (mut problems, extra) = r.problems("macos").await;
        problems.sort();
        assert_eq!(
            problems,
            [
                "Game.app/F.framework/F",
                "Game.app/F.framework/Versions/Current",
                "Game.app/Game"
            ]
        );
        assert!(extra.is_empty());
        // No blobs on the server: nothing may be downloaded.
        fs::remove_dir_all(r.srv.path().join("p").join(PID).join("blobs")).unwrap();
        r.updated("macos").await;
        assert_eq!(r.tree(), good);
    }

    #[tokio::test]
    async fn the_players_files_are_moved_aside_never_deleted() {
        let mut r = rig();
        r.publish(&[COPIES]);
        r.updated("macos").await;
        let app = r.inst.path().join("Game.app/F.framework");
        fs::write(app.join("Versions/Current/mod.txt"), "mod").unwrap();
        r.publish(&[FW_A]);
        r.updated("macos").await;
        let t = r.tree();
        assert_eq!(t["Game.app/F.framework/Versions/Current"], "-> A");
        assert_eq!(t["Current.old/mod.txt"], "mod", "{t:?}");
        assert!(!t.contains_key("Game.app/F.framework/Versions/A/mod.txt"));
        assert!(t
            .keys()
            .filter(|p| p.starts_with("Game.app"))
            .all(|p| !p.contains(".old")));
    }

    /// The player moved a folder to another disk and linked it: used as today, and only our files in it change.
    #[tokio::test]
    async fn a_folder_the_player_linked_elsewhere_is_followed() {
        let v1 = TestBuild {
            system: "linux",
            files: &[("game", b"1"), ("big/a", b"a"), ("big/b", b"b")],
            exec: &["game"],
            ..PLAIN
        };
        let v2 = TestBuild {
            version: "2",
            files: &[("game", b"2"), ("big/a", b"a2")],
            ..v1
        };
        let elsewhere = tempfile::tempdir().unwrap();
        let mut r = rig();
        r.publish(&[v1]);
        r.updated("linux").await;
        let big = r.inst.path().join("big");
        for f in ["a", "b"] {
            fs::rename(big.join(f), elsewhere.path().join(f)).unwrap();
        }
        fs::write(elsewhere.path().join("mine"), "mine").unwrap();
        fs::remove_dir(&big).unwrap();
        symlink(elsewhere.path(), &big).unwrap();
        r.publish(&[v2]);
        r.updated("linux").await;
        assert!(fs::symlink_metadata(&big).unwrap().is_symlink());
        assert_eq!(
            tree(elsewhere.path()),
            [("a".into(), "a2".into()), ("mine".into(), "mine".into())].into()
        );
    }

    /// `state.json` can be edited: a link it names is only ever removed itself, inside the folder.
    #[tokio::test]
    async fn a_forged_state_deletes_nothing_outside() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("keep"), "keep").unwrap();
        let mut r = rig();
        r.publish(&[FW_A]);
        r.updated("macos").await;
        symlink(outside.path(), r.inst.path().join("out")).unwrap();
        let mut st = r.state();
        let file = st.files["Game.app/Game"].clone();
        st.files.insert("out/keep".into(), file);
        for l in ["out", "../x", "/etc/hosts"] {
            st.links.insert(l.into(), "y".into());
        }
        st.release_id = Some("rel_other".into());
        st.save(r.inst.path()).unwrap();
        r.updated("macos").await;
        assert_eq!(tree(outside.path()).len(), 1);
        assert!(!r.tree().contains_key("out"));
    }

    #[tokio::test]
    async fn uninstall_removes_links_not_their_targets() {
        let mut r = rig();
        r.publish(&[FW_A]);
        r.updated("macos").await;
        let dir = r.inst.path().join("Game.app/F.framework/Versions/A/mine");
        fs::write(&dir, "mine").unwrap();
        let left = ludix_core::uninstall::remove_install(r.inst.path()).unwrap();
        assert_eq!(left.left_files, 1);
        assert_eq!(
            r.tree()
                .into_iter()
                .filter(|(_, w)| w != "/")
                .collect::<Vec<_>>(),
            [(
                "Game.app/F.framework/Versions/A/mine".to_string(),
                "mine".to_string()
            )]
        );
        fs::remove_file(&dir).unwrap();
        r.updated("macos").await;
        assert_eq!(
            ludix_core::uninstall::remove_install(r.inst.path())
                .unwrap()
                .left_files,
            0
        );
        assert!(!r.inst.path().exists());
    }
}
