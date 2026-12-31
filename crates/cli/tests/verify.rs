use std::fs;
use std::sync::Arc;

use ludix_cli::syncing::verify_with;
use ludix_core::fetch::DirFetcher;
use ludix_core::model::Policy;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::sync::{sync, Remote};
use ludix_core::testkit::{publish_dir, windows_options};

const PID: &str = "prj_test";

fn setup() -> (tempfile::TempDir, tempfile::TempDir, SigningKey, Remote) {
    let cdn = tempfile::tempdir().unwrap();
    let install = tempfile::tempdir().unwrap();
    let key = SigningKey::from_seed([7; 32]);
    let remote = Remote::new(
        Arc::new(DirFetcher::new(cdn.path().to_path_buf())),
        PID.into(),
        PublicKey::from_base64(&key.public_b64()).unwrap(),
    );
    (cdn, install, key, remote)
}

#[tokio::test]
async fn verify_reports_missing_and_mismatched_downloads_nothing() {
    let (cdn, install, key, remote) = setup();
    publish_dir(
        cdn.path(),
        &key,
        PID,
        "live",
        1,
        "1.0.0",
        &[
            ("a.txt", b"aaa", Policy::Managed),
            ("b.txt", b"bbb", Policy::Managed),
        ],
        &[],
    );
    assert_eq!(
        verify_with(&remote, "live", install.path(), None)
            .await
            .unwrap(),
        2
    );
    assert!(!install.path().join("a.txt").exists());
    sync(&remote, install.path(), &windows_options("live"), |_| {})
        .await
        .unwrap();
    assert_eq!(
        verify_with(&remote, "live", install.path(), None)
            .await
            .unwrap(),
        0
    );
    fs::write(install.path().join("a.txt"), b"xxx").unwrap();
    fs::remove_file(install.path().join("b.txt")).unwrap();
    assert_eq!(
        verify_with(&remote, "live", install.path(), None)
            .await
            .unwrap(),
        2
    );
    assert_eq!(fs::read(install.path().join("a.txt")).unwrap(), b"xxx");
}

#[tokio::test]
async fn verify_on_stale_pointer_is_ok_not_mismatch() {
    let (cdn, install, key, remote) = setup();
    publish_dir(
        cdn.path(),
        &key,
        PID,
        "live",
        5,
        "2.0.0",
        &[("a.txt", b"new", Policy::Managed)],
        &[],
    );
    sync(&remote, install.path(), &windows_options("live"), |_| {})
        .await
        .unwrap();
    // A stale cached pointer (seq 3) naming other content.
    publish_dir(
        cdn.path(),
        &key,
        PID,
        "live",
        3,
        "1.0.0",
        &[("a.txt", b"old", Policy::Managed)],
        &[],
    );
    assert_eq!(
        verify_with(&remote, "live", install.path(), None)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn verify_and_sync_report_busy_when_install_is_locked() {
    let (cdn, install, key, remote) = setup();
    publish_dir(
        cdn.path(),
        &key,
        PID,
        "live",
        1,
        "1.0.0",
        &[("a.txt", b"aaa", Policy::Managed)],
        &[],
    );
    let held = ludix_core::state::InstallLock::acquire(install.path()).unwrap();
    let err = verify_with(&remote, "live", install.path(), None)
        .await
        .unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("in use by another process"), "{msg}");
    assert!(msg.contains("retry"), "{msg}");
    let err = sync(&remote, install.path(), &windows_options("live"), |_| {})
        .await
        .unwrap_err();
    assert!(err.to_string().contains("in use by another process"));
    drop(held);
    assert_eq!(
        verify_with(&remote, "live", install.path(), None)
            .await
            .unwrap(),
        1
    );
}
