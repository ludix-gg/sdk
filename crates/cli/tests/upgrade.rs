//! `ldx upgrade` against a local file server: a signed release list, a release archive holding a small program that
//! answers `--version` like this build's ldx, and the file it replaces in a temporary folder. ldx's CDN and keys are
//! build-time constants, so these drive the library with [`Options`] given by the test.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use ludix_cli::out::Out;
use ludix_cli::upgrade::{clean_old_copies, upgrade, Options, Outcome};
use sha2::{Digest, Sha256};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const OLD: &[u8] = b"the old ldx";

struct Quiet;
impl Out for Quiet {
    fn say(&self, _: &str) {}
    fn warn(&self, _: &str) {}
}

/// Held while a test starts a program, and from writing a program until it has started. The tests run on threads of one
/// process: a child started by one test holds a copy of every open file until its own program runs, also of an ldx
/// another test is writing just then, and Linux refuses to start a file open for writing ("text file busy"). Only the
/// tests need this: `ldx upgrade` starts no other program while it writes the new ldx.
fn starting() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    // A failed test must not fail the others.
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `exe --version` prints.
fn version_said(exe: &Path) -> String {
    let _turn = starting();
    let out = std::process::Command::new(exe)
        .arg("--version")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Serves `root` over HTTP (404 for anything missing).
fn serve(root: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).is_err() || h.trim_end().is_empty() {
                    break;
                }
            }
            let file = path
                .trim_start_matches('/')
                .split('/')
                .fold(root.clone(), |p, seg| p.join(seg));
            let (status, body) = match std::fs::read(&file) {
                Ok(b) if !path.contains("..") => ("200 OK", b),
                _ => ("404 Not Found", Vec::new()),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    base
}

/// What the release archives hold: the stand-in for this build's version. Not the test build of ldx itself: on Linux
/// its debug info is inside the file (about 250 MB, over the size an ldx download may have, and slow to serve).
fn ldx_bytes() -> &'static [u8] {
    static B: OnceLock<Vec<u8>> = OnceLock::new();
    B.get_or_init(|| stand_in("new", VERSION))
}

/// The old ldx a test replaces while it runs: the same stand-in for an older version (other bytes). Not a copy of a
/// system program: on some systems `sleep` is one program for all of coreutils that goes by the name it was started
/// as, and won't run as "ldx".
#[cfg(unix)]
fn old_ldx_bytes() -> &'static [u8] {
    static B: OnceLock<Vec<u8>> = OnceLock::new();
    B.get_or_init(|| stand_in("old", "0.0.1"))
}

/// A small program standing in for ldx `version`: `--version` prints ldx's version line, which is all the upgrade
/// checks before it installs a file; any other argument prints "up" and keeps running for a minute (a running ldx);
/// no argument fails.
fn stand_in(name: &str, version: &str) -> Vec<u8> {
    let line = version_line(version);
    compile(
        name,
        &format!(
            r#"fn main() {{
    match std::env::args().nth(1).as_deref() {{
        Some("--version") => println!("{{}}", {line:?}),
        Some(_) => {{
            println!("up");
            std::thread::sleep(std::time::Duration::from_secs(60));
        }}
        None => std::process::exit(2),
    }}
}}
"#
        ),
    )
}

/// Compiles `program` with the rustc next to the cargo that builds these tests, in cargo's folder for test files.
fn compile(name: &str, program: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("upgrade-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (dir.join("ldx.rs"), dir.join(EXE));
    std::fs::write(&src, program).unwrap();
    let next_to_cargo =
        Path::new(env!("CARGO")).with_file_name(if cfg!(windows) { "rustc.exe" } else { "rustc" });
    let rustc = if next_to_cargo.is_file() {
        next_to_cargo
    } else {
        PathBuf::from("rustc")
    };
    let turn = starting();
    let out = std::process::Command::new(&rustc)
        .args([
            "--edition=2021",
            "-C",
            "debuginfo=0",
            "-C",
            "strip=symbols",
            "-o",
        ])
        .arg(&exe)
        .arg(&src)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", rustc.display()));
    drop(turn);
    assert!(
        out.status.success(),
        "compiling the {name} program failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&exe).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        bytes.len() < 20 * 1024 * 1024,
        "the {name} program is {} bytes",
        bytes.len()
    );
    bytes
}

fn tar_gz(name: &str, data: &[u8]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
    let mut t = tar::Builder::new(gz);
    for (n, d) in [("LICENSE-MIT", b"mit".as_slice()), (name, data)] {
        let mut h = tar::Header::new_gnu();
        h.set_size(d.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        t.append_data(&mut h, n, d).unwrap();
    }
    t.into_inner().unwrap().finish().unwrap()
}

fn zip_of(name: &str, data: &[u8]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("LICENSE-MIT", o).unwrap();
    z.write_all(b"mit").unwrap();
    z.start_file(name, o).unwrap();
    z.write_all(data).unwrap();
    z.finish().unwrap().into_inner()
}

/// The ldx file name on this computer, and a release archive holding `data` under it, as published for this OS.
const EXE: &str = if cfg!(windows) { "ldx.exe" } else { "ldx" };

fn archive_of(data: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        zip_of(EXE, data)
    } else {
        tar_gz(EXE, data)
    }
}

fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

struct Keys {
    pk: String,
    sk: minisign::SecretKey,
}

fn keys() -> Keys {
    let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    Keys {
        pk: kp.pk.to_base64(),
        sk: kp.sk,
    }
}

fn sign(k: &Keys, data: &[u8], comment: &str) -> String {
    minisign::sign(None, &k.sk, std::io::Cursor::new(data), Some(comment), None)
        .unwrap()
        .into_string()
}

/// A CDN folder with one release (`version`) for this computer and a folder holding the ldx to replace.
struct World {
    cdn: tempfile::TempDir,
    bin: tempfile::TempDir,
    base: String,
    keys: Keys,
    opts: Options,
}

#[derive(Clone)]
struct Release {
    version: String,
    os: String,
    /// The archive as served, and what the list says about it.
    archive: Vec<u8>,
    listed_size: Option<u64>,
    listed_sha: Option<String>,
    zip: bool,
}

impl Release {
    fn of(version: &str) -> Release {
        Release {
            version: version.into(),
            os: std::env::consts::OS.into(),
            archive: archive_of(ldx_bytes()),
            listed_size: None,
            listed_sha: None,
            zip: cfg!(windows),
        }
    }
}

fn version_line(v: &str) -> String {
    format!("ldx {}", ludix_cli::endpoints::version_text(v))
}

impl World {
    fn new(current: &str, exe_name: &str) -> World {
        let (cdn, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let base = serve(cdn.path().to_path_buf());
        // "ldx" means this computer's name for it (ldx.exe on Windows).
        let exe = bin
            .path()
            .join(if exe_name == "ldx" { EXE } else { exe_name });
        std::fs::write(&exe, OLD).unwrap();
        let keys = keys();
        let opts = Options {
            manifest_url: format!("{base}/ldx/latest.json"),
            current_version: current.into(),
            environment: "production".into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            keys: vec![keys.pk.clone()],
            exe,
            dist_kind: "release".into(),
            version_line,
            move_aside: false,
            fail_swap: false,
        };
        World {
            cdn,
            bin,
            base,
            keys,
            opts,
        }
    }

    /// Publishes `r` and returns the list's bytes (signed with a comment naming `r.version`).
    fn publish(&self, r: &Release) -> Vec<u8> {
        let name = if r.zip {
            "ldx-test.zip"
        } else {
            "ldx-test.tar.gz"
        };
        let dir = self.cdn.path().join("ldx").join(&r.version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), &r.archive).unwrap();
        let list = serde_json::json!({
            "version": r.version,
            "environment": "production",
            "files": [{
                "os": r.os, "arch": std::env::consts::ARCH, "target": "test",
                "url": format!("{}/ldx/{}/{name}", self.base, r.version),
                "latestUrl": format!("{}/ldx/latest/{name}", self.base),
                "sha256": r.listed_sha.clone().unwrap_or_else(|| sha(&r.archive)),
                "size": r.listed_size.unwrap_or(r.archive.len() as u64),
            }],
        });
        let bytes = serde_json::to_vec_pretty(&list).unwrap();
        std::fs::write(self.cdn.path().join("ldx/latest.json"), &bytes).unwrap();
        let sig = sign(&self.keys, &bytes, &format!("ldx {} 2026-12-25", r.version));
        std::fs::write(self.cdn.path().join("ldx/latest.json.minisig"), sig).unwrap();
        bytes
    }

    // Each test has its own thread and runtime, and the file server its own thread: waiting for the lock blocks nothing
    // the upgrade needs.
    #[allow(clippy::await_holding_lock)]
    async fn run(&self) -> anyhow::Result<Outcome> {
        let _turn = starting();
        upgrade(&self.opts, &Quiet).await
    }

    fn exe_bytes(&self) -> Vec<u8> {
        std::fs::read(&self.opts.exe).unwrap()
    }

    /// Everything in the folder but the ldx itself (leftovers).
    fn others(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.bin.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| Path::new(n) != Path::new(self.opts.exe.file_name().unwrap()))
            .collect();
        v.sort();
        v
    }

    async fn fails_unchanged(&self, needle: &str) {
        let err = format!("{:#}", self.run().await.unwrap_err());
        assert!(err.contains(needle), "expected {needle:?} in: {err}");
        assert_eq!(self.exe_bytes(), OLD, "the old ldx must be untouched");
        assert!(self.others().is_empty(), "leftovers: {:?}", self.others());
    }
}

#[tokio::test]
async fn a_newer_release_replaces_this_ldx() {
    let w = World::new("0.0.1", "ldx");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&w.opts.exe, std::fs::Permissions::from_mode(0o750)).unwrap();
    }
    w.publish(&Release::of(VERSION));
    let o = w.run().await.unwrap();
    assert_eq!(
        o,
        Outcome::Upgraded {
            from: "0.0.1".into(),
            to: VERSION.into()
        }
    );
    assert_eq!(w.exe_bytes(), ldx_bytes());
    assert!(w.others().is_empty(), "leftovers: {:?}", w.others());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&w.opts.exe).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o750, "the file mode is kept");
    }
    // The new file is a working ldx.
    assert_eq!(version_said(&w.opts.exe), version_line(VERSION));
}

/// The Windows way: this ldx is moved aside, the new one moved in, and a later run deletes the old copy.
#[tokio::test]
async fn moving_aside_replaces_it_and_the_old_copy_is_cleaned_later() {
    let mut w = World::new("0.0.1", "ldx.exe");
    w.opts.move_aside = true;
    let mut r = Release::of(VERSION);
    r.os = "windows".into();
    w.opts.os = "windows".into();
    r.zip = true;
    r.archive = zip_of("ldx.exe", ldx_bytes());
    w.publish(&r);
    assert!(matches!(w.run().await.unwrap(), Outcome::Upgraded { .. }));
    assert_eq!(w.exe_bytes(), ldx_bytes());
    let left = w.others();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].starts_with("ldx.old-") && left[0].ends_with(".exe"),
        "{left:?}"
    );
    clean_old_copies(&w.opts.exe);
    assert!(w.others().is_empty(), "{:?}", w.others());
}

#[tokio::test]
async fn the_newest_version_changes_nothing() {
    let w = World::new(VERSION, "ldx");
    w.publish(&Release::of(VERSION));
    assert_eq!(
        w.run().await.unwrap(),
        Outcome::Current {
            version: VERSION.into()
        }
    );
    assert_eq!(w.exe_bytes(), OLD);
}

#[tokio::test]
async fn an_older_release_is_never_installed() {
    let w = World::new("999.0.0", "ldx");
    w.publish(&Release::of(VERSION));
    assert_eq!(
        w.run().await.unwrap(),
        Outcome::Ahead {
            here: "999.0.0".into(),
            newest: VERSION.into()
        }
    );
    assert_eq!(w.exe_bytes(), OLD);
}

#[tokio::test]
async fn a_wrong_checksum_is_refused() {
    let w = World::new("0.0.1", "ldx");
    let mut r = Release::of(VERSION);
    r.listed_sha = Some(sha(b"something else"));
    w.publish(&r);
    w.fails_unchanged("checksum").await;
}

#[tokio::test]
async fn a_truncated_download_is_refused() {
    let w = World::new("0.0.1", "ldx");
    let mut r = Release::of(VERSION);
    r.listed_size = Some(r.archive.len() as u64);
    r.archive.truncate(r.archive.len() / 2);
    r.listed_sha = Some(sha(&archive_of(ldx_bytes())));
    w.publish(&r);
    w.fails_unchanged("damaged on the way").await;
}

#[tokio::test]
async fn a_missing_platform_says_so() {
    let mut w = World::new("0.0.1", "ldx");
    w.opts.os = "linux".into(); // a Mac waits instead
    let mut r = Release::of(VERSION);
    r.os = "plan9".into();
    w.publish(&r);
    w.fails_unchanged("has no download for this computer").await;
}

/// A release can come out before its Mac file: no error, and never another system's file.
#[tokio::test]
async fn a_mac_waits_for_its_own_file() {
    let mut w = World::new("0.0.1", "ldx");
    w.opts.os = "macos".into();
    for other in ["windows", "linux"] {
        let mut r = Release::of(VERSION);
        r.os = other.into();
        w.publish(&r);
        let o = w.run().await.unwrap();
        let want = Outcome::NotForMacYet {
            here: "0.0.1".into(),
            newest: VERSION.into(),
        };
        assert_eq!(o, want, "{other}");
        assert_eq!(w.exe_bytes(), OLD);
        assert!(w.others().is_empty(), "{:?}", w.others());
    }
    // Once it is there, it is taken.
    let mut r = Release::of(VERSION);
    r.os = "macos".into();
    r.zip = false;
    r.archive = tar_gz("ldx", ldx_bytes());
    w.publish(&r);
    assert!(matches!(w.run().await.unwrap(), Outcome::Upgraded { .. }));
    assert_eq!(w.exe_bytes(), ldx_bytes());
}

#[tokio::test]
async fn a_failed_swap_puts_the_old_ldx_back() {
    for move_aside in [true, false] {
        let mut w = World::new("0.0.1", "ldx.exe");
        w.opts.move_aside = move_aside;
        w.opts.fail_swap = true;
        w.publish(&Release::of(VERSION));
        w.fails_unchanged("simulated failure").await;
    }
}

#[tokio::test]
async fn a_new_file_that_does_not_run_is_not_installed() {
    let w = World::new("0.0.1", "ldx");
    let mut r = Release::of(VERSION);
    r.archive = archive_of(b"not a program");
    w.publish(&r);
    let err = format!("{:#}", w.run().await.unwrap_err());
    assert!(err.contains("not upgrading"), "{err}");
    assert_eq!(w.exe_bytes(), OLD);
    assert!(w.others().is_empty(), "{:?}", w.others());
}

#[tokio::test]
async fn an_unsigned_list_is_refused() {
    let w = World::new("0.0.1", "ldx");
    w.publish(&Release::of(VERSION));
    std::fs::remove_file(w.cdn.path().join("ldx/latest.json.minisig")).unwrap();
    w.fails_unchanged("not signed").await;
}

#[tokio::test]
async fn a_list_signed_by_another_key_is_refused() {
    let mut w = World::new("0.0.1", "ldx");
    w.publish(&Release::of(VERSION));
    w.opts.keys = vec![keys().pk];
    w.fails_unchanged("doesn't match this ldx's keys").await;
}

#[tokio::test]
async fn a_list_changed_after_signing_is_refused() {
    let w = World::new("0.0.1", "ldx");
    let bytes = w.publish(&Release::of(VERSION));
    let changed = String::from_utf8(bytes)
        .unwrap()
        .replace("production", "production ");
    std::fs::write(w.cdn.path().join("ldx/latest.json"), changed).unwrap();
    w.fails_unchanged("doesn't match this ldx's keys").await;
}

/// An old signed list can't be replayed with a newer version written into the JSON.
#[tokio::test]
async fn the_signed_version_must_match_the_list() {
    let w = World::new("0.0.1", "ldx");
    let bytes = w.publish(&Release::of(VERSION));
    let sig = sign(&w.keys, &bytes, "ldx 0.0.2 2026-12-25");
    std::fs::write(w.cdn.path().join("ldx/latest.json.minisig"), sig).unwrap();
    w.fails_unchanged("its signature is for 0.0.2").await;
}

#[tokio::test]
async fn a_list_for_another_environment_is_refused() {
    let mut w = World::new("0.0.1", "ldx");
    w.publish(&Release::of(VERSION));
    w.opts.environment = "dev".into();
    w.fails_unchanged("environment").await;
}

#[tokio::test]
async fn per_commit_and_source_builds_refuse() {
    for (kind, needle) in [
        ("commit", "per-commit build"),
        ("source", "built from source"),
    ] {
        let mut w = World::new("0.0.1", "ldx");
        w.publish(&Release::of(VERSION));
        w.opts.dist_kind = kind.into();
        w.fails_unchanged(needle).await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_ldx_cannot_write_to_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new("0.0.1", "ldx");
    w.publish(&Release::of(VERSION));
    std::fs::set_permissions(w.bin.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    // As root (some CI containers) the folder stays writable: nothing to check there.
    let probe = w.bin.path().join("probe");
    if std::fs::write(&probe, b"x").is_ok() {
        let _ = std::fs::remove_file(&probe);
        std::fs::set_permissions(w.bin.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: running as a user who can write anywhere");
        return;
    }
    let err = format!("{:#}", w.run().await.unwrap_err());
    std::fs::set_permissions(w.bin.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(err.contains(&w.bin.path().display().to_string()), "{err}");
    assert!(err.contains("permission denied"), "{err}");
    assert_eq!(w.exe_bytes(), OLD);
}

#[cfg(unix)]
#[test]
fn a_symlinked_ldx_resolves_to_its_file() {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().join("opt-ldx");
    std::fs::write(&real, OLD).unwrap();
    let link = d.path().join("ldx");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(
        ludix_cli::upgrade::resolve_exe(link),
        std::fs::canonicalize(&real).unwrap()
    );
}

/// Unix: the ldx being replaced is running, called by its own path or through a symlink (as a package manager
/// installs it). The new file is renamed over the real file while the old process keeps running from the old one;
/// the path then runs the new ldx. The running process is the stand-in for an older version.
#[cfg(unix)]
#[tokio::test]
async fn unix_replaces_a_running_ldx() {
    for via_symlink in [false, true] {
        let mut w = World::new("0.0.1", "ldx");
        // Compiled before the lock is taken: compiling takes it too.
        let old = old_ldx_bytes();
        let turn = starting();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&w.opts.exe, old).unwrap();
            std::fs::set_permissions(&w.opts.exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let called = if via_symlink {
            let link = w.cdn.path().join("ldx-link");
            std::os::unix::fs::symlink(&w.opts.exe, &link).unwrap();
            w.opts.exe = ludix_cli::upgrade::resolve_exe(link.clone());
            assert_eq!(
                w.opts.exe,
                std::fs::canonicalize(w.bin.path().join(EXE)).unwrap()
            );
            link
        } else {
            w.opts.exe.clone()
        };
        let mut running = std::process::Command::new(&called)
            .arg("run")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        drop(turn);
        // Up once it says so (it then runs for a minute).
        let mut said = String::new();
        BufReader::new(running.stdout.take().unwrap())
            .read_line(&mut said)
            .unwrap();
        assert_eq!(said.trim(), "up", "the old one runs");

        w.publish(&Release::of(VERSION));
        let o = w.run().await.unwrap();
        assert!(matches!(o, Outcome::Upgraded { .. }), "{o:?}");
        assert_eq!(w.exe_bytes(), ldx_bytes(), "the new ldx is in place");
        assert!(w.others().is_empty(), "leftovers: {:?}", w.others());
        assert!(
            running.try_wait().unwrap().is_none(),
            "the old one is still running"
        );
        assert_eq!(
            version_said(&called),
            version_line(VERSION),
            "via_symlink={via_symlink}"
        );
        running.kill().unwrap();
        running.wait().unwrap();
    }
}

/// A dev build of an untagged commit is listed as `<version>-<commit>` but prints `<version>`.
#[tokio::test]
async fn a_dev_commit_release_installs_and_counts_as_its_release_number() {
    let w = World::new("0.0.1", "ldx");
    w.publish(&Release::of(&format!("{VERSION}-abc1234")));
    assert!(matches!(w.run().await.unwrap(), Outcome::Upgraded { .. }));
    assert_eq!(w.exe_bytes(), ldx_bytes());

    let w = World::new(VERSION, "ldx");
    w.publish(&Release::of(&format!("{VERSION}-def5678")));
    assert!(matches!(w.run().await.unwrap(), Outcome::Current { .. }));
}

/// Real Windows: the ldx being replaced is running (its file is locked against deletion and overwriting, but may be
/// renamed). The upgrade moves it aside, puts the new ldx in its place while the old one keeps running, and the old
/// copy can't be deleted until that process ends; then the next start's clean-up removes it. The running process is
/// a copy of Windows' ping.exe under the ldx name (any running exe locks its file the same way).
#[cfg(windows)]
#[tokio::test]
async fn windows_replaces_a_running_ldx_exe() {
    let mut w = World::new("0.0.1", "ldx.exe");
    let ping =
        std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\PING.EXE");
    let turn = starting();
    std::fs::copy(&ping, &w.opts.exe).unwrap();
    let mut running = std::process::Command::new(&w.opts.exe)
        .args(["-n", "60", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    drop(turn);
    std::thread::sleep(std::time::Duration::from_millis(500));
    // It is locked: deleting the running file fails.
    let locked = std::fs::remove_file(&w.opts.exe).is_err();
    assert!(locked, "a running exe should not be deletable");

    w.opts.move_aside = true;
    w.opts.os = "windows".into();
    let mut r = Release::of(VERSION);
    r.os = "windows".into();
    r.zip = true;
    r.archive = zip_of("ldx.exe", ldx_bytes());
    w.publish(&r);
    let o = w.run().await.unwrap();
    assert!(matches!(o, Outcome::Upgraded { .. }), "{o:?}");
    assert_eq!(w.exe_bytes(), ldx_bytes(), "the new ldx is in place");
    assert!(
        running.try_wait().unwrap().is_none(),
        "the old one is still running"
    );
    assert_eq!(version_said(&w.opts.exe), version_line(VERSION));

    let left = w.others();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].starts_with("ldx.old-") && left[0].ends_with(".exe"),
        "{left:?}"
    );
    // While it runs, the clean-up can't delete it and leaves it.
    clean_old_copies(&w.opts.exe);
    assert_eq!(w.others(), left, "a running old copy stays");
    running.kill().unwrap();
    running.wait().unwrap();
    // Windows lets go of an ended process's file a moment later, longer on a busy machine: the next start's clean-up
    // removes it once it can.
    let start = std::time::Instant::now();
    loop {
        clean_old_copies(&w.opts.exe);
        if w.others().is_empty() {
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "{:?}",
            w.others()
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
