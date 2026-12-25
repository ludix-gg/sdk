//! A local HTTP/1.1 server for timing tests: keep-alive connections, many at once, and a fixed delay that stands in
//! for the network's round trip (once when a connection opens, once per request). It answers with a handler, or
//! serves a folder. Counts connections and requests, and the most requests it held at once.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// One request the server got.
#[derive(Debug, Clone)]
pub struct BenchRequest {
    pub method: String,
    /// With the query.
    pub path: String,
    pub body: Vec<u8>,
}

/// An answer: status, extra headers, body.
#[derive(Debug, Clone)]
pub struct BenchResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl BenchResponse {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> BenchResponse {
        BenchResponse {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub fn json(status: u16, v: &serde_json::Value) -> BenchResponse {
        let mut r = BenchResponse::new(status, v.to_string());
        r.headers
            .push(("Content-Type".into(), "application/json".into()));
        r
    }

    pub fn header(mut self, k: &str, v: &str) -> BenchResponse {
        self.headers.push((k.into(), v.into()));
        self
    }
}

/// What the server saw.
#[derive(Debug, Default)]
pub struct BenchStats {
    pub connections: AtomicUsize,
    pub requests: AtomicUsize,
    in_flight: AtomicUsize,
    pub max_in_flight: AtomicUsize,
}

type Handler = Arc<dyn Fn(&str, &BenchRequest) -> BenchResponse + Send + Sync>;

/// A running server; it stops when dropped (its runtime thread ends with the process otherwise).
pub struct BenchServer {
    /// `http://127.0.0.1:<port>`.
    pub base: String,
    pub stats: Arc<BenchStats>,
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl BenchServer {
    /// Starts a server on its own threads (so the client's runtime doesn't share them). `handler(base, request)`.
    pub fn start(
        latency: Duration,
        handler: impl Fn(&str, &BenchRequest) -> BenchResponse + Send + Sync + 'static,
    ) -> BenchServer {
        let handler: Handler = Arc::new(handler);
        let stats = Arc::new(BenchStats::default());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let (st, b) = (stats.clone(), base.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .build()
                .expect("runtime");
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
                let accept = async {
                    loop {
                        let Ok((sock, _)) = listener.accept().await else {
                            continue;
                        };
                        let _ = sock.set_nodelay(true);
                        st.connections.fetch_add(1, Ordering::Relaxed);
                        tokio::spawn(connection(
                            sock,
                            latency,
                            handler.clone(),
                            st.clone(),
                            b.clone(),
                        ));
                    }
                };
                tokio::select! {
                    _ = accept => {}
                    _ = stopped => {}
                }
            });
        });
        BenchServer {
            base,
            stats,
            _stop: stop,
        }
    }

    /// Serves the files under `root` for GET (404 for anything else).
    pub fn serve_dir(latency: Duration, root: PathBuf) -> BenchServer {
        BenchServer::start(latency, move |_, req| {
            let path = req.path.split('?').next().unwrap_or_default();
            if req.method != "GET" || path.contains("..") {
                return BenchResponse::new(404, Vec::new());
            }
            let file = path
                .trim_start_matches('/')
                .split('/')
                .fold(root.clone(), |p, seg| p.join(seg));
            match std::fs::read(&file) {
                Ok(b) => BenchResponse::new(200, b),
                Err(_) => BenchResponse::new(404, Vec::new()),
            }
        })
    }

    pub fn connections(&self) -> usize {
        self.stats.connections.load(Ordering::Relaxed)
    }

    pub fn requests(&self) -> usize {
        self.stats.requests.load(Ordering::Relaxed)
    }

    pub fn max_in_flight(&self) -> usize {
        self.stats.max_in_flight.load(Ordering::Relaxed)
    }
}

async fn connection(
    sock: tokio::net::TcpStream,
    latency: Duration,
    handler: Handler,
    stats: Arc<BenchStats>,
    base: String,
) {
    // The connection's own round trip (TCP and TLS handshakes on a real network).
    tokio::time::sleep(latency).await;
    let (rd, mut wr) = sock.into_split();
    let mut rd = BufReader::new(rd);
    loop {
        let mut line = String::new();
        match rd.read_line(&mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        let (mut len, mut close) = (0usize, false);
        loop {
            let mut h = String::new();
            if rd.read_line(&mut h).await.unwrap_or(0) == 0 {
                return;
            }
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
                if k == "content-length" {
                    len = v.parse().unwrap_or(0);
                } else if k == "connection" && v.eq_ignore_ascii_case("close") {
                    close = true;
                }
            }
        }
        let mut body = vec![0; len];
        if rd.read_exact(&mut body).await.is_err() {
            return;
        }
        stats.requests.fetch_add(1, Ordering::Relaxed);
        let now = stats.in_flight.fetch_add(1, Ordering::Relaxed) + 1;
        stats.max_in_flight.fetch_max(now, Ordering::Relaxed);
        // The request's round trip.
        tokio::time::sleep(latency).await;
        let req = BenchRequest { method, path, body };
        let (h, b) = (handler.clone(), base.clone());
        let resp = tokio::task::spawn_blocking(move || h(&b, &req))
            .await
            .unwrap_or_else(|_| BenchResponse::new(500, Vec::new()));
        stats.in_flight.fetch_sub(1, Ordering::Relaxed);
        let mut head = format!(
            "HTTP/1.1 {} X\r\nContent-Length: {}\r\n",
            resp.status,
            resp.body.len()
        );
        for (k, v) in &resp.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        if close {
            head.push_str("Connection: close\r\n");
        }
        head.push_str("\r\n");
        if wr.write_all(head.as_bytes()).await.is_err() || wr.write_all(&resp.body).await.is_err() {
            return;
        }
        if close {
            return;
        }
    }
}
