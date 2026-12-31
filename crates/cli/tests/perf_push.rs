//! Timing of `ldx push` with many small files and with large ones, against a fake API and fake storage on two local
//! servers that add a fixed round trip (`ludix_core::testkit::bench`). Not part of the normal test run:
//! `cargo test --release -p ludix-cli --test perf_push -- --ignored --nocapture` (the `perf` workflow runs it).

use std::time::{Duration, Instant};

use ludix_cli::api::Api;
use ludix_cli::out::Out;
use ludix_cli::push::{push, PushArgs};
use ludix_core::testkit::bench::{BenchResponse, BenchServer};
use serde_json::{json, Value};

const PID: &str = "prj_perf";

struct Quiet;
impl Out for Quiet {
    fn say(&self, _: &str) {}
    fn warn(&self, _: &str) {}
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

fn latencies() -> Vec<u64> {
    std::env::var("LUDIX_PERF_LATENCIES_MS")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![20, 80, 200])
}

/// Storage: takes any PUT. The API: every blob is missing; single-PUT links per blob, and in batches when `batch`
/// (without it the batch endpoint is a 404, as on an older server).
fn servers(lat: Duration, batch: bool) -> (BenchServer, BenchServer) {
    let storage = BenchServer::start(lat, |_, req| {
        if req.method == "PUT" {
            BenchResponse::new(200, Vec::new()).header("ETag", "\"e\"")
        } else {
            BenchResponse::new(404, Vec::new())
        }
    });
    let sbase = storage.base.clone();
    let api = BenchServer::start(lat, move |_, req| {
        let p = |s: &str| format!("/v1/projects/{PID}{s}");
        let path = req.path.as_str();
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        match req.method.as_str() {
            "GET" if path == p("/channels") => BenchResponse::json(200, &json!([])),
            "GET" if path == p("/releases/rel_1") => BenchResponse::json(
                200,
                &json!({"release_id": "rel_1", "version": "1.0.0", "status": "published"}),
            ),
            "POST" if path == p("/releases") => {
                let missing: Vec<Value> = body["files"]
                    .as_array()
                    .map(|a| a.iter().map(|f| f["sha256"].clone()).collect())
                    .unwrap_or_default();
                BenchResponse::json(200, &json!({"release_id": "rel_1", "missing": missing}))
            }
            "POST" if path == p("/releases/rel_1/upload-links") && batch => {
                let links: Vec<Value> = body["blobs"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|b| {
                                let sha = b["sha256"].as_str().unwrap_or_default();
                                json!({"sha256": sha, "status": "upload", "kind": "single", "url": format!("{sbase}/s/{sha}")})
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                BenchResponse::json(200, &json!({ "links": links }))
            }
            // An older server: no batch endpoint.
            "POST" if path.ends_with("/upload-links") => {
                BenchResponse::json(404, &json!({"detail": "Not Found"}))
            }
            "POST" if path.ends_with("/upload") => {
                let sha = path
                    .trim_end_matches("/upload")
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                BenchResponse::json(
                    200,
                    &json!({"kind": "single", "url": format!("{sbase}/s/{sha}")}),
                )
            }
            "POST" => BenchResponse::json(200, &json!({})),
            _ => BenchResponse::json(404, &json!({"detail": "not found"})),
        }
    });
    (api, storage)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "timing; run with --ignored (the perf workflow)"]
async fn push_timing() {
    println!("\n| case | latency | links | seconds | API connections | API requests | storage connections | most PUTs at once |");
    println!("|---|---|---|---|---|---|---|---|");
    let small = tempfile::tempdir().unwrap();
    for i in 0..4000u64 {
        let p = small
            .path()
            .join(format!("data/d{:02}/f{i:04}.bin", i % 40));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, noise(i + 1, 1024 + (i as usize * 3761) % (15 * 1024))).unwrap();
    }
    let large = tempfile::tempdir().unwrap();
    for i in 0..2u64 {
        std::fs::write(
            large.path().join(format!("pak{i}.bin")),
            noise(1000 + i, 128 * 1024 * 1024),
        )
        .unwrap();
    }
    for (name, dir) in [("4000 small files", &small), ("2 x 128 MiB", &large)] {
        for (lat, batch) in latencies()
            .into_iter()
            .flat_map(|l| [(l, false), (l, true)])
        {
            let (api, storage) = servers(Duration::from_millis(lat), batch);
            let args = PushArgs {
                input: dir.path().into(),
                version: "1.0.0".into(),
                channel: None,
                private: false,
                part: false,
                config: None,
                notes: None,
                hash_cache: None,
            };
            let t = Instant::now();
            push(&Api::with_base(&api.base, PID, "ldx_perf"), args, &Quiet)
                .await
                .unwrap();
            println!(
                "| {name} | {lat} ms | {} | {:.2} | {} | {} | {} | {} |",
                if batch { "batch" } else { "per file" },
                t.elapsed().as_secs_f64(),
                api.connections(),
                api.requests(),
                storage.connections(),
                storage.max_in_flight()
            );
        }
    }
}

/// The time per file must not grow with the number of files in the zip.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "timing; run with --ignored (the perf workflow)"]
async fn push_zip_timing() {
    use std::io::Write;
    println!("\n| files in the zip | seconds | ms per file |\n|---|---|---|");
    for files in [5_000u64, 20_000, 40_000] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.zip");
        let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        let mut zip = zip::ZipWriter::new(file);
        for i in 0..files {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(format!("Data/d{:03}/f{i}.bin", i % 200), options)
                .unwrap();
            zip.write_all(&noise(i + 1, 1024)).unwrap();
        }
        zip.finish().unwrap();
        let (api, _storage) = servers(Duration::ZERO, true);
        let args = PushArgs {
            input: path.as_path().into(),
            version: "1.0.0".into(),
            channel: None,
            private: false,
            part: false,
            config: None,
            notes: None,
            hash_cache: None,
        };
        let t = Instant::now();
        push(&Api::with_base(&api.base, PID, "ldx_perf"), args, &Quiet)
            .await
            .unwrap();
        let s = t.elapsed().as_secs_f64();
        println!("| {files} | {s:.1} | {:.2} |", s * 1000.0 / files as f64);
    }
}
