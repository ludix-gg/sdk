//! No test may reach a real server: every one that starts `ldx` does it through `ldx/mod.rs`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod ldx;
use ldx::ldx;

/// The ways to find or run the binary, in pieces so that this file doesn't name one.
const STARTS: [&str; 4] = [
    concat!("cargo", "_bin"),
    concat!("CARGO", "_BIN_EXE"),
    concat!("Command::", "main_binary"),
    concat!("\"run\", \"", "-p\""),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

fn starts_ldx(source: &str) -> bool {
    STARTS.iter().any(|s| source.contains(s))
}

#[test]
fn tests_start_ldx_only_through_the_helper() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let helper = root.join("tests").join("ldx").join("mod.rs");
    let mut files = Vec::new();
    rust_files(&root.join("tests"), &mut files);
    rust_files(&root.join("src"), &mut files);
    let starting: Vec<_> = (files.into_iter())
        .filter(|f| starts_ldx(&std::fs::read_to_string(f).unwrap()))
        .collect();
    assert_eq!(
        starting,
        [helper],
        "start ldx with `mod ldx; use ldx::ldx;` (tests/ldx/mod.rs), so that a test can't reach a real server"
    );
}

#[test]
fn there_is_no_login() {
    let out = ldx().args(["releases", "list"]).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("not logged in"),
        "{err}"
    );
}

/// `ldx` follows the proxy settings the helper gives it. Here they lead to this test instead of a closed port.
#[test]
fn a_request_to_a_real_server_goes_nowhere() {
    if !ludix_cli::endpoints::API_URL.starts_with("https://") {
        return; // built for a server on this computer
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = s.unwrap();
            let mut line = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let _ = tx.send(line);
            let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let run = |proxy: Option<&str>| {
        let mut c = ldx();
        if let Some(p) = proxy {
            c.env("HTTPS_PROXY", p).env("https_proxy", p);
        }
        c.env("LUDIX_PROJECT", "prj_test")
            .env("LUDIX_TOKEN", "ldx_not_a_real_token")
            .args(["releases", "list"])
            .timeout(Duration::from_secs(60));
        assert!(!c.output().unwrap().status.success());
    };
    run(Some(&proxy));
    let host = ludix_cli::endpoints::API_URL.trim_start_matches("https://");
    let line = rx.try_recv().expect("the request came here");
    assert!(line.starts_with(&format!("CONNECT {host}")), "{line}");
    // As the helper sets it: refused by this computer.
    run(None);
}
