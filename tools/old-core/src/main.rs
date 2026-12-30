//! Released launchers must keep working when a game gets Mac and Linux builds. Publishes as this repository's testkit
//! (and so the server) does, and syncs with every released `ludix-core`. Panics on the first difference.
//!
//! `cargo run` runs it. `cargo run -- --check-listed` also asks crates.io whether a released version is missing here.

use std::path::Path;
use std::sync::Arc;
use std::{fs, process::Command};

use ludix_core::sign::SigningKey;
use ludix_core::testkit::{publish_systems, TestBuild};

const LISTED: [&str; 5] = ["0.2.1", "0.3.0", "0.4.0", "0.5.0", "0.6.0"];
const PID: &str = "prj_old";

const WINDOWS: TestBuild = TestBuild {
    system: "windows",
    version: "1",
    files: &[("game.exe", b"win 1"), ("data.pak", b"common")],
    exec: &[],
    preserve: &[],
    links: &[],
    remove: &[],
};
const MAC: TestBuild = TestBuild {
    system: "macos",
    files: &[
        ("G.app/Game", b"mac 1"),
        ("G.app/V/A/F", b"lib"),
        ("data.pak", b"common"),
    ],
    exec: &["G.app/Game"],
    links: &[("G.app/V/Current", "A")],
    ..WINDOWS
};

fn publish(srv: &Path, seq: u64, builds: &[TestBuild]) {
    publish_systems(
        srv,
        &SigningKey::from_seed([7; 32]),
        PID,
        "live",
        seq,
        builds,
    );
}

/// Files and their content, without `.ludix`.
fn files(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        let name = e.file_name().into_string().unwrap();
        if e.file_type().unwrap().is_file() {
            out.push((name, fs::read_to_string(e.path()).unwrap()));
        } else if name != ".ludix" {
            out.extend(
                files(&e.path())
                    .into_iter()
                    .map(|(p, c)| (format!("{name}/{p}"), c)),
            );
        }
    }
    out.sort();
    out
}

fn is(dir: &Path, want: &[(&str, &str)]) {
    let want: Vec<_> = want
        .iter()
        .map(|(p, c)| (p.to_string(), c.to_string()))
        .collect();
    assert_eq!(files(dir), want);
}

macro_rules! released {
    ($name:ident, $core:ident) => {
        async fn $name() {
            use $core::fetch::DirFetcher;
            use $core::sign::PublicKey;
            use $core::sync::{
                check, sync, verify_install, CheckResult, Remote, SyncOptions, SyncOutcome,
                VerifyResult,
            };
            let (srv, game) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let (srv, game) = (srv.path(), game.path());
            let key = SigningKey::from_seed([7; 32]).public_b64();
            let mut remote = Remote::new(
                Arc::new(DirFetcher::new(srv.into())),
                PID.into(),
                PublicKey::from_base64(&key).unwrap(),
            );
            remote.pointer_retry_delays.clear();
            let opts = SyncOptions::new("live");
            let v1 = [("data.pak", "common"), ("game.exe", "win 1")];

            // Windows and Mac: the Windows files only.
            publish(srv, 1, &[WINDOWS, MAC]);
            let out = sync(&remote, game, &opts, |_| {}).await.unwrap();
            assert!(matches!(out, SyncOutcome::Updated { .. }));
            is(game, &v1);

            // A version without Windows: up to date, and repair still works.
            let mac2 = TestBuild {
                version: "2",
                files: &[("data.pak", b"common 2")],
                exec: &[],
                links: &[],
                ..MAC
            };
            publish(srv, 2, &[WINDOWS, mac2]);
            assert!(matches!(
                check(&remote, game, &opts).await.unwrap(),
                CheckResult::UpToDate
            ));
            assert!(matches!(
                sync(&remote, game, &opts, |_| {}).await.unwrap(),
                SyncOutcome::UpToDate
            ));
            is(game, &v1);
            fs::write(game.join("game.exe"), "broken").unwrap();
            let mut repair = opts.clone();
            repair.full_repair = true;
            sync(&remote, game, &repair, |_| {}).await.unwrap();
            is(game, &v1);
            let VerifyResult::Verified(r) = verify_install(&remote, game, &opts).await.unwrap()
            else {
                panic!("stale")
            };
            assert!(r.problems.is_empty() && r.extra.is_empty());

            // Windows again.
            let win3 = TestBuild {
                version: "3",
                files: &[("game.exe", b"win 3")],
                ..WINDOWS
            };
            publish(srv, 3, &[win3, mac2]);
            sync(&remote, game, &opts, |_| {}).await.unwrap();
            is(game, &[("game.exe", "win 3")]);

            // A channel without any Windows build: refused, nothing touched.
            let state = game.join(".ludix/state.json");
            let before = fs::read(&state).unwrap();
            publish(srv, 4, &[mac2]);
            let e = sync(&remote, game, &opts, |_| {}).await.unwrap_err();
            println!("  refused with: {e}");
            is(game, &[("game.exe", "win 3")]);
            assert_eq!(fs::read(&state).unwrap(), before);

            // Run on a folder with today's Mac build: adds the Windows files, deletes none.
            let mac = tempfile::tempdir().unwrap();
            let mac = mac.path();
            publish(srv, 5, &[WINDOWS, MAC]);
            write_mac_install(mac);
            sync(&remote, mac, &opts, |_| {}).await.unwrap();
            is(
                mac,
                &[
                    ("G.app/Game", "mac 1"),
                    ("G.app/V/A/F", "lib"),
                    ("data.pak", "common"),
                    ("game.exe", "win 1"),
                ],
            );
        }
    };
}

/// A Mac install as today's core leaves it, without its link (Windows can't make one).
fn write_mac_install(dir: &Path) {
    use ludix_core::state::{FileRecord, LocalState};
    let mut state = LocalState {
        release_id: Some("rel_1".into()),
        system: Some("macos".into()),
        ..LocalState::default()
    };
    for (path, data) in MAC.files {
        let p = dir.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, data).unwrap();
        let rec = FileRecord {
            size: data.len() as u64,
            mtime_ns: ludix_core::state::mtime_ns(&fs::metadata(&p).unwrap()),
            sha256: ludix_core::hash::sha256_bytes(data),
            policy: Default::default(),
            exec: false,
        };
        state.files.insert(path.to_string(), rec);
    }
    state.save(dir).unwrap();
}

released!(v021, c021);
released!(v030, c030);
released!(v040, c040);
released!(v050, c050);
released!(v060, c060);

#[tokio::main]
async fn main() {
    if std::env::args().any(|a| a == "--check-listed") {
        check_listed();
    }
    println!("0.2.1");
    v021().await;
    println!("0.3.0");
    v030().await;
    println!("0.4.0");
    v040().await;
    println!("0.5.0");
    v050().await;
    println!("0.6.0");
    v060().await;
    println!("all released versions keep working");
}

fn check_listed() {
    let out = Command::new("curl")
        .args([
            "-fsS",
            "--retry",
            "3",
            "-A",
            "sdk-ci",
            "https://index.crates.io/lu/di/ludix-core",
        ])
        .output()
        .expect("curl");
    assert!(
        out.status.success(),
        "crates.io: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    for line in String::from_utf8(out.stdout).unwrap().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let version = v["vers"].as_str().unwrap();
        assert!(
            LISTED.contains(&version),
            "ludix-core {version} is released but not tested in tools/old-core"
        );
    }
}
