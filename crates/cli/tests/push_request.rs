//! A push of one plain folder or zip (a Windows build) sends exactly what it always did and prints the same lines:
//! `fixtures/plain-push.txt` was recorded before `ldx` could push several builds. Older servers know only this request.

use std::io::Write;
use std::path::Path;

use ludix_cli::api::Api;
use ludix_cli::push::{push, PushArgs};

mod fake;
use fake::*;

const FILES: &[(&str, &str)] = &[
    ("Game.exe", "MZ the game"),
    ("Data/Level 1.pak", "level one"),
    ("Data/copy.pak", "level one"),
    ("Data/é.txt", "accent"),
    ("run.sh", "#!/bin/sh\n"),
    ("settings.ini", "volume=1"),
    ("empty", ""),
    (".DS_Store", "finder"),
    ("__MACOSX/x", "zip leftovers"),
    ("debug/log.txt", "ignored"),
    (".env", "SECRET=1"),
    (
        "ludix.toml",
        "ignore = [\"debug/\"]\npreserve = [\"Settings.ini\"]\nremove = [\"old.dll\"]\n",
    ),
];

/// Every request but the timed progress reports, then every line. Uploads run side by side, so those are sorted.
async fn record(name: &str, input: &Path, channel: Option<&str>, notes: Option<&Path>) -> String {
    let (base, seen) = push_server(|_, _| (200, String::new()));
    let out = Captured::default();
    let args = PushArgs {
        input: input.into(),
        version: "1.0.0".into(),
        channel: channel.map(str::to_string),
        private: false,
        part: false,
        config: None,
        notes: notes.map(Path::to_path_buf),
        hash_cache: None,
    };
    let result = push(&Api::with_base(&base, PID, "ldx_test"), args, &out).await;
    let mut requests: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|r| !r.path.ends_with("/progress"))
        .map(|r| {
            let body = match r.path.ends_with("/upload-links") {
                true => "(a batch, in any order)".into(), // the fake server answers 404 and is asked for each blob
                false => String::from_utf8_lossy(&r.raw).into_owned(),
            };
            format!("{} {} {body}", r.method, r.path).trim_end().into()
        })
        .collect();
    requests.dedup();
    let uploads = |r: &String| {
        r.contains("/storage/") || r.contains("/blobs/") || r.contains("/upload-links")
    };
    let (first, last) = (
        requests.iter().position(uploads).unwrap(),
        requests.iter().rposition(uploads).unwrap(),
    );
    requests[first..=last].sort();
    requests.dedup();
    let mut lines = out.out.lock().unwrap().clone();
    lines.sort_by_key(|l| {
        if l.starts_with("uploaded ") {
            l.clone()
        } else {
            String::new()
        }
    });
    lines.extend(out.warned.lock().unwrap().iter().map(|l| format!("! {l}")));
    let end = match result {
        Ok(()) => "ok".into(),
        Err(e) => format!("{e:#}"),
    };
    format!(
        "== {name}\n{}\n-- prints\n{}\n-- {end}\n",
        requests.join("\n"),
        lines.join("\n")
    )
}

#[tokio::test]
async fn a_plain_push_is_what_it_always_was() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let zip_path = dir.path().join("game.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (path, content) in FILES {
        let file = game.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
        zip.start_file(format!("My Game/{path}"), options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "# New\n").unwrap();

    let got = record("a folder", &game, None, None).await
        + &record(
            "a zip with notes, to a channel",
            &zip_path,
            Some("live"),
            Some(&notes),
        )
        .await;
    let want = include_str!("fixtures/plain-push.txt").replace("\r\n", "\n");
    assert_eq!(got, want, "got:\n{got}");
}
