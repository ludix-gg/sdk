//! A signed Mac app with a framework, installed and updated file by file, is still valid to macOS and starts. In a file
//! of its own: starting programs while another test takes a folder's lock can make that folder look busy.
#![cfg(target_os = "macos")]

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ludix_core::fetch::DirFetcher;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::sync::{sync, Remote, SyncOptions};
use ludix_core::testkit::{publish_systems, TestBuild};

fn run(cmd: &str, args: &[&str]) {
    let out = Command::new(cmd).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{cmd} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Builds and signs (without any certificate) `dir/Game.app`.
fn build(dir: &Path, version: &str) {
    let app = dir.join("Game.app/Contents");
    let fw = app.join("Frameworks/F.framework");
    let v = fw.join("Versions").join(version);
    for d in [
        app.join("MacOS"),
        app.join("Resources"),
        v.join("Resources"),
    ] {
        fs::create_dir_all(d).unwrap();
    }
    let plist = |id: &str, exe: &str, kind: &str| {
        format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleExecutable</key><string>{exe}</string><key>CFBundlePackageType</key><string>{kind}</string><key>CFBundleVersion</key><string>1</string></dict></plist>")
    };
    fs::copy("/usr/bin/true", app.join("MacOS/Game")).unwrap();
    fs::copy("/usr/bin/true", v.join("F")).unwrap();
    fs::write(app.join("Info.plist"), plist("test.game", "Game", "APPL")).unwrap();
    fs::write(v.join("Resources/Info.plist"), plist("test.f", "F", "FMWK")).unwrap();
    fs::write(
        app.join("Resources").join(format!("{version}.pak")),
        version,
    )
    .unwrap();
    symlink(version, fw.join("Versions/Current")).unwrap();
    symlink("Versions/Current/F", fw.join("F")).unwrap();
    symlink("Versions/Current/Resources", fw.join("Resources")).unwrap();
    for p in [v, dir.join("Game.app")] {
        run(
            "/usr/bin/codesign",
            &["--force", "--sign", "-", p.to_str().unwrap()],
        );
    }
}

fn publish(srv: &Path, key: &SigningKey, seq: u64, dir: &Path, version: &str) {
    let (mut files, mut links, mut exec) = (vec![], vec![], vec![]);
    for ent in walkdir::WalkDir::new(dir) {
        let ent = ent.unwrap();
        let rel = ent
            .path()
            .strip_prefix(dir)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        if ent.path_is_symlink() {
            let to = fs::read_link(ent.path()).unwrap();
            links.push((rel, to.to_str().unwrap().to_string()));
        } else if ent.file_type().is_file() {
            if ent.metadata().unwrap().permissions().mode() & 0o111 != 0 {
                exec.push(rel.clone());
            }
            files.push((rel, fs::read(ent.path()).unwrap()));
        }
    }
    let build = TestBuild {
        system: "macos",
        version,
        files: &files
            .iter()
            .map(|(p, d)| (p.as_str(), &d[..]))
            .collect::<Vec<_>>(),
        links: &links
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect::<Vec<_>>(),
        exec: &exec.iter().map(String::as_str).collect::<Vec<_>>(),
        ..TestBuild::default()
    };
    publish_systems(srv, key, "prj_app", "live", seq, &[build]);
}

#[tokio::test]
async fn stays_valid() {
    let key = SigningKey::from_seed([3; 32]);
    let (srv, inst) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let public = PublicKey::from_base64(&key.public_b64()).unwrap();
    let fetcher = Arc::new(DirFetcher::new(srv.path().into()));
    let remote = Remote::new(fetcher, "prj_app".into(), public);
    let mut opts = SyncOptions::new("live");
    opts.system = Some("macos".into());
    for (seq, version) in [(1, "A"), (2, "B")] {
        let made = tempfile::tempdir().unwrap();
        build(made.path(), version);
        publish(srv.path(), &key, seq, made.path(), version);
        sync(&remote, inst.path(), &opts, |_| {}).await.unwrap();
        let app = inst.path().join("Game.app");
        run(
            "/usr/bin/codesign",
            &["--verify", "--deep", "--strict", app.to_str().unwrap()],
        );
        run(app.join("Contents/MacOS/Game").to_str().unwrap(), &[]);
    }
}
