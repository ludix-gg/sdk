use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ludix_core::fetch::{DirFetcher, Fetcher, HttpFetcher};
use ludix_core::CoreError;
use reqwest::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Minimal HTTP/1.1 server: `/cdn/p/ok` -> 200, `/cdn/p/flaky` -> 500 twice then 200,
/// anything else -> 404. Returns the base URL and a request counter for `flaky`.
async fn serve() -> (Url, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let flaky = Arc::new(AtomicUsize::new(0));
    let counter = flaky.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let counter = counter.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let (status, body) = match path.as_str() {
                    "/cdn/p/ok" => ("200 OK", "hello"),
                    "/cdn/p/flaky" if counter.fetch_add(1, Ordering::SeqCst) < 2 => {
                        ("500 Internal Server Error", "")
                    }
                    "/cdn/p/flaky" => ("200 OK", "finally"),
                    _ => ("404 Not Found", ""),
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    (Url::parse(&format!("http://{addr}/cdn")).unwrap(), flaky)
}

#[tokio::test]
async fn http_fetcher_get_404_and_retry() {
    let (base, flaky) = serve().await;
    let f = HttpFetcher::new(base);
    assert_eq!(&f.get("p/ok").await.unwrap()[..], b"hello");
    assert!(matches!(f.get("p/missing").await, Err(CoreError::NotFound(p)) if p == "p/missing"));
    assert_eq!(&f.get("p/flaky").await.unwrap()[..], b"finally");
    assert_eq!(flaky.load(Ordering::SeqCst), 3);
    assert!(matches!(f.get("../etc").await, Err(CoreError::Invalid(_))));
}

#[tokio::test]
async fn dir_fetcher_reads_and_maps_missing() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("p/x")).unwrap();
    std::fs::write(d.path().join("p/x/a.json"), b"{}").unwrap();
    let f = DirFetcher::new(d.path().to_path_buf());
    assert_eq!(&f.get("p/x/a.json").await.unwrap()[..], b"{}");
    assert!(matches!(
        f.get("p/x/b.json").await,
        Err(CoreError::NotFound(_))
    ));
    assert!(matches!(f.get("p/../a").await, Err(CoreError::Invalid(_))));
}
