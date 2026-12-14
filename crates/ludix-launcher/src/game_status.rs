//! The server-status and player-count widgets' data: the server publishes `p/{project}/status.json` on the CDN from
//! what the owner sets in the console (status and message) and what their game server pushes (player count). The core
//! fetches and checks it (`game_status` command), so the page needs no network access. No file (404) means the owner
//! has not set a status: the widgets hide.

use serde::{Deserialize, Serialize};

/// Largest `status.json` read.
pub const MAX_BYTES: usize = 16 * 1024;
/// Longest message kept, in chars (the server allows 200).
const MAX_MESSAGE: usize = 200;

/// What the server is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Online,
    Maintenance,
    Offline,
    /// A status this launcher does not know (a newer server's): the widgets hide.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// The players online, as last pushed by the game server. The server drops it from the file once it is stale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Players {
    pub online: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
    /// RFC 3339, when the game server pushed the count.
    pub updated_at: String,
}

/// The cleaned `status.json` handed to the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStatus {
    pub updated_at: String,
    pub status: State,
    /// One line of plain text from the owner, e.g. "Back at 18:00 UTC".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub players: Option<Players>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    version: u32,
    updated_at: String,
    status: State,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    players: Option<Players>,
}

/// Parse `status.json`. Requires `version` 1; unknown fields are ignored. `None` for a `status` this launcher does
/// not know (the widgets hide). A message is made one line of plain text (control characters dropped, at most 200
/// chars) and dropped when empty. `players.max` may be below `online` and is kept.
pub fn parse(body: &[u8]) -> Result<Option<GameStatus>, String> {
    let raw: Raw = serde_json::from_slice(body)
        .map_err(|e| format!("status.json is not the expected JSON: {e}"))?;
    if raw.version != 1 {
        return Err(format!(
            "status.json has unsupported version {}",
            raw.version
        ));
    }
    let message = raw
        .message
        .map(|m| {
            // Newlines and tabs become spaces, other control characters go, then runs of spaces become one.
            let plain: String = m
                .chars()
                .filter(|c| c.is_whitespace() || !c.is_control())
                .collect();
            plain
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(MAX_MESSAGE)
                .collect::<String>()
        })
        .filter(|m| !m.is_empty());
    if raw.status == State::Unknown {
        return Ok(None);
    }
    Ok(Some(GameStatus {
        updated_at: raw.updated_at,
        status: raw.status,
        message,
        // The contract says max ≥ 1; a 0 would read "1,204 / 0 players".
        players: raw.players.map(|p| Players {
            max: p.max.filter(|&m| m > 0),
            ..p
        }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(body: &[u8]) -> GameStatus {
        parse(body).unwrap().unwrap()
    }

    #[test]
    fn parses_the_published_file() {
        let s = ok(
            br#"{"version":1,"updatedAt":"2027-01-10T12:00:00Z","status":"maintenance",
                "message":"  Back at\n18:00 UTC \u0007","players":{"online":1204,"max":2000,"updatedAt":"2027-01-10T11:59:00Z"},
                "extra":true}"#,
        );
        assert_eq!(s.status, State::Maintenance);
        assert_eq!(s.message.as_deref(), Some("Back at 18:00 UTC"));
        assert_eq!(
            s.players,
            Some(Players {
                online: 1204,
                max: Some(2000),
                updated_at: "2027-01-10T11:59:00Z".into()
            })
        );
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["status"], "maintenance");
        assert_eq!(json["players"]["updatedAt"], "2027-01-10T11:59:00Z");
        assert!(json.get("version").is_none());
    }

    #[test]
    fn leaves_out_what_is_absent_or_empty() {
        let s = ok(br#"{"version":1,"updatedAt":"x","status":"online","message":"   "}"#);
        assert_eq!(s.message, None);
        assert_eq!(s.players, None);
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("message").is_none() && json.get("players").is_none());
    }

    #[test]
    fn keeps_a_max_below_the_count() {
        let s = ok(
            br#"{"version":1,"updatedAt":"x","status":"online","players":{"online":50,"max":10,"updatedAt":"y"}}"#,
        );
        assert_eq!(s.players.unwrap().max, Some(10));
        let zero = ok(br#"{"version":1,"updatedAt":"x","status":"online","players":{"online":5,"max":0,"updatedAt":"y"}}"#);
        assert_eq!(zero.players.unwrap().max, None);
    }

    #[test]
    fn an_unknown_status_hides() {
        assert_eq!(
            parse(br#"{"version":1,"updatedAt":"x","status":"starting","players":{"online":5,"updatedAt":"y"}}"#),
            Ok(None)
        );
    }

    #[test]
    fn rejects_other_versions_and_shapes() {
        for bad in [
            &br#"{"version":2,"updatedAt":"x","status":"online"}"#[..],
            br#"{"updatedAt":"x","status":"online"}"#,
            br#"{"version":1,"updatedAt":"x"}"#,
            br#"{"version":1,"updatedAt":"x","status":"online","players":{"online":-1,"updatedAt":"y"}}"#,
            b"<html>",
        ] {
            assert!(parse(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }
}
