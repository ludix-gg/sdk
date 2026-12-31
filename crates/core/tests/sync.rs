#![cfg(feature = "testkit")]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;

use ludix_core::cancel::CancelToken;
use ludix_core::fetch::{DirFetcher, Fetcher};
use ludix_core::hash::sha256_bytes;
use ludix_core::model::Policy;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::state::{InstallLock, LocalState};
use ludix_core::sync::{check, sync, CheckResult, Remote, SyncEvent, SyncOptions, SyncOutcome};
use ludix_core::testkit::{self, publish_dir, windows_options, Fs, RealFs};
use ludix_core::CoreError;

const PID: &str = "prj_test";
const CH: &str = "live";

fn key(seed: u8) -> SigningKey {
    SigningKey::from_seed([seed; 32])
}

fn remote_with(fetcher: Arc<dyn Fetcher>, pid: &str, key: &SigningKey) -> Remote {
    let mut r = Remote::new(
        fetcher,
        pid.into(),
        PublicKey::from_base64(&key.public_b64()).unwrap(),
    );
    r.pointer_retry_delays = vec![Duration::from_millis(1); 2];
    r
}

fn remote(root: &Path, key: &SigningKey) -> Remote {
    remote_with(Arc::new(DirFetcher::new(root.to_path_buf())), PID, key)
}

fn opts() -> SyncOptions {
    windows_options(CH)
}

fn read(install: &Path, rel: &str) -> Vec<u8> {
    fs::read(install.join(rel)).unwrap()
}

/// Every regular file under `dir` (relative, `/`-separated), excluding `.ludix/`.
fn tree(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            e.path()
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .filter(|p| !p.starts_with(".ludix/"))
        .collect();
    out.sort();
    out
}

const V1: &[(&str, &[u8], Policy)] = &[
    ("main.exe", b"main v1 main v1 main v1", Policy::Managed),
    (
        "Data/a.bin",
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        Policy::Managed,
    ),
    ("Data/b.bin", b"bbbb", Policy::Managed),
    ("cfg.ini", b"default=1", Policy::Preserve),
];

const V2: &[(&str, &[u8], Policy)] = &[
    ("main.exe", b"main v2 main v2 main v2", Policy::Managed),
    (
        "Data/a.bin",
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        Policy::Managed,
    ),
    ("Data/b.bin", b"BBBB v2", Policy::Managed),
    ("cfg.ini", b"default=1", Policy::Preserve),
];

fn assert_matches(install: &Path, files: &[(&str, &[u8], Policy)]) {
    let mut want: Vec<String> = files.iter().map(|f| f.0.to_string()).collect();
    want.sort();
    assert_eq!(tree(install), want);
    for (p, data, _) in files {
        assert_eq!(read(install, p), *data, "{p}");
    }
}

#[tokio::test]
async fn sync_fresh_then_up_to_date() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let rel = publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);

    let events = Mutex::new(Vec::new());
    let out = sync(&r, inst.path(), &opts(), |e| events.lock().unwrap().push(e))
        .await
        .unwrap();
    assert_eq!(
        out,
        SyncOutcome::Updated {
            release_id: rel.clone(),
            version: "1.0.0".into()
        }
    );
    assert_matches(inst.path(), V1);
    let ev = events.into_inner().unwrap();
    assert_eq!(ev.first(), Some(&SyncEvent::Checking));
    assert_eq!(ev.last(), Some(&SyncEvent::Done));
    assert!(ev.iter().any(|e| matches!(
        e,
        SyncEvent::Planned {
            download_files: 4,
            delete: 0,
            ..
        }
    )));
    let st = LocalState::load(inst.path()).unwrap();
    assert_eq!(st.release_id.as_deref(), Some(rel.as_str()));
    assert_eq!(st.last_seq.get(CH), Some(&1));
    assert_eq!(st.files.len(), 4);

    let out = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_eq!(out, SyncOutcome::UpToDate);
}

/// Wraps a fetcher and records every requested path.
struct Counting {
    inner: DirFetcher,
    seen: Mutex<Vec<String>>,
}

#[async_trait]
impl Fetcher for Counting {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        self.seen.lock().unwrap().push(rel.to_string());
        self.inner.get(rel).await
    }
}

#[tokio::test]
async fn sync_incremental_downloads_only_changed() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    sync(&remote(srv.path(), &k), inst.path(), &opts(), |_| {})
        .await
        .unwrap();

    publish_dir(srv.path(), &k, PID, CH, 2, "2.0.0", V2, &[]);
    let counting = Arc::new(Counting {
        inner: DirFetcher::new(srv.path().to_path_buf()),
        seen: Mutex::new(Vec::new()),
    });
    let r = remote_with(counting.clone(), PID, &k);
    let out = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert!(matches!(out, SyncOutcome::Updated { ref version, .. } if version == "2.0.0"));
    let mut blobs: Vec<String> = counting
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.contains("/blobs/"))
        .cloned()
        .collect();
    blobs.sort();
    let mut want: Vec<String> = [&b"main v2 main v2 main v2"[..], &b"BBBB v2"[..]]
        .iter()
        .map(|d| format!("p/{PID}/blobs/{}", sha256_bytes(d)))
        .collect();
    want.sort();
    assert_eq!(blobs, want);
    assert_matches(inst.path(), V2);
}

#[tokio::test]
async fn sync_repair_after_corruption() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();

    // Same size, same mtime, different content: the quick check cannot see it.
    let target = inst.path().join("Data/b.bin");
    let mtime = fs::metadata(&target).unwrap().modified().unwrap();
    fs::write(&target, b"XXXX").unwrap();
    fs::File::options()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert_eq!(
        sync(&r, inst.path(), &opts(), |_| {}).await.unwrap(),
        SyncOutcome::UpToDate
    );
    assert_eq!(read(inst.path(), "Data/b.bin"), b"XXXX");

    let repair = SyncOptions {
        full_repair: true,
        ..opts()
    };
    let out = sync(&r, inst.path(), &repair, |_| {}).await.unwrap();
    assert!(matches!(out, SyncOutcome::Updated { .. }));
    assert_matches(inst.path(), V1);
}

#[tokio::test]
async fn sync_rejects_bad_pointer_signature() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let ptr = srv.path().join(format!("p/{PID}/channels/{CH}.json"));
    let forged = key(9).sign(&fs::read(&ptr).unwrap());
    fs::write(ptr.with_file_name(format!("{CH}.json.sig")), forged).unwrap();

    let err = sync(&remote(srv.path(), &k), inst.path(), &opts(), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::BadSignature), "{err:?}");
    // Only the `.ludix/` lock dir may exist; no install files.
    assert_eq!(tree(inst.path()), Vec::<String>::new());
}

#[tokio::test]
async fn sync_rejects_manifest_hash_mismatch() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let rel = publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    // Validly signed manifest whose bytes no longer match the pointer's hash.
    let mpath = srv.path().join(format!("p/{PID}/releases/{rel}.json"));
    let text = String::from_utf8(fs::read(&mpath).unwrap()).unwrap();
    let tampered = text.replace("\"1.0.0\"", "\"6.6.6\"");
    assert_ne!(text, tampered);
    fs::write(&mpath, &tampered).unwrap();
    fs::write(
        mpath.with_file_name(format!("{rel}.json.sig")),
        k.sign(tampered.as_bytes()),
    )
    .unwrap();

    let err = sync(&remote(srv.path(), &k), inst.path(), &opts(), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::HashMismatch { .. }), "{err:?}");
    assert!(tree(inst.path()).is_empty());
}

#[tokio::test]
async fn sync_stale_pointer_is_noop() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 5, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    let before = LocalState::load(inst.path()).unwrap();

    publish_dir(srv.path(), &k, PID, CH, 4, "2.0.0", V2, &[]);
    let out = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_eq!(out, SyncOutcome::StalePointer { seen: 4, last: 5 });
    assert_matches(inst.path(), V1);
    assert_eq!(LocalState::load(inst.path()).unwrap(), before);
}

#[tokio::test]
async fn sync_rollback_with_higher_seq_applies() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let r = remote(srv.path(), &k);
    let old = publish_dir(srv.path(), &k, PID, CH, 4, "1.0.0", V1, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    publish_dir(srv.path(), &k, PID, CH, 5, "2.0.0", V2, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_matches(inst.path(), V2);

    let again = publish_dir(srv.path(), &k, PID, CH, 6, "1.0.0", V1, &[]);
    assert_eq!(again, old);
    let out = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_eq!(
        out,
        SyncOutcome::Updated {
            release_id: old,
            version: "1.0.0".into()
        }
    );
    assert_matches(inst.path(), V1);
    assert_eq!(
        LocalState::load(inst.path()).unwrap().last_seq.get(CH),
        Some(&6)
    );
}

/// Fails the Nth blob request.
struct FailNthBlob {
    inner: DirFetcher,
    n: usize,
    count: AtomicUsize,
}

#[async_trait]
impl Fetcher for FailNthBlob {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        if rel.contains("/blobs/") && self.count.fetch_add(1, Ordering::SeqCst) + 1 == self.n {
            return Err(CoreError::Http("simulated network failure".into()));
        }
        self.inner.get(rel).await
    }
}

#[tokio::test]
async fn sync_interrupted_then_resumes() {
    const V3: &[(&str, &[u8], Policy)] = &[
        ("main.exe", b"main v3", Policy::Managed),
        ("Data/a.bin", b"a3", Policy::Managed),
        ("Data/b.bin", b"b3", Policy::Managed),
        ("Data/c.bin", b"c3", Policy::Managed),
    ];
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let old = publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    sync(&remote(srv.path(), &k), inst.path(), &opts(), |_| {})
        .await
        .unwrap();
    publish_dir(srv.path(), &k, PID, CH, 2, "3.0.0", V3, &[]);

    let flaky = Arc::new(FailNthBlob {
        inner: DirFetcher::new(srv.path().to_path_buf()),
        n: 2,
        count: AtomicUsize::new(0),
    });
    let res = sync(&remote_with(flaky, PID, &k), inst.path(), &opts(), |_| {}).await;
    assert!(res.is_err());
    let st = LocalState::load(inst.path()).unwrap();
    assert_eq!(st.release_id.as_deref(), Some(old.as_str()));
    assert_eq!(st.last_seq.get(CH), Some(&1));

    let out = sync(&remote(srv.path(), &k), inst.path(), &opts(), |_| {})
        .await
        .unwrap();
    assert!(matches!(out, SyncOutcome::Updated { ref version, .. } if version == "3.0.0"));
    // cfg.ini was preserve (never deleted); everything else matches V3.
    let mut want: Vec<&str> = V3.iter().map(|f| f.0).collect();
    want.push("cfg.ini");
    want.sort();
    assert_eq!(tree(inst.path()), want);
    for (p, data, _) in V3 {
        assert_eq!(read(inst.path(), p), *data);
    }
}

/// Real filesystem, except renaming onto `main.exe` is refused as if the game held it open.
struct LockedMainExe;

impl Fs for LockedMainExe {
    fn write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        RealFs.write(path, data)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if to.file_name().is_some_and(|n| n == "main.exe") {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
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

#[tokio::test]
async fn sync_locked_file_then_retry() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let r = remote(srv.path(), &k);
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    let before = LocalState::load(inst.path()).unwrap();

    publish_dir(srv.path(), &k, PID, CH, 2, "2.0.0", V2, &[]);
    let err = testkit::sync_with_fs(&r, inst.path(), &opts(), Arc::new(LockedMainExe), |_| {})
        .await
        .unwrap_err();
    assert!(
        matches!(err, CoreError::FileLocked(ref p) if p == "main.exe"),
        "{err:?}"
    );
    assert_eq!(LocalState::load(inst.path()).unwrap(), before);
    // The unlocked file was replaced; the locked one kept its old bytes.
    assert_eq!(read(inst.path(), "Data/b.bin"), b"BBBB v2");
    assert_eq!(read(inst.path(), "main.exe"), b"main v1 main v1 main v1");
    assert!(
        tree(inst.path()).iter().all(|p| !p.contains(".part-")),
        "{:?}",
        tree(inst.path())
    );

    let out = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert!(matches!(out, SyncOutcome::Updated { ref version, .. } if version == "2.0.0"));
    assert_matches(inst.path(), V2);
}

/// Write of the part file is refused: a plain I/O error, not "close the game".
struct DeniedWrite;

impl Fs for DeniedWrite {
    fn write(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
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

#[tokio::test]
async fn sync_part_write_denied_is_io_not_locked() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let r = remote(srv.path(), &k);
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    publish_dir(srv.path(), &k, PID, CH, 2, "2.0.0", V2, &[]);
    let err = testkit::sync_with_fs(&r, inst.path(), &opts(), Arc::new(DeniedWrite), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Io(_)), "{err:?}");
}

#[tokio::test]
async fn sync_sweeps_orphan_part_files() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let r = remote(srv.path(), &k);
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    // Leftovers from a crashed run, plus look-alikes that must survive.
    for (rel, data) in [
        ("main.exe.part-0123abcd", &b"stale"[..]),
        ("Data/b.bin.part-deadbeef", b"stale"),
        ("notes.part-xyz", b"user"),
        ("Data/c.part-DEADBEEF", b"user"),
    ] {
        fs::write(inst.path().join(rel), data).unwrap();
    }

    // A real shipped file whose name looks like a part file must survive the sweep.
    let mut v2: Vec<(&str, &[u8], Policy)> = V2.to_vec();
    v2.push(("Data/real.part-0000aaaa", b"shipped", Policy::Managed));
    publish_dir(srv.path(), &k, PID, CH, 2, "2.0.0", &v2, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_eq!(read(inst.path(), "Data/real.part-0000aaaa"), b"shipped");
    // Up to date afterwards: the shipped look-alike was not swept on a rerun.
    publish_dir(srv.path(), &k, PID, CH, 3, "2.0.0", &v2, &[]);
    fs::write(inst.path().join("Data/b.bin"), b"corrupt").unwrap();
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_eq!(read(inst.path(), "Data/real.part-0000aaaa"), b"shipped");
    let mut want: Vec<String> = v2.iter().map(|f| f.0.to_string()).collect();
    want.push("notes.part-xyz".into());
    want.push("Data/c.part-DEADBEEF".into());
    want.sort();
    assert_eq!(tree(inst.path()), want);
}

#[tokio::test]
async fn sync_rejects_unsafe_path_in_manifest() {
    let (srv, base, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let install = base.path().join("install");
    fs::create_dir_all(&install).unwrap();
    let sha = testkit::put_blob(srv.path(), PID, b"evil");
    let manifest = format!(
        r#"{{"schema":1,"project_id":"{PID}","release_id":"rel_evil","version":"6.6.6","created_at":"t","files":[{{"path":"../evil","size":4,"sha256":"{sha}","blob":{{"encoding":"identity","size":4}}}}]}}"#
    );
    testkit::publish_raw(
        srv.path(),
        &k,
        PID,
        CH,
        1,
        "rel_evil",
        "6.6.6",
        manifest.as_bytes(),
    );

    let res = sync(&remote(srv.path(), &k), &install, &opts(), |_| {}).await;
    assert!(matches!(res, Err(CoreError::InvalidPath(_))), "{res:?}");
    let names: Vec<_> = fs::read_dir(base.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("install")]);
    assert!(tree(&install).is_empty());
}

#[tokio::test]
async fn sync_two_projects_concurrently() {
    const A: &[(&str, &[u8], Policy)] = &[
        ("game_a.exe", b"game a binary", Policy::Managed),
        ("Data/shared.bin", b"from project a", Policy::Managed),
    ];
    const B: &[(&str, &[u8], Policy)] = &[
        ("game_b.exe", b"game b binary", Policy::Managed),
        ("Data/shared.bin", b"from project b", Policy::Managed),
        ("b_only.txt", b"b", Policy::Managed),
    ];
    let (srv_a, srv_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (inst_a, inst_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (ka, kb) = (key(1), key(2));
    let rel_a = publish_dir(srv_a.path(), &ka, "prj_a", CH, 3, "a-1", A, &[]);
    let rel_b = publish_dir(srv_b.path(), &kb, "prj_b", "beta", 7, "b-1", B, &[]);

    let ra = remote_with(
        Arc::new(DirFetcher::new(srv_a.path().to_path_buf())),
        "prj_a",
        &ka,
    );
    let rb = remote_with(
        Arc::new(DirFetcher::new(srv_b.path().to_path_buf())),
        "prj_b",
        &kb,
    );
    let (oa, ob) = (windows_options(CH), windows_options("beta"));
    let (a, b) = tokio::join!(
        sync(&ra, inst_a.path(), &oa, |_| {}),
        sync(&rb, inst_b.path(), &ob, |_| {}),
    );
    assert!(
        matches!(a.unwrap(), SyncOutcome::Updated { ref release_id, .. } if *release_id == rel_a)
    );
    assert!(
        matches!(b.unwrap(), SyncOutcome::Updated { ref release_id, .. } if *release_id == rel_b)
    );
    assert_matches(inst_a.path(), A);
    assert_matches(inst_b.path(), B);

    let sa = LocalState::load(inst_a.path()).unwrap();
    let sb = LocalState::load(inst_b.path()).unwrap();
    assert_eq!(sa.release_id.as_deref(), Some(rel_a.as_str()));
    assert_eq!(sb.release_id.as_deref(), Some(rel_b.as_str()));
    assert_eq!(sa.last_seq.keys().collect::<Vec<_>>(), vec![CH]);
    assert_eq!(sb.last_seq.get("beta"), Some(&7));
    assert_eq!(sa.files.len(), 2);
    assert_eq!(sb.files.len(), 3);

    // The wrong key for a project is rejected.
    let wrong = remote_with(
        Arc::new(DirFetcher::new(srv_b.path().to_path_buf())),
        "prj_b",
        &ka,
    );
    let err = sync(&wrong, inst_a.path(), &ob, |_| {}).await.unwrap_err();
    assert!(matches!(err, CoreError::BadSignature));
}

#[tokio::test]
async fn sync_rejects_mismatched_project_id() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    // Serve project PID's files under another project's prefix.
    let other = srv.path().join("p/prj_other");
    copy_dir(&srv.path().join(format!("p/{PID}")), &other);
    let r = remote_with(
        Arc::new(DirFetcher::new(srv.path().to_path_buf())),
        "prj_other",
        &k,
    );
    let err = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap_err();
    assert!(matches!(err, CoreError::Invalid(_)), "{err:?}");
    assert!(tree(inst.path()).is_empty());
}

#[tokio::test]
async fn sync_applies_remove_list_and_dropped_files() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let r = remote(srv.path(), &k);
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    fs::create_dir_all(inst.path().join("Legacy/sub")).unwrap();
    fs::write(inst.path().join("Legacy/sub/x.dll"), b"x").unwrap();
    fs::write(inst.path().join("player.sav"), b"keep me").unwrap();

    const V4: &[(&str, &[u8], Policy)] = &[
        ("main.exe", b"main v1 main v1 main v1", Policy::Managed),
        ("cfg.ini", b"default=1", Policy::Preserve),
    ];
    publish_dir(srv.path(), &k, PID, CH, 2, "4.0.0", V4, &["legacy/"]);
    let events = Mutex::new(Vec::new());
    sync(&r, inst.path(), &opts(), |e| events.lock().unwrap().push(e))
        .await
        .unwrap();
    assert_eq!(tree(inst.path()), vec!["cfg.ini", "main.exe", "player.sav"]);
    assert!(!inst.path().join("Legacy").exists());
    let deleted: Vec<String> = events
        .into_inner()
        .unwrap()
        .into_iter()
        .filter_map(|e| match e {
            SyncEvent::Deleting(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(deleted.len(), 3, "{deleted:?}");
}

fn copy_dir(from: &Path, to: &Path) {
    for e in walkdir::WalkDir::new(from) {
        let e = e.unwrap();
        let dest: PathBuf = to.join(e.path().strip_prefix(from).unwrap());
        if e.file_type().is_dir() {
            fs::create_dir_all(&dest).unwrap();
        } else {
            fs::copy(e.path(), &dest).unwrap();
        }
    }
}

/// Serves a wrong `.sig` for the pointer on its first `stale` fetches, like a CDN
/// edge holding an old signature; records every requested path.
struct StaleSig {
    inner: DirFetcher,
    stale: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

#[async_trait]
impl Fetcher for StaleSig {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        self.seen.lock().unwrap().push(rel.to_string());
        let is_ptr_sig = rel.contains("/channels/") && rel.contains(".json.sig");
        if is_ptr_sig && take_one(&self.stale) {
            return Ok(Bytes::from(key(9).sign(b"old pointer")));
        }
        self.inner.get(rel).await
    }
}

fn stale_sig_remote(root: &Path, k: &SigningKey, stale: usize) -> (Remote, Arc<StaleSig>) {
    let f = Arc::new(StaleSig {
        inner: DirFetcher::new(root.to_path_buf()),
        stale: AtomicUsize::new(stale),
        seen: Mutex::new(vec![]),
    });
    (remote_with(f.clone(), PID, k), f)
}

#[tokio::test]
async fn sync_retries_pointer_when_sig_is_stale() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let (r, f) = stale_sig_remote(srv.path(), &k, 1);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_matches(inst.path(), V1);
    let seen = f.seen.lock().unwrap();
    let first = format!("p/{PID}/channels/{CH}.json");
    assert_eq!(seen[0], first);
    // The retry bypasses the edge cache with a random query on both objects.
    let busted: Vec<_> = seen.iter().filter(|s| s.contains("?r=")).collect();
    assert_eq!(busted.len(), 2, "{seen:?}");
    assert!(busted[0].starts_with(&format!("{first}?r=")));
    assert!(busted[1].starts_with(&format!("{first}.sig?r=")));
}

#[tokio::test]
async fn sync_pointer_bad_sig_fails_after_retries() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let (r, f) = stale_sig_remote(srv.path(), &k, usize::MAX);
    let err = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap_err();
    assert!(matches!(err, CoreError::BadSignature), "{err:?}");
    // 1 attempt + 2 retries, each fetching pointer and sig.
    assert_eq!(f.seen.lock().unwrap().len(), 6);
}

// ---- cancellation, check, install lock, disk-full ----

fn cancel_on_planned(token: &CancelToken) -> impl Fn(SyncEvent) + Send + Sync + '_ {
    move |e| {
        if matches!(e, SyncEvent::Planned { .. }) {
            token.cancel();
        }
    }
}

#[tokio::test]
async fn cancel_before_first_blob_returns_cancelled_and_leaves_no_part_files() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    let token = CancelToken::new();
    let mut o = opts();
    o.cancel = Some(token.clone());
    let err = sync(&r, inst.path(), &o, cancel_on_planned(&token))
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Cancelled), "{err:?}");
    assert_eq!(tree(inst.path()), Vec::<String>::new());
    assert!(LocalState::load(inst.path()).unwrap().release_id.is_none());
}

#[tokio::test]
async fn cancel_then_sync_again_completes() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    let token = CancelToken::new();
    let mut o = opts();
    o.cancel = Some(token.clone());
    let err = sync(&r, inst.path(), &o, cancel_on_planned(&token))
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Cancelled), "{err:?}");
    // Lock was released: a fresh sync (no token) completes.
    let out = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert!(matches!(out, SyncOutcome::Updated { .. }), "{out:?}");
    assert_matches(inst.path(), V1);
}

/// Every file under `dir` including `.ludix/`, with contents.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            (
                e.path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn check_reports_update_without_writing() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    publish_dir(srv.path(), &k, PID, CH, 2, "2.0.0", V2, &[]);

    let before = snapshot(inst.path());
    let res = check(&r, inst.path(), &opts()).await.unwrap();
    match res {
        CheckResult::UpdateAvailable {
            version,
            download_files,
            ..
        } => {
            assert_eq!(version, "2.0.0");
            assert!(download_files > 0);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(snapshot(inst.path()), before);

    // And on a never-synced install, check writes nothing at all.
    let empty = tempfile::tempdir().unwrap();
    let res = check(&r, empty.path(), &opts()).await.unwrap();
    assert!(
        matches!(res, CheckResult::UpdateAvailable { .. }),
        "{res:?}"
    );
    assert!(snapshot(empty.path()).is_empty());
}

#[tokio::test]
async fn check_up_to_date_after_sync() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 5, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_eq!(
        check(&r, inst.path(), &opts()).await.unwrap(),
        CheckResult::UpToDate
    );
    // A lower seq than accepted is reported as Stale.
    publish_dir(srv.path(), &k, PID, CH, 3, "0.9.0", V1, &[]);
    assert_eq!(
        check(&r, inst.path(), &opts()).await.unwrap(),
        CheckResult::Stale { seen: 3, last: 5 }
    );
}

#[tokio::test]
async fn second_sync_on_same_install_is_busy() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    let held = InstallLock::acquire(inst.path()).unwrap();
    let err = sync(&r, inst.path(), &opts(), |_| {}).await.unwrap_err();
    assert!(matches!(err, CoreError::Busy(_)), "{err:?}");
    assert!(matches!(
        InstallLock::acquire(inst.path()),
        Err(CoreError::Busy(_))
    ));
    drop(held);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    // The lock file is not an install file.
    assert_eq!(
        check(&r, inst.path(), &opts()).await.unwrap(),
        CheckResult::UpToDate
    );
}

/// Every part-file write fails with "no space left on device".
struct FullDisk;

impl Fs for FullDisk {
    fn write(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::StorageFull))
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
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

#[tokio::test]
async fn disk_full_maps_to_diskfull() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    let err = testkit::sync_with_fs(&r, inst.path(), &opts(), Arc::new(FullDisk), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::DiskFull(_)), "{err:?}");
    // Raw OS codes map too.
    let raw = if cfg!(windows) { 112 } else { 28 };
    let e: CoreError = io::Error::from_raw_os_error(raw).into();
    assert!(matches!(e, CoreError::DiskFull(_)), "{e:?}");
}

#[tokio::test]
async fn cancel_after_first_blob_leaves_state_unchanged_and_resumes() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    let token = CancelToken::new();
    let mut o = opts();
    o.cancel = Some(token.clone());
    o.concurrency = 1;
    let before = LocalState::load(inst.path()).unwrap();
    let err = sync(&r, inst.path(), &o, |e| {
        if matches!(e, SyncEvent::Progress { .. }) {
            token.cancel();
        }
    })
    .await
    .unwrap_err();
    assert!(matches!(err, CoreError::Cancelled), "{err:?}");
    // At least one file landed, but not all, and nothing is half-written.
    let files = tree(inst.path());
    assert!(!files.is_empty() && files.len() < V1.len(), "{files:?}");
    assert!(files.iter().all(|f| !f.contains(".part")), "{files:?}");
    assert_eq!(LocalState::load(inst.path()).unwrap(), before);

    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    assert_matches(inst.path(), V1);
}

/// Writes fail with "disk full" while `full` is set.
struct ToggleFull(Arc<std::sync::atomic::AtomicBool>);

impl Fs for ToggleFull {
    fn write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        if self.0.load(Ordering::SeqCst) {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        } else {
            RealFs.write(path, data)
        }
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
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

#[tokio::test]
async fn disk_full_update_keeps_previous_files_and_retry_succeeds() {
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    let r = remote(srv.path(), &k);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    let state_v1 = LocalState::load(inst.path()).unwrap();
    publish_dir(srv.path(), &k, PID, CH, 2, "2.0.0", V2, &[]);

    let full = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let err = testkit::sync_with_fs(
        &r,
        inst.path(),
        &opts(),
        Arc::new(ToggleFull(full.clone())),
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CoreError::DiskFull(_)), "{err:?}");
    assert_matches(inst.path(), V1); // exact V1 contents, no part files
    assert_eq!(LocalState::load(inst.path()).unwrap(), state_v1);

    full.store(false, Ordering::SeqCst);
    let out = testkit::sync_with_fs(&r, inst.path(), &opts(), Arc::new(ToggleFull(full)), |_| {})
        .await
        .unwrap();
    assert!(matches!(out, SyncOutcome::Updated { ref version, .. } if version == "2.0.0"));
    assert_matches(inst.path(), V2);
}

#[tokio::test]
async fn verify_reports_missing_mismatched_and_extra_without_writing() {
    use ludix_core::sync::{verify_install, FileProblem, VerifyResult};
    let (srv, inst, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    let files: &[(&str, &[u8], Policy)] = &[
        ("a.txt", b"aaa", Policy::Managed),
        ("b.txt", b"bbb", Policy::Managed),
        ("old.txt", b"old", Policy::Managed),
    ];
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", files, &[]);
    let r = remote(srv.path(), &k);
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    publish_dir(
        srv.path(),
        &k,
        PID,
        CH,
        2,
        "1.0.1",
        &files[..2],
        &["junk.txt"],
    );
    sync(&r, inst.path(), &opts(), |_| {}).await.unwrap();
    fs::write(inst.path().join("junk.txt"), b"junk").unwrap();
    fs::write(inst.path().join("a.txt"), b"xxx").unwrap();
    fs::remove_file(inst.path().join("b.txt")).unwrap();

    let before = snapshot(inst.path());
    let res = verify_install(&r, inst.path(), &opts()).await.unwrap();
    let VerifyResult::Verified(rep) = res else {
        panic!("{res:?}")
    };
    assert_eq!(rep.version, "1.0.1");
    assert_eq!(
        rep.problems,
        vec![
            ("a.txt".to_string(), FileProblem::Mismatch),
            ("b.txt".to_string(), FileProblem::Missing)
        ]
    );
    assert_eq!(rep.extra, vec!["junk.txt".to_string()]);
    assert_eq!(snapshot(inst.path()), before);

    // Cancelled before it starts.
    let mut o = opts();
    let t = CancelToken::new();
    t.cancel();
    o.cancel = Some(t);
    assert!(matches!(
        verify_install(&r, inst.path(), &o).await,
        Err(CoreError::Cancelled)
    ));

    // Stale pointer: nothing to verify against.
    publish_dir(srv.path(), &k, PID, CH, 1, "0.9.0", &files[..1], &[]);
    assert_eq!(
        verify_install(&r, inst.path(), &opts()).await.unwrap(),
        VerifyResult::Stale { seen: 1, last: 2 }
    );
}

/// Decrement `n` unless it is already 0; true if it was decremented. (A compare-exchange loop rather than
/// `fetch_update`, which newer Rust deprecates in favour of `try_update`, unavailable on older toolchains.)
fn take_one(n: &std::sync::atomic::AtomicUsize) -> bool {
    let mut cur = n.load(std::sync::atomic::Ordering::SeqCst);
    while cur > 0 {
        match n.compare_exchange(
            cur,
            cur - 1,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        ) {
            Ok(_) => return true,
            Err(actual) => cur = actual,
        }
    }
    false
}

// ---- seeding from sibling installs ----

struct Recording {
    inner: DirFetcher,
    gets: Mutex<Vec<String>>,
    prepared: Mutex<Vec<String>>,
}

#[async_trait]
impl Fetcher for Recording {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        self.gets.lock().unwrap().push(rel.to_string());
        self.inner.get(rel).await
    }
    async fn prepare(&self, rels: &[String]) -> Result<(), CoreError> {
        self.prepared.lock().unwrap().extend_from_slice(rels);
        Ok(())
    }
}

fn recording_remote(root: &Path, k: &SigningKey) -> (Remote, Arc<Recording>) {
    let f = Arc::new(Recording {
        inner: DirFetcher::new(root.to_path_buf()),
        gets: Mutex::new(Vec::new()),
        prepared: Mutex::new(Vec::new()),
    });
    (remote_with(f.clone(), PID, k), f)
}

fn blob_rel(data: &[u8]) -> String {
    format!("p/{PID}/blobs/{}", sha256_bytes(data))
}

/// Live is synced at V1; the Beta channel publishes V2 into the same project.
fn live_and_beta() -> (tempfile::TempDir, tempfile::TempDir, SigningKey) {
    let (srv, live, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(1),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", V1, &[]);
    publish_dir(srv.path(), &k, PID, "beta", 1, "2.0.0", V2, &[]);
    (srv, live, k)
}

async fn sync_live(srv: &Path, live: &Path, k: &SigningKey) {
    let r = remote(srv, k);
    sync(&r, live, &opts(), |_| {}).await.unwrap();
}

fn beta_opts(seed: &Path) -> SyncOptions {
    SyncOptions {
        seed_from: vec![seed.to_path_buf()],
        ..windows_options("beta")
    }
}

#[tokio::test]
async fn seed_copies_matching_file_instead_of_download() {
    let (srv, live, k) = live_and_beta();
    sync_live(srv.path(), live.path(), &k).await;
    let beta = tempfile::tempdir().unwrap();
    let (r, rec) = recording_remote(srv.path(), &k);
    let events = Mutex::new(Vec::new());
    sync(&r, beta.path(), &beta_opts(live.path()), |e| {
        events.lock().unwrap().push(e)
    })
    .await
    .unwrap();
    assert_matches(beta.path(), V2);
    let gets = rec.gets.lock().unwrap().clone();
    for seeded in [&V1[1].1, &V1[3].1] {
        assert!(!gets.contains(&blob_rel(seeded)), "{gets:?}");
    }
    // Only the two changed files are fetched, and only they are handed to prepare.
    let want = vec![blob_rel(V2[0].1), blob_rel(V2[2].1)];
    let mut fetched: Vec<String> = gets.into_iter().filter(|g| g.contains("/blobs/")).collect();
    fetched.sort();
    let mut want_sorted = want.clone();
    want_sorted.sort();
    assert_eq!(fetched, want_sorted);
    let mut prepared = rec.prepared.lock().unwrap().clone();
    prepared.sort();
    assert_eq!(prepared, want_sorted);
    // Progress: the total is the whole plan, the last step reaches it, and it never goes down.
    let ev = events.lock().unwrap().clone();
    let progress: Vec<(u64, u64)> = ev
        .iter()
        .filter_map(|e| match e {
            SyncEvent::Progress {
                done_bytes,
                total_bytes,
            } => Some((*done_bytes, *total_bytes)),
            _ => None,
        })
        .collect();
    let total = progress[0].1;
    assert!(progress.iter().all(|p| p.1 == total));
    assert!(progress.windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(progress.last().unwrap().0, total);
    assert!(progress[0].0 > 0 && progress[0].0 < total);
}

#[tokio::test]
async fn corrupt_seed_falls_back_to_download() {
    let (srv, live, k) = live_and_beta();
    sync_live(srv.path(), live.path(), &k).await;
    // Same size and mtime as recorded, different content.
    let a = live.path().join("Data/a.bin");
    let mtime = fs::metadata(&a).unwrap().modified().unwrap();
    let mut bad = read(live.path(), "Data/a.bin");
    bad[0] ^= 0xff;
    fs::write(&a, bad).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&a)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    let beta = tempfile::tempdir().unwrap();
    let (r, rec) = recording_remote(srv.path(), &k);
    sync(&r, beta.path(), &beta_opts(live.path()), |_| {})
        .await
        .unwrap();
    assert_matches(beta.path(), V2);
    assert!(rec.gets.lock().unwrap().contains(&blob_rel(V1[1].1)));
    assert!(rec.prepared.lock().unwrap().contains(&blob_rel(V1[1].1)));
    assert_eq!(tree(beta.path()).len(), V2.len(), "no part files left");
}

#[tokio::test]
async fn seed_with_changed_or_missing_file_is_not_used() {
    let (srv, live, k) = live_and_beta();
    sync_live(srv.path(), live.path(), &k).await;
    fs::write(live.path().join("Data/a.bin"), b"edited after sync").unwrap();
    fs::remove_file(live.path().join("cfg.ini")).unwrap();
    let beta = tempfile::tempdir().unwrap();
    let (r, rec) = recording_remote(srv.path(), &k);
    sync(&r, beta.path(), &beta_opts(live.path()), |_| {})
        .await
        .unwrap();
    assert_matches(beta.path(), V2);
    assert!(rec.gets.lock().unwrap().contains(&blob_rel(V1[1].1)));
}

#[tokio::test]
async fn seed_never_modifies_source() {
    let (srv, live, k) = live_and_beta();
    sync_live(srv.path(), live.path(), &k).await;
    let snapshot = |dir: &Path| {
        walkdir::WalkDir::new(dir)
            .sort_by_file_name()
            .into_iter()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().is_file() && e.file_name() != "lock")
            .map(|e| {
                let m = e.metadata().unwrap();
                (
                    e.path().to_path_buf(),
                    fs::read(e.path()).unwrap(),
                    m.modified().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    // Make the seed read-only: a seeding that tried to write or move it would fail.
    for rel in ["main.exe", "Data/a.bin", "Data/b.bin", "cfg.ini"] {
        let p = live.path().join(rel);
        let mut perm = fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&p, perm).unwrap();
    }
    let before = snapshot(live.path());
    // Holding the seed's install lock must not matter either: seeding never takes it.
    let _held = InstallLock::acquire(live.path()).unwrap();
    let beta = tempfile::tempdir().unwrap();
    sync(
        &remote(srv.path(), &k),
        beta.path(),
        &beta_opts(live.path()),
        |_| {},
    )
    .await
    .unwrap();
    assert_matches(beta.path(), V2);
    assert_eq!(snapshot(live.path()), before);
    drop(_held);
    for rel in ["main.exe", "Data/a.bin", "Data/b.bin", "cfg.ini"] {
        let p = live.path().join(rel);
        let mut perm = fs::metadata(&p).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(&p, perm).unwrap();
    }
}

#[tokio::test]
async fn seed_dir_that_is_missing_or_has_no_state_is_ignored() {
    let (srv, _live, k) = live_and_beta();
    let (empty, beta) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let o = SyncOptions {
        seed_from: vec![
            PathBuf::from("Z:/does/not/exist"),
            empty.path().to_path_buf(),
        ],
        ..windows_options("beta")
    };
    sync(&remote(srv.path(), &k), beta.path(), &o, |_| {})
        .await
        .unwrap();
    assert_matches(beta.path(), V2);
}
