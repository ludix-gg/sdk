//! The headless launcher side of the root repo's `scripts/private-channel-e2e.sh`: the update core against a real
//! server, as a launcher with a device credential runs it. Ignored; the script runs one phase at a time:
//!
//! - `sync`: live from the CDN, then Beta through `/play/v1` with the device credential, seeded from live, so only
//!   the file Beta adds is downloaded.
//! - `revoked`: Beta is refused (`AccessDenied("revoked")`); live still syncs from the CDN.
//! - `promoted`: live from the CDN now serves Beta's release.
//!
//! Env (set by the script): `PC_PHASE`, `E2E_API`, `E2E_CDN`, `PRJ`, `PUBKEY`, `PC_CREDENTIAL`, `PC_DEVICE`,
//! `PC_LIVE_DIR`, `PC_BETA_DIR`, `PC_BETA_VERSION`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use ludix_core::fetch::{Fetcher, HttpFetcher};
use ludix_core::play::PlayFetcher;
use ludix_core::sign::PublicKey;
use ludix_core::sync::{sync, verify_install, Remote, SyncOutcome, VerifyResult};
use ludix_core::testkit::windows_options;
use ludix_core::CoreError;
use reqwest::Url;

fn env(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} is not set (run scripts/private-channel-e2e.sh)"))
}

/// Counts blob downloads, so the test can tell seeded files from downloaded ones.
struct Counting {
    inner: Arc<dyn Fetcher>,
    blobs: AtomicUsize,
}

#[async_trait]
impl Fetcher for Counting {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        if rel.contains("/blobs/") {
            self.blobs.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.get(rel).await
    }

    async fn prepare(&self, rels: &[String]) -> Result<(), CoreError> {
        self.inner.prepare(rels).await
    }
}

fn remote(fetcher: Arc<dyn Fetcher>) -> Remote {
    let key = PublicKey::from_base64(&env("PUBKEY")).expect("PUBKEY");
    Remote::new(fetcher, env("PRJ"), key)
}

fn cdn() -> Arc<dyn Fetcher> {
    Arc::new(HttpFetcher::new(Url::parse(&env("E2E_CDN")).unwrap()))
}

fn beta(blobs: &Arc<Counting>) -> Remote {
    remote(blobs.clone())
}

fn play_counting() -> Arc<Counting> {
    let play = PlayFetcher::with_device(
        Url::parse(&env("E2E_API")).unwrap(),
        env("PC_CREDENTIAL"),
        env("PC_DEVICE"),
    )
    .for_channel(env("PRJ"), "beta");
    Arc::new(Counting {
        inner: Arc::new(play),
        blobs: AtomicUsize::new(0),
    })
}

async fn verified(remote: &Remote, dir: &Path, channel: &str) -> String {
    match verify_install(remote, dir, &windows_options(channel))
        .await
        .expect("verify")
    {
        VerifyResult::Verified(r) => {
            assert!(r.problems.is_empty(), "{channel}: {:?}", r.problems);
            r.version
        }
        other => panic!("{channel}: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs the server from scripts/private-channel-e2e.sh"]
async fn private_channel_e2e() {
    let live_dir = PathBuf::from(env("PC_LIVE_DIR"));
    let beta_dir = PathBuf::from(env("PC_BETA_DIR"));
    let live = remote(cdn());
    match env("PC_PHASE").as_str() {
        "sync" => {
            let out = sync(&live, &live_dir, &windows_options("live"), |_| {})
                .await
                .expect("live sync");
            assert!(matches!(out, SyncOutcome::Updated { .. }), "live: {out:?}");

            let counting = play_counting();
            let mut opts = windows_options("beta");
            opts.seed_from = vec![live_dir.clone()];
            let out = sync(&beta(&counting), &beta_dir, &opts, |_| {})
                .await
                .expect("beta sync");
            match out {
                SyncOutcome::Updated { version, .. } => assert_eq!(version, env("PC_BETA_VERSION")),
                other => panic!("beta: {other:?}"),
            }
            // Beta shares two files with live and adds one: the shared ones are copied from live.
            assert_eq!(
                counting.blobs.load(Ordering::SeqCst),
                1,
                "blob downloads for beta"
            );
            assert_eq!(
                verified(&beta(&play_counting()), &beta_dir, "beta").await,
                env("PC_BETA_VERSION")
            );
            verified(&live, &live_dir, "live").await;
            println!("PC_SYNC_OK beta seeded from live, 1 blob downloaded");
        }
        "revoked" => {
            let err = sync(
                &beta(&play_counting()),
                &beta_dir,
                &windows_options("beta"),
                |_| {},
            )
            .await
            .expect_err("beta after revoke");
            match err {
                CoreError::AccessDenied(code) => assert_eq!(code, "revoked"),
                other => panic!("beta after revoke: {other:?}"),
            }
            let out = sync(&live, &live_dir, &windows_options("live"), |_| {})
                .await
                .expect("live sync");
            assert!(matches!(out, SyncOutcome::UpToDate), "live: {out:?}");
            println!("PC_REVOKED_OK beta refused (revoked), live up to date");
        }
        "promoted" => {
            let out = sync(&live, &live_dir, &windows_options("live"), |_| {})
                .await
                .expect("live sync");
            match out {
                SyncOutcome::Updated { version, .. } => assert_eq!(version, env("PC_BETA_VERSION")),
                other => panic!("live after promotion: {other:?}"),
            }
            assert_eq!(
                verified(&live, &live_dir, "live").await,
                env("PC_BETA_VERSION")
            );
            println!("PC_PROMOTED_OK live serves the promoted release from the CDN");
        }
        other => panic!("unknown PC_PHASE {other:?}"),
    }
}
