//! Timing of `sync` with many small files and with large ones, against a local server that adds a fixed round trip
//! (`testkit::bench`). Not part of the normal test run: `cargo test --release -p ludix-core --features testkit --test
//! perf -- --ignored --nocapture` (the `perf` workflow runs it). Prints a Markdown table.
//!
//! The shape follows a real game: about 4,000 files, most of them small. The large case checks that big files are
//! not slower.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ludix_core::fetch::HttpFetcher;
use ludix_core::model::Policy;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::sync::{sync, Remote, SyncOptions, SyncOutcome};
use ludix_core::testkit::bench::BenchServer;
use ludix_core::testkit::{publish_dir, windows_options};

const PID: &str = "prj_perf";
const CH: &str = "live";

/// Deterministic incompressible bytes.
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

struct Case {
    name: &'static str,
    files: Vec<(String, Vec<u8>)>,
}

fn small_files() -> Case {
    // 4,000 files of 1 to 16 KiB in 40 folders.
    let files = (0..4000u64)
        .map(|i| {
            let len = 1024 + (i as usize * 3761) % (15 * 1024);
            (
                format!("data/d{:02}/f{i:04}.bin", i % 40),
                noise(i + 1, len),
            )
        })
        .collect();
    Case {
        name: "4000 small files",
        files,
    }
}

fn large_files() -> Case {
    let files = (0..2u64)
        .map(|i| (format!("pak{i}.bin"), noise(1000 + i, 128 * 1024 * 1024)))
        .collect();
    Case {
        name: "2 x 128 MiB",
        files,
    }
}

fn medium_files() -> Case {
    let files = (0..8u64)
        .map(|i| (format!("pak{i}.bin"), noise(2000 + i, 32 * 1024 * 1024)))
        .collect();
    Case {
        name: "8 x 32 MiB",
        files,
    }
}

fn latencies() -> Vec<u64> {
    std::env::var("LUDIX_PERF_LATENCIES_MS")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![20, 80, 200])
}

/// How a case sets the options.
type Set = fn(&mut SyncOptions);

/// The settings each case runs with: a label and how to set the options.
fn variants() -> Vec<(&'static str, Set)> {
    vec![
        (
            "concurrency 8 (the old default)",
            (|o: &mut SyncOptions| o.concurrency = 8) as Set,
        ),
        (
            "concurrency 16",
            (|o: &mut SyncOptions| o.concurrency = 16) as Set,
        ),
        (
            "concurrency 32",
            (|o: &mut SyncOptions| o.concurrency = 32) as Set,
        ),
        (
            "concurrency 64",
            (|o: &mut SyncOptions| o.concurrency = 64) as Set,
        ),
        (
            "concurrency 128",
            (|o: &mut SyncOptions| o.concurrency = 128) as Set,
        ),
        ("the defaults", (|_: &mut SyncOptions| {}) as Set),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "timing; run with --ignored (the perf workflow)"]
async fn sync_timing() {
    let key = SigningKey::from_seed([9; 32]);
    let pk = PublicKey::from_base64(&key.public_b64()).unwrap();
    println!("\n| case | latency | settings | seconds | connections | most requests at once |");
    println!("|---|---|---|---|---|---|");
    for case in [small_files(), large_files(), medium_files()] {
        let root = tempfile::tempdir().unwrap();
        let entries: Vec<(&str, &[u8], Policy)> = case
            .files
            .iter()
            .map(|(p, d)| (p.as_str(), d.as_slice(), Policy::Managed))
            .collect();
        publish_dir(root.path(), &key, PID, CH, 1, "1.0.0", &entries, &[]);
        drop(entries);
        for lat in latencies() {
            for (label, set) in variants() {
                let server =
                    BenchServer::serve_dir(Duration::from_millis(lat), root.path().to_path_buf());
                let mut remote = Remote::new(
                    Arc::new(HttpFetcher::new(server.base.parse().unwrap())),
                    PID.into(),
                    pk.clone(),
                );
                remote.pointer_retry_delays = Vec::new();
                let install = tempfile::tempdir().unwrap();
                let mut opts = windows_options(CH);
                set(&mut opts);
                let t = Instant::now();
                let outcome = sync(&remote, install.path(), &opts, |_| {}).await.unwrap();
                let secs = t.elapsed().as_secs_f64();
                assert!(
                    matches!(outcome, SyncOutcome::Updated { .. }),
                    "{outcome:?}"
                );
                println!(
                    "| {} | {lat} ms | {label} | {secs:.2} | {} | {} |",
                    case.name,
                    server.connections(),
                    server.max_in_flight()
                );
            }
        }
    }
}
