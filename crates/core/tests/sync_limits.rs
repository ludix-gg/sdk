//! How many blobs `sync` downloads at once: up to `concurrency`, with large ones (over 1 MiB) also held to
//! `max_bytes_in_flight` (one larger than that goes as the only large one), and a large file doesn't hold up small
//! ones.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use ludix_core::fetch::{DirFetcher, Fetcher};
use ludix_core::model::Policy;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::sync::{sync, Remote, SyncOptions};
use ludix_core::testkit::{publish_dir, windows_options};
use ludix_core::CoreError;

const PID: &str = "prj_limits";
const MIB: usize = 1024 * 1024;
/// How long blobs are held, at most, for a lower bound to be seen (from the first blob on).
const HOLD_AT_MOST: Duration = Duration::from_secs(10);

/// Serves a folder, holding each blob for a moment and recording how many blobs and bytes were out at once.
///
/// A test that checks a lower bound (at least so many at once) also holds every blob until that many were seen, up to
/// [`HOLD_AT_MOST`] after the first blob: a fixed moment alone may pass before the next downloads start on a slow,
/// busy machine. Upper bounds need no waiting; holding longer only makes them stricter.
#[derive(Default)]
struct Watch {
    /// The lower bound the test checks (`None`: none).
    until: Option<fn(&Watch) -> bool>,
    first: OnceLock<Instant>,
    count: AtomicUsize,
    bytes: AtomicU64,
    max_count: AtomicUsize,
    max_bytes: AtomicU64,
    /// Most blobs out at once while a blob of at least 1 MiB was out.
    max_count_beside_large: AtomicUsize,
    large_out: AtomicUsize,
}

struct Slow {
    inner: DirFetcher,
    watch: Arc<Watch>,
}

#[async_trait]
impl Fetcher for Slow {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        let data = self.inner.get(rel).await?;
        if !rel.contains("/blobs/") {
            return Ok(data);
        }
        let (w, len) = (&self.watch, data.len() as u64);
        let large = len >= MIB as u64;
        if large {
            w.large_out.fetch_add(1, Ordering::SeqCst);
        }
        let c = w.count.fetch_add(1, Ordering::SeqCst) + 1;
        let b = w.bytes.fetch_add(len, Ordering::SeqCst) + len;
        w.max_count.fetch_max(c, Ordering::SeqCst);
        w.max_bytes.fetch_max(b, Ordering::SeqCst);
        if w.large_out.load(Ordering::SeqCst) > 0 {
            w.max_count_beside_large.fetch_max(c, Ordering::SeqCst);
        }
        tokio::time::sleep(Duration::from_millis(if large { 300 } else { 20 })).await;
        if let Some(until) = w.until {
            let first = *w.first.get_or_init(Instant::now);
            while !until(w) && first.elapsed() < HOLD_AT_MOST {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        w.count.fetch_sub(1, Ordering::SeqCst);
        w.bytes.fetch_sub(len, Ordering::SeqCst);
        if large {
            w.large_out.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(data)
    }
}

fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut v = Vec::with_capacity(len + 8);
    while v.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(len);
    v
}

async fn run(
    files: &[(String, Vec<u8>)],
    until: Option<fn(&Watch) -> bool>,
    set: impl FnOnce(&mut SyncOptions),
) -> Arc<Watch> {
    let key = SigningKey::from_seed([3; 32]);
    let root = tempfile::tempdir().unwrap();
    let entries: Vec<(&str, &[u8], Policy)> = files
        .iter()
        .map(|(p, d)| (p.as_str(), d.as_slice(), Policy::Managed))
        .collect();
    publish_dir(root.path(), &key, PID, "live", 1, "1.0.0", &entries, &[]);
    let watch = Arc::new(Watch {
        until,
        ..Watch::default()
    });
    let fetcher = Slow {
        inner: DirFetcher::new(root.path().to_path_buf()),
        watch: watch.clone(),
    };
    let mut remote = Remote::new(
        Arc::new(fetcher),
        PID.into(),
        PublicKey::from_base64(&key.public_b64()).unwrap(),
    );
    remote.pointer_retry_delays = Vec::new();
    let install = tempfile::tempdir().unwrap();
    let mut opts = windows_options("live");
    set(&mut opts);
    sync(&remote, install.path(), &opts, |_| {}).await.unwrap();
    for (p, d) in files {
        assert_eq!(&std::fs::read(install.path().join(p)).unwrap(), d, "{p}");
    }
    watch
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_small_files_go_up_to_the_concurrency() {
    let files: Vec<_> = (0..120u64)
        .map(|i| (format!("s/{i}.bin"), noise(i + 1, 2048)))
        .collect();
    let w = run(
        &files,
        Some(|w| w.max_count.load(Ordering::SeqCst) > 8),
        |o| o.concurrency = 24,
    )
    .await;
    let max = w.max_count.load(Ordering::SeqCst);
    assert!(max > 8 && max <= 24, "most at once: {max}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_files_are_held_to_the_byte_budget_and_an_oversize_one_goes_alone() {
    let mut files: Vec<_> = (0..4u64)
        .map(|i| (format!("big{i}.bin"), noise(100 + i, 3 * MIB)))
        .collect();
    files.push(("huge.bin".into(), noise(200, 10 * MIB)));
    let w = run(&files, None, |o| {
        o.concurrency = 32;
        o.max_bytes_in_flight = 7 * MIB as u64;
    })
    .await;
    // Two 3 MiB files fit in 7 MiB, three don't; the 10 MiB one only ever ran alone.
    let max = w.max_bytes.load(Ordering::SeqCst);
    assert!(max <= 10 * MIB as u64 + 64, "most bytes at once: {max}");
    assert!(w.max_count_beside_large.load(Ordering::SeqCst) <= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_file_does_not_hold_up_small_ones() {
    let mut files = vec![("a-big.bin".to_string(), noise(1, 6 * MIB))];
    files.extend((0..60u64).map(|i| (format!("s/{i}.bin"), noise(i + 10, 1024))));
    let w = run(
        &files,
        Some(|w| w.max_count_beside_large.load(Ordering::SeqCst) > 4),
        |o| {
            o.concurrency = 16;
            o.max_bytes_in_flight = 4 * MIB as u64;
        },
    )
    .await;
    // The big file is first and over the budget: it runs as the only large one, and the small ones go many at a time
    // beside it.
    assert!(w.max_count_beside_large.load(Ordering::SeqCst) > 4);
}
