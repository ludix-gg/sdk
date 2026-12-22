//! Served channel values: what `{channel.<key>}` in a game's fixed args becomes at Play (the game's `launchVars`
//! declare the keys and their defaults; `settings::channel_values` checks each value and falls back).
//!
//! - Public channels (the default one, and unlocked ones the studio made public): the server's
//!   `{cdn}/p/{project}/launch-values.json`, `{"channels": {"<name>": {"<key>": "<value>"}}}`, fetched at Play
//!   within [`PLAY_TIMEOUT`] and cached in [`FILE`] next to `prefs.json`. A 404 means the game has no values (the
//!   cache is emptied); unreachable or unreadable keeps the cached file.
//! - Private channels: the `launchValues` of the channel in the last known `/access` (or `/redeem`) answer, kept
//!   with the access and deleted with it (`channels.rs`). Never on the CDN.
//! - Nothing known: the defaults.

use crate::fetch::{self, FetchError};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use url::Url;

/// The cache file, next to `prefs.json`.
pub const FILE: &str = "launch-values.json";
/// Largest values file read.
pub const MAX_BYTES: usize = 256 * 1024;
/// How long Play waits for the values file before using the cached one.
pub const PLAY_TIMEOUT: Duration = Duration::from_secs(2);

/// Channel name → its served values (key → value, unchecked).
pub type Channels = BTreeMap<String, Map<String, Value>>;

/// Project → its last values file.
type Cache = BTreeMap<String, Channels>;

/// Held across the cache's read-modify-write.
static CACHE_LOCK: Mutex<()> = Mutex::new(());

/// Parse a values file. A channel whose entry is not an object is left out.
pub fn parse_file(body: &[u8]) -> Result<Channels, String> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| format!("the channel values file is not JSON: {e}"))?;
    let channels = v
        .get("channels")
        .and_then(Value::as_object)
        .ok_or("the channel values file has no channels object")?;
    Ok(channels
        .iter()
        .filter_map(|(name, vals)| Some((name.clone(), vals.as_object()?.clone())))
        .collect())
}

fn load(path: &Path) -> Cache {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The cached values of `project`'s `channel`.
pub fn cached(path: &Path, project: &str, channel: &str) -> Option<Map<String, Value>> {
    let _g = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load(path).remove(project)?.remove(channel)
}

/// Remember `project`'s values file (empty: it has none).
pub fn store(path: &Path, project: &str, channels: Channels) -> std::io::Result<()> {
    let _g = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = load(path);
    if channels.is_empty() {
        cache.remove(project);
    } else {
        cache.insert(project.to_string(), channels);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let bytes = serde_json::to_vec(&cache).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// A public channel's values: fetched from `url` (and cached at `path`), else the cached ones. `log` gets what went
/// wrong.
pub async fn public_values(
    url: &Url,
    path: &Path,
    project: &str,
    channel: &str,
    log: impl Fn(&str),
) -> Option<Map<String, Value>> {
    match fetch::get_capped_within(url, MAX_BYTES, "channel values", PLAY_TIMEOUT).await {
        Ok(body) => match parse_file(&body) {
            Ok(mut channels) => {
                let mine = channels.get(channel).cloned();
                channels.retain(|_, v| !v.is_empty());
                if let Err(e) = store(path, project, channels) {
                    log(&format!("saving the channel values: {e}"));
                }
                return mine;
            }
            Err(e) => log(&format!("{e}; using the last known values")),
        },
        Err(FetchError::NotFound) => {
            if let Err(e) = store(path, project, Channels::new()) {
                log(&format!("saving the channel values: {e}"));
            }
            return None;
        }
        Err(FetchError::Network(e)) => log(&format!("{e}; using the last known values")),
    }
    cached(path, project, channel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn parses_channels_and_skips_bad_entries() {
        let body =
            json!({"channels": {"live": {"server": "a"}, "beta": "nope", "rc": {}}}).to_string();
        let got = parse_file(body.as_bytes()).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got["live"]["server"], "a");
        assert!(got["rc"].is_empty());
        assert!(parse_file(b"[]").is_err());
        assert!(parse_file(b"{\"channels\": 5}").is_err());
        assert!(parse_file(b"not json").is_err());
    }

    #[test]
    fn cache_keeps_each_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(FILE);
        assert_eq!(cached(&path, "p1", "live"), None);
        let one: Channels = parse_file(br#"{"channels":{"live":{"server":"a"}}}"#).unwrap();
        store(&path, "p1", one).unwrap();
        store(
            &path,
            "p2",
            parse_file(br#"{"channels":{"live":{"server":"b"}}}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(cached(&path, "p1", "live").unwrap()["server"], "a");
        assert_eq!(cached(&path, "p2", "live").unwrap()["server"], "b");
        assert_eq!(cached(&path, "p1", "beta"), None);
        store(&path, "p1", Channels::new()).unwrap();
        assert_eq!(cached(&path, "p1", "live"), None);
        assert!(cached(&path, "p2", "live").is_some());
        // A damaged cache reads as empty and is replaced on the next store.
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(cached(&path, "p2", "live"), None);
    }

    /// Serve `response` to each of `n` connections; returns the URL.
    fn serve(response: Vec<u8>, n: usize) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/f.json", listener.local_addr().unwrap())).unwrap();
        std::thread::spawn(move || {
            for _ in 0..n {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let _ = s.write_all(&response);
            }
        });
        url
    }

    fn http(status: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn fetch(url: &Url, path: &Path, channel: &str) -> Option<Map<String, Value>> {
        tauri::async_runtime::block_on(public_values(url, path, "p1", channel, |_| {}))
    }

    #[test]
    fn fetched_values_are_cached_and_used_offline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let ok = serve(
            http(
                "200 OK",
                r#"{"channels":{"live":{"server":"live.example.com"},"beta":{"server":"b"}}}"#,
            ),
            1,
        );
        assert_eq!(
            fetch(&ok, &path, "live").unwrap()["server"],
            "live.example.com"
        );
        // Unreachable: the cached file.
        let down = Url::parse("http://127.0.0.1:9/f.json").unwrap();
        assert_eq!(fetch(&down, &path, "beta").unwrap()["server"], "b");
        // Unreadable: the cached file too.
        let bad = serve(http("200 OK", "oops"), 1);
        assert_eq!(
            fetch(&bad, &path, "live").unwrap()["server"],
            "live.example.com"
        );
        // A channel missing from the file has no values.
        let ok = serve(http("200 OK", r#"{"channels":{"live":{"server":"x"}}}"#), 1);
        assert_eq!(fetch(&ok, &path, "beta"), None);
        assert_eq!(cached(&path, "p1", "beta"), None);
        // 404: the game has no values any more; the cache forgets them.
        let gone = serve(http("404 Not Found", ""), 1);
        assert_eq!(fetch(&gone, &path, "live"), None);
        assert_eq!(fetch(&down, &path, "live"), None);
    }
}
