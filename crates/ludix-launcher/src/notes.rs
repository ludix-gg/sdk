//! Release notes of a game's channel: the server publishes `p/{project}/notes/{channel}.json` on
//! the CDN (the last 20 releases with notes that have been live on the channel, newest first), the
//! core fetches it for the page (`release_notes`) and remembers, per channel, the last release whose
//! notes the player was shown (`unseen_release_notes`, `mark_release_notes_seen`). Pure parsing and
//! the seen store here; the commands are in `commands.rs`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Largest notes file read: 20 entries of up to 20,000 characters, with room to spare.
pub const NOTES_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Most entries kept.
pub const MAX_ENTRIES: usize = 20;
/// The seen store, next to `prefs.json` in the app-data folder.
pub const SEEN_FILE: &str = "release-notes-seen.json";

/// The channel's notes handed to the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNotes {
    pub updated_at: String,
    pub channel: String,
    pub releases: Vec<ReleaseNote>,
}

/// One release's notes (Markdown, rendered and made safe by the page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNote {
    pub release_id: String,
    pub version: String,
    pub published_at: String,
    pub markdown: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    version: u64,
    updated_at: String,
    #[serde(default)]
    channel: String,
    #[serde(default)]
    releases: Vec<serde_json::Value>,
}

fn text(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_string)
}

/// Parse a notes file. Requires `version` 1. An entry without a string `releaseId`, `version` or
/// `markdown`, or with blank Markdown, is skipped; at most [`MAX_ENTRIES`] are kept.
pub fn parse_notes(body: &[u8]) -> Result<ReleaseNotes, String> {
    let raw: Raw = serde_json::from_slice(body)
        .map_err(|e| format!("the release notes file is not the expected JSON: {e}"))?;
    if raw.version != 1 {
        return Err(format!(
            "the release notes file has unsupported version {}",
            raw.version
        ));
    }
    let releases = raw
        .releases
        .iter()
        .filter_map(|e| {
            let markdown = text(e, "markdown").filter(|m| !m.trim().is_empty())?;
            Some(ReleaseNote {
                release_id: text(e, "releaseId").filter(|s| !s.is_empty())?,
                version: text(e, "version").filter(|s| !s.is_empty())?,
                published_at: text(e, "publishedAt").unwrap_or_default(),
                markdown,
            })
        })
        .take(MAX_ENTRIES)
        .collect();
    Ok(ReleaseNotes {
        updated_at: raw.updated_at,
        channel: raw.channel,
        releases,
    })
}

/// A release id as the page may pass it: 1-64 characters of `[A-Za-z0-9_-]`.
pub fn valid_release_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Key of a channel in the seen store.
pub fn seen_key(project: &str, channel: &str) -> String {
    format!("{project}/{channel}")
}

/// `{"<project>/<channel>": "<releaseId>"}`. A missing, unreadable or invalid file is empty.
pub fn load_seen(path: &Path) -> BTreeMap<String, String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(&b).ok())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| {
                    Some((k, v.as_str().filter(|s| valid_release_id(s))?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Record `release_id` as seen for `key`, replacing the file atomically.
pub fn save_seen(path: &Path, key: &str, release_id: &str) -> std::io::Result<()> {
    let mut seen = load_seen(path);
    seen.insert(key.to_string(), release_id.to_string());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(&seen).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

/// What `unseen_release_notes` does, from the last seen and the installed release of a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Nothing installed, or the installed release was already seen: no notice.
    Nothing,
    /// Nothing seen yet (a fresh install, or a launcher from before release notes): record the
    /// installed release silently, no notice.
    Record(String),
    /// The player updated since: show the installed release's notes, if it has any.
    Fetch(String),
}

pub fn decide(seen: Option<&str>, installed: Option<&str>) -> Decision {
    match (seen, installed) {
        (_, None) => Decision::Nothing,
        (None, Some(i)) => Decision::Record(i.to_string()),
        (Some(s), Some(i)) if s == i => Decision::Nothing,
        (Some(_), Some(i)) => Decision::Fetch(i.to_string()),
    }
}

/// The entry for `installed`, if the notes have one. `None` leaves the seen store untouched, so
/// notes added to that release later still show.
pub fn unseen(notes: ReleaseNotes, installed: &str) -> Option<ReleaseNote> {
    notes
        .releases
        .into_iter()
        .find(|e| e.release_id == installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(id: &str, v: &str, md: &str) -> serde_json::Value {
        json!({"releaseId": id, "version": v, "publishedAt": "2026-12-02T18:00:00Z", "markdown": md})
    }

    #[test]
    fn parses_and_skips_incomplete_entries() {
        let body = json!({"version": 1, "updatedAt": "u", "channel": "live", "releases": [
            entry("rel_2", "2.0", "## שלום"),
            {"releaseId": "rel_x", "version": "x"},
            {"releaseId": 5, "version": "x", "markdown": "m"},
            entry("rel_b", "b", "   "),
            "nope",
            entry("rel_1", "1.0", "one"),
        ]});
        let n = parse_notes(body.to_string().as_bytes()).unwrap();
        assert_eq!(n.channel, "live");
        assert_eq!(n.updated_at, "u");
        let ids: Vec<_> = n.releases.iter().map(|e| e.release_id.as_str()).collect();
        assert_eq!(ids, ["rel_2", "rel_1"]);
        assert_eq!(n.releases[0].markdown, "## שלום");
        assert_eq!(
            serde_json::to_value(&n.releases[0]).unwrap(),
            json!({"releaseId": "rel_2", "version": "2.0", "publishedAt": "2026-12-02T18:00:00Z", "markdown": "## שלום"})
        );
    }

    #[test]
    fn keeps_at_most_twenty() {
        let many: Vec<_> = (0..25)
            .map(|i| entry(&format!("rel_{i}"), "v", "m"))
            .collect();
        let body = json!({"version": 1, "updatedAt": "u", "releases": many});
        let n = parse_notes(body.to_string().as_bytes()).unwrap();
        assert_eq!(n.releases.len(), MAX_ENTRIES);
        assert_eq!(n.releases[19].release_id, "rel_19");
    }

    #[test]
    fn rejects_other_versions_and_shapes() {
        assert!(parse_notes(br#"{"version":2,"updatedAt":"x","releases":[]}"#).is_err());
        assert!(parse_notes(br#"{"updatedAt":"x","releases":[]}"#).is_err());
        assert!(parse_notes(br#"{"version":1,"releases":[]}"#).is_err());
        assert!(parse_notes(b"<html>").is_err());
    }

    #[test]
    fn decisions() {
        assert_eq!(decide(None, None), Decision::Nothing);
        assert_eq!(decide(Some("rel_1"), None), Decision::Nothing);
        assert_eq!(
            decide(None, Some("rel_1")),
            Decision::Record("rel_1".into())
        );
        assert_eq!(decide(Some("rel_1"), Some("rel_1")), Decision::Nothing);
        assert_eq!(
            decide(Some("rel_1"), Some("rel_2")),
            Decision::Fetch("rel_2".into())
        );
    }

    #[test]
    fn installed_without_notes_is_not_recorded() {
        let body =
            json!({"version": 1, "updatedAt": "u", "releases": [entry("rel_1", "1.0", "one")]});
        let n = parse_notes(body.to_string().as_bytes()).unwrap();
        assert!(unseen(n.clone(), "rel_2").is_none());
        assert_eq!(unseen(n, "rel_1").unwrap().version, "1.0");
    }

    #[test]
    fn seen_store_round_trip_and_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(SEEN_FILE);
        assert!(load_seen(&path).is_empty());
        save_seen(&path, &seen_key("prj_a", "live"), "rel_1").unwrap();
        save_seen(&path, &seen_key("prj_a", "beta"), "rel_2").unwrap();
        save_seen(&path, &seen_key("prj_a", "live"), "rel_3").unwrap();
        let seen = load_seen(&path);
        assert_eq!(seen.get("prj_a/live").map(String::as_str), Some("rel_3"));
        assert_eq!(seen.get("prj_a/beta").map(String::as_str), Some("rel_2"));
        std::fs::write(&path, b"{not json").unwrap();
        assert!(load_seen(&path).is_empty());
        std::fs::write(&path, br#"{"a/b": 5, "c/d": "bad id!", "e/f": "rel_ok"}"#).unwrap();
        assert_eq!(
            load_seen(&path).into_iter().collect::<Vec<_>>(),
            [("e/f".to_string(), "rel_ok".to_string())]
        );
    }

    #[test]
    fn release_ids() {
        assert!(valid_release_id("rel_AbC-1"));
        assert!(valid_release_id(&"a".repeat(64)));
        assert!(!valid_release_id(&"a".repeat(65)));
        assert!(!valid_release_id(""));
        assert!(!valid_release_id("rel/1"));
        assert!(!valid_release_id("rel 1"));
    }
}
