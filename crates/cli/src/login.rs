//! `ldx login` in the browser: a PKCE pair, the loopback callback server and the device-flow poll.
//!
//! The verifier never leaves this process except in the final exchange with the API. The console only ever sees
//! the challenge; for the loopback flow it sends a one-time code back to `http://127.0.0.1:<port>/callback`.

use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use url::form_urlencoded;

use crate::api::{exchange_code, poll_device};
use crate::config::Granted;

/// How long `ldx login` waits for the browser or the console.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Device-flow poll interval.
pub const POLL_INTERVAL: Duration = Duration::from_secs(5);

pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

fn random_b64(n: usize) -> String {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).expect("OS random number generator");
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 32 random bytes as the verifier; the challenge is `base64url(sha256(verifier))`.
pub fn pkce() -> Pkce {
    let verifier = random_b64(32);
    let challenge = challenge_of(&verifier);
    Pkce {
        verifier,
        challenge,
    }
}

pub fn random_state() -> String {
    random_b64(32)
}

/// This computer's name, shown in the console and in the token name (`ldx on <host>`).
pub fn host() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

fn query(pairs: &[(&str, &str)]) -> String {
    let mut q = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        q.append_pair(k, v);
    }
    q.finish()
}

pub fn authorize_url(console: &str, port: u16, state: &str, challenge: &str, host: &str) -> String {
    format!(
        "{}/cli/authorize?{}",
        console.trim_end_matches('/'),
        query(&[
            ("port", &port.to_string()),
            ("state", state),
            ("challenge", challenge),
            ("host", host),
        ])
    )
}

pub fn device_url(console: &str, challenge: &str, host: &str) -> String {
    format!(
        "{}/cli/device?{}",
        console.trim_end_matches('/'),
        query(&[("challenge", challenge), ("host", host)])
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    Denied,
    WrongState,
    NotCallback,
}

/// Classifies the request line of a request to the loopback server.
pub fn parse_callback(request_line: &str, state: &str) -> Callback {
    let mut parts = request_line.split_whitespace();
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return Callback::NotCallback;
    };
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return Callback::NotCallback;
    }
    let (mut code, mut got_state, mut error) = (None, None, None);
    for (k, v) in form_urlencoded::parse(q.as_bytes()) {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => got_state = Some(v.into_owned()),
            "error" => error = Some(v.into_owned()),
            _ => {}
        }
    }
    if got_state.as_deref() != Some(state) {
        return Callback::WrongState;
    }
    match (code, error) {
        (_, Some(_)) => Callback::Denied,
        (Some(c), None) if !c.is_empty() => Callback::Code(c),
        _ => Callback::NotCallback,
    }
}

const PAGE_STYLE: &str =
    "font-family:system-ui,sans-serif;max-width:32rem;margin:15vh auto;padding:0 1rem;\
color-scheme:light dark;line-height:1.5";

fn page(status: &str, title: &str, body: &str) -> Vec<u8> {
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>{title}</title></head><body style=\"{PAGE_STYLE}\"><h1>{title}</h1><p>{body}</p></body></html>"
    );
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{html}",
        html.len()
    )
    .into_bytes()
}

/// Reads the request head (bounded in size and time) and returns its first line.
async fn request_line(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let read = async {
        let mut chunk = [0u8; 1024];
        while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(())
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .ok()??;
    let text = String::from_utf8_lossy(&buf);
    text.lines().next().map(str::to_string)
}

/// Serves `127.0.0.1` until the browser comes back with this run's `state`. Other requests (a favicon, a
/// scanner, a stale tab from another run) get an answer and do not end the wait.
pub async fn wait_for_callback(
    listener: TcpListener,
    state: &str,
    timeout: Duration,
) -> Result<String> {
    let deadline = Instant::now() + timeout;
    loop {
        let (mut stream, _) = tokio::time::timeout_at(deadline, listener.accept())
            .await
            .map_err(|_| anyhow!("login timed out; run ldx login again"))?
            .context("waiting for the browser")?;
        let Some(line) = request_line(&mut stream).await else {
            continue;
        };
        let outcome = parse_callback(&line, state);
        let reply = match &outcome {
            Callback::Code(_) => page("200 OK", "ldx is logged in", "You can close this tab."),
            Callback::Denied => page("200 OK", "Login cancelled", "You can close this tab."),
            Callback::WrongState => page(
                "400 Bad Request",
                "Wrong login",
                "This login link is from another ldx run. Use the newest one.",
            ),
            Callback::NotCallback => page("404 Not Found", "Not found", "Nothing here."),
        };
        let _ = stream.write_all(&reply).await;
        let _ = stream.shutdown().await;
        match outcome {
            Callback::Code(code) => return Ok(code),
            Callback::Denied => bail!("login cancelled in the browser"),
            _ => {}
        }
    }
}

/// `ldx login`: open the console, wait for the callback on 127.0.0.1, exchange the code.
pub async fn browser_login(console: &str, host: &str) -> Result<Vec<Granted>> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .context("cannot listen on 127.0.0.1 for the login callback (try --use-device-code)")?;
    let port = listener.local_addr()?.port();
    let Pkce {
        verifier,
        challenge,
    } = pkce();
    let state = random_state();
    let url = authorize_url(console, port, &state, &challenge, host);
    println!("Opening the Ludix console in your browser to authorize ldx on {host}.");
    println!("If it does not open, visit:\n\n  {url}\n");
    if webbrowser::open(&url).is_err() {
        println!("(Could not open a browser. On a machine without one, use ldx login --use-device-code.)");
    }
    let code = wait_for_callback(listener, &state, LOGIN_TIMEOUT).await?;
    exchange_code(&code, &verifier).await
}

/// `ldx login --use-device-code`: print a link to open anywhere, then poll until someone answers.
pub async fn device_login(console: &str, host: &str) -> Result<Vec<Granted>> {
    let Pkce {
        verifier,
        challenge,
    } = pkce();
    let url = device_url(console, &challenge, host);
    println!("Open this link in a browser to authorize ldx on {host}:\n\n  {url}\n");
    println!("Waiting for approval…");
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    loop {
        if let Some(granted) = poll_device(&verifier).await? {
            return Ok(granted);
        }
        if Instant::now() + POLL_INTERVAL > deadline {
            bail!("login timed out; run ldx login again");
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "s7AtE-xyz_0123456789abcdef";

    #[test]
    fn pkce_challenge_matches_sha256() {
        let p = pkce();
        assert_eq!(p.verifier.len(), 43);
        assert_eq!(p.challenge.len(), 43);
        assert_eq!(p.challenge, challenge_of(&p.verifier));
        // RFC 7636 appendix B
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_ne!(pkce().verifier, p.verifier);
    }

    #[test]
    fn urls_encode_host() {
        let u = authorize_url("https://console.ludix.gg/", 5123, "st", "ch", "my box&x=1");
        assert_eq!(
            u,
            "https://console.ludix.gg/cli/authorize?port=5123&state=st&challenge=ch&host=my+box%26x%3D1"
        );
        assert_eq!(
            device_url("http://localhost:5180", "ch", "a/b"),
            "http://localhost:5180/cli/device?challenge=ch&host=a%2Fb"
        );
    }

    #[test]
    fn parse_callback_cases() {
        let line = |q: &str| format!("GET /callback?{q} HTTP/1.1");
        assert_eq!(
            parse_callback(&line(&format!("code=abc&state={STATE}")), STATE),
            Callback::Code("abc".into())
        );
        assert_eq!(
            parse_callback(&line(&format!("error=denied&state={STATE}")), STATE),
            Callback::Denied
        );
        assert_eq!(
            parse_callback(&line("code=abc&state=other"), STATE),
            Callback::WrongState
        );
        assert_eq!(
            parse_callback(&line("code=abc"), STATE),
            Callback::WrongState
        );
        assert_eq!(
            parse_callback(&line(&format!("state={STATE}")), STATE),
            Callback::NotCallback
        );
        assert_eq!(
            parse_callback("GET /favicon.ico HTTP/1.1", STATE),
            Callback::NotCallback
        );
        assert_eq!(
            parse_callback(
                &format!("POST /callback?code=a&state={STATE} HTTP/1.1"),
                STATE
            ),
            Callback::NotCallback
        );
        assert_eq!(parse_callback("", STATE), Callback::NotCallback);
    }

    async fn get(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn callback_ignores_strays_and_wrong_state() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let wait = tokio::spawn(async move {
            wait_for_callback(listener, STATE, Duration::from_secs(10)).await
        });
        assert!(get(port, "/favicon.ico").await.starts_with("HTTP/1.1 404"));
        assert!(get(port, "/callback?code=x&state=nope")
            .await
            .starts_with("HTTP/1.1 400"));
        // a connection that sends nothing and closes does not end the wait either
        drop(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
        let ok = get(port, &format!("/callback?code=the-code&state={STATE}")).await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("You can close this tab."));
        assert_eq!(wait.await.unwrap().unwrap(), "the-code");
    }

    #[tokio::test]
    async fn callback_denied_and_timeout() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let wait = tokio::spawn(async move {
            wait_for_callback(listener, STATE, Duration::from_secs(10)).await
        });
        get(port, &format!("/callback?error=denied&state={STATE}")).await;
        let err = wait.await.unwrap().unwrap_err().to_string();
        assert!(err.contains("cancelled"), "{err}");

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let err = wait_for_callback(listener, STATE, Duration::from_millis(200))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("timed out"), "{err}");
    }
}
