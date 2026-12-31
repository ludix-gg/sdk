//! Mixed versions: `ldx` and launchers are versioned separately and share the update format and an install's
//! `.ludix/state.json`. An older client refuses a newer update format before touching the install, ignores fields
//! it doesn't know, and starts afresh (never fails) on a state file from a newer writer.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ludix_core::fetch::DirFetcher;
use ludix_core::model::{Policy, SCHEMA};
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::state::{LocalState, STATE_SCHEMA, SYSTEMS_STATE_SCHEMA};
use ludix_core::sync::{check, sync, Remote, SyncOutcome};
use ludix_core::testkit::{self, publish_dir, windows_options};
use ludix_core::CoreError;

const PID: &str = "prj_compat";
const CH: &str = "live";
const FILES: &[(&str, &[u8], Policy)] = &[
    ("game.exe", b"game v1", Policy::Managed),
    ("Data/a.bin", b"aaaa", Policy::Managed),
];

fn key() -> SigningKey {
    SigningKey::from_seed([7; 32])
}

fn remote(root: &Path, key: &SigningKey) -> Remote {
    let mut r = Remote::new(
        Arc::new(DirFetcher::new(root.to_path_buf())),
        PID.into(),
        PublicKey::from_base64(&key.public_b64()).unwrap(),
    );
    r.pointer_retry_delays = vec![Duration::from_millis(1); 2];
    r
}

fn state_path(install: &Path) -> std::path::PathBuf {
    install.join(".ludix").join("state.json")
}

/// A manifest one format newer than this build: refused by `sync` and `check`, with a message that says what to
/// do, and the install (files and state) is left exactly as it was.
#[tokio::test]
async fn a_newer_update_format_is_refused_before_anything_is_written() {
    let (srv, install, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", FILES, &[]);
    sync(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await
    .unwrap();
    let before_state = fs::read(state_path(install.path())).unwrap();

    let newer = SCHEMA + 1;
    let sha = testkit::put_blob(srv.path(), PID, b"game v2");
    let manifest = format!(
        r#"{{"schema":{newer},"project_id":"{PID}","release_id":"rel_next","version":"2.0.0","created_at":"t","chunks":[],"files":[{{"path":"game.exe","size":7,"sha256":"{sha}","blob":{{"encoding":"identity","size":7}}}}]}}"#
    );
    testkit::publish_raw(
        srv.path(),
        &k,
        PID,
        CH,
        2,
        "rel_next",
        "2.0.0",
        manifest.as_bytes(),
    );

    let res = check(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
    )
    .await;
    assert!(
        matches!(res, Err(CoreError::UnsupportedSchema(n)) if n == newer),
        "{res:?}"
    );
    let res = sync(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await;
    let err = res.unwrap_err();
    assert!(
        matches!(err, CoreError::UnsupportedSchema(n) if n == newer),
        "{err:?}"
    );
    assert!(err.to_string().contains("update the launcher"), "{err}");

    assert_eq!(
        fs::read(install.path().join("game.exe")).unwrap(),
        b"game v1"
    );
    assert_eq!(fs::read(state_path(install.path())).unwrap(), before_state);
}

/// Additive changes keep the format number: fields this build doesn't know are ignored.
#[tokio::test]
async fn unknown_fields_in_the_same_format_are_ignored() {
    let (srv, install, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(),
    );
    let sha = testkit::put_blob(srv.path(), PID, b"game v1");
    let manifest = format!(
        r#"{{"schema":{SCHEMA},"project_id":"{PID}","release_id":"rel_1","version":"1.0.0","created_at":"t","later_field":{{"x":1}},"files":[{{"path":"game.exe","size":7,"sha256":"{sha}","blob":{{"encoding":"identity","size":7}},"later_file_field":true}}]}}"#
    );
    testkit::publish_raw(
        srv.path(),
        &k,
        PID,
        CH,
        1,
        "rel_1",
        "1.0.0",
        manifest.as_bytes(),
    );
    sync(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(
        fs::read(install.path().join("game.exe")).unwrap(),
        b"game v1"
    );
}

/// A state file from a newer writer (a newer `ldx` or launcher synced this folder) is not trusted as a cache: the next
/// sync hashes the install again, works, and writes this build's format. Its channels' last accepted `seq` is kept,
/// so an older pointer can't roll the install back. A state file from before the stamp is schema 1.
#[tokio::test]
async fn state_from_a_newer_writer_is_ignored_and_rewritten() {
    let (srv, install, k) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        key(),
    );
    publish_dir(srv.path(), &k, PID, CH, 1, "1.0.0", FILES, &[]);
    sync(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await
    .unwrap();

    let newer = format!(
        r#"{{"schema":{},"release_id":"rel_from_the_future","last_seq":{{"live":99}},"files":{{}},"new_thing":[1,2]}}"#,
        SYSTEMS_STATE_SCHEMA + 1
    );
    fs::write(state_path(install.path()), newer).unwrap();
    let loaded = LocalState::load(install.path()).unwrap();
    assert_eq!(
        loaded,
        LocalState {
            last_seq: [(CH.to_string(), 99)].into(),
            ..LocalState::default()
        },
        "a newer state file keeps only its last seen seq"
    );
    // The newer writer accepted seq 99: seq 1 is an older pointer, refused.
    let r = sync(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await
    .unwrap();
    assert!(
        matches!(r, SyncOutcome::StalePointer { seen: 1, last: 99 }),
        "{r:?}"
    );

    // With the seq it really saw, the sync works and rewrites the file in this build's format.
    let newer = format!(
        r#"{{"schema":{},"release_id":"rel_from_the_future","last_seq":{{"{CH}":1}},"files":{{}},"new_thing":[1,2]}}"#,
        SYSTEMS_STATE_SCHEMA + 1
    );
    fs::write(state_path(install.path()), newer).unwrap();
    sync(
        &remote(srv.path(), &k),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await
    .unwrap();
    let state = LocalState::load(install.path()).unwrap();
    assert_eq!(state.schema, STATE_SCHEMA);
    assert_eq!(state.last_seq.get(CH), Some(&1));
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(state_path(install.path())).unwrap()).unwrap();
    assert_eq!(raw["schema"], STATE_SCHEMA);

    fs::write(
        state_path(install.path()),
        r#"{"release_id":"rel_old","last_seq":{"live":1},"files":{}}"#,
    )
    .unwrap();
    let old = LocalState::load(install.path()).unwrap();
    assert_eq!(
        (old.schema, old.release_id.as_deref()),
        (1, Some("rel_old"))
    );
}
