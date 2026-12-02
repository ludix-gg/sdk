//! Test helpers: publish signed releases in the spec 5.1 layout to a local
//! directory, and run `sync` against an injected filesystem.
//!
//! Helpers panic on I/O errors; they are for tests only.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::blob;
use crate::hash::sha256_bytes;
use crate::model::{BlobInfo, FileEntry, Manifest, Pointer, Policy};
use crate::sign::SigningKey;
use crate::sync::{Remote, SyncEvent, SyncOptions, SyncOutcome};
use crate::CoreError;

pub use crate::fsio::{Fs, RealFs};

const TIMESTAMP: &str = "2026-12-01T00:00:00Z";

/// `sync` with a caller-supplied filesystem (e.g. one that simulates a locked file).
pub async fn sync_with_fs(
    remote: &Remote,
    install: &Path,
    opts: &SyncOptions,
    fs: Arc<dyn Fs>,
    on_event: impl Fn(SyncEvent) + Send + Sync,
) -> Result<SyncOutcome, CoreError> {
    crate::sync::sync_with_fs(remote, install, opts, fs, on_event).await
}

fn project_dir(root: &Path, project_id: &str) -> PathBuf {
    root.join("p").join(project_id)
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().expect("path has a parent")).expect("create dir");
    fs::write(path, data).expect("write file");
}

fn write_signed(path: &Path, key: &SigningKey, data: &[u8]) {
    write(path, data);
    let mut sig = path.as_os_str().to_os_string();
    sig.push(".sig");
    write(Path::new(&sig), key.sign(data).as_bytes());
}

/// Stores `data` as `blobs/{sha256}` (zstd when smaller); returns the sha256.
pub fn put_blob(root: &Path, project_id: &str, data: &[u8]) -> String {
    put_blob_info(root, project_id, data).0
}

fn put_blob_info(root: &Path, project_id: &str, data: &[u8]) -> (String, BlobInfo) {
    let sha = sha256_bytes(data);
    let (encoding, stored) = blob::encode(data);
    write(
        &project_dir(root, project_id).join("blobs").join(&sha),
        &stored,
    );
    let info = BlobInfo {
        encoding,
        size: stored.len() as u64,
    };
    (sha, info)
}

/// Writes `manifest` verbatim as release `release_id` (signed) and points
/// `channel` at it with `seq` (signed). The manifest bytes are not validated.
#[allow(clippy::too_many_arguments)]
pub fn publish_raw(
    root: &Path,
    key: &SigningKey,
    project_id: &str,
    channel: &str,
    seq: u64,
    release_id: &str,
    version: &str,
    manifest: &[u8],
) {
    let dir = project_dir(root, project_id);
    write_signed(
        &dir.join("releases").join(format!("{release_id}.json")),
        key,
        manifest,
    );
    let pointer = Pointer {
        schema: 1,
        project_id: project_id.into(),
        channel: channel.into(),
        seq,
        release_id: release_id.into(),
        version: version.into(),
        manifest_sha256: sha256_bytes(manifest),
        published_at: TIMESTAMP.into(),
    };
    write_signed(
        &dir.join("channels").join(format!("{channel}.json")),
        key,
        &serde_json::to_vec(&pointer).expect("serialize pointer"),
    );
}

/// Publishes a release with `files` and `remove`, and points `channel` at it.
/// The release id is derived from the content, so republishing identical
/// content yields the same release (byte-identical manifest). Returns the id.
#[allow(clippy::too_many_arguments)]
pub fn publish_dir(
    root: &Path,
    key: &SigningKey,
    project_id: &str,
    channel: &str,
    seq: u64,
    version: &str,
    files: &[(&str, &[u8], Policy)],
    remove: &[&str],
) -> String {
    let entries: Vec<FileEntry> = files
        .iter()
        .map(|(path, data, policy)| {
            let (sha256, blob) = put_blob_info(root, project_id, data);
            FileEntry {
                path: (*path).into(),
                size: data.len() as u64,
                sha256,
                blob,
                policy: *policy,
            }
        })
        .collect();
    let remove: Vec<String> = remove.iter().map(|r| (*r).into()).collect();
    let identity =
        serde_json::to_vec(&(project_id, version, &entries, &remove)).expect("serialize identity");
    let release_id = format!("rel_{}", &sha256_bytes(&identity)[..16]);
    let manifest = Manifest {
        schema: 1,
        project_id: project_id.into(),
        release_id: release_id.clone(),
        version: version.into(),
        created_at: TIMESTAMP.into(),
        files: entries,
        remove,
    };
    let bytes = serde_json::to_vec_pretty(&manifest).expect("serialize manifest");
    publish_raw(
        root,
        key,
        project_id,
        channel,
        seq,
        &release_id,
        version,
        &bytes,
    );
    release_id
}
