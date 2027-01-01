//! Errors that cross the IPC boundary as `{ "kind": "...", "message": "..." }`.

use ludix_core::system::{family, Family};
use ludix_core::CoreError;
use serde::Serialize;
use std::fmt;

/// Stable error categories the JS SDK switches on. Never rename a variant's string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ErrorKind {
    NotConfigured,
    GameRunning,
    Busy,
    Cancelled,
    Network,
    BadSignature,
    /// A downloaded file's content isn't what the release lists (a damaged download, not a key problem); trying again
    /// can work. The message is player-facing.
    Damaged,
    FileLocked,
    DiskFull,
    Io,
    Invalid,
    /// The server no longer lets this computer get the channel (the invite was revoked or has
    /// ended, or the computer was removed): a `/play/v1` 401. The message is player-facing.
    AccessEnded,
    /// What was asked for isn't on the server: the game or channel has no release there now (never published, or taken
    /// away). The message is player-facing.
    Unavailable,
}

/// The player-facing text for a failure on our side (spec §6).
pub const OUR_FAULT: &str = "Something went wrong on our side. Try again.";

/// The player-facing text for a damaged download; the hashes go to the launcher log.
pub const DAMAGED: &str = "A downloaded file was damaged. Try again.";

/// The player-facing text for something that isn't on the server; its address goes to the launcher log.
pub const UNAVAILABLE: &str = "This game isn't available right now. Try again later.";

/// The player-facing text for a server that can't be reached or doesn't answer properly; the detail goes to the launcher
/// log.
pub const UNREACHABLE: &str = "Couldn't reach the update server.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Error {
        Error {
            kind,
            message: message.into(),
        }
    }
    pub fn not_configured(game_id: &str) -> Error {
        Error::new(
            ErrorKind::NotConfigured,
            format!("no game configured with id {game_id:?}"),
        )
    }
    pub fn invalid(message: impl Into<String>) -> Error {
        Error::new(ErrorKind::Invalid, message)
    }

    /// `e` from an operation on `channel` (`None`: the default channel). A refused credential
    /// (`AccessEnded`) names the channel: "Your Beta access has ended." (spec §8.6, with the
    /// channel name capitalised: the plugin doesn't know display labels).
    pub fn in_channel(e: CoreError, channel: Option<&str>) -> Error {
        match (&e, channel.and_then(capitalised)) {
            (CoreError::AccessDenied(_), Some(name)) => Error::new(
                ErrorKind::AccessEnded,
                format!("Your {name} access has ended."),
            ),
            _ => e.into(),
        }
    }
}

/// `name` with its first letter in upper case; `None` when blank.
fn capitalised(name: &str) -> Option<String> {
    let mut chars = name.trim().chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for Error {}

impl From<CoreError> for Error {
    fn from(e: CoreError) -> Error {
        let kind = match &e {
            // Player-facing too: a folder the player can change.
            CoreError::WrongSystem { installed, .. } => {
                let title = family(installed).map_or("other", Family::title);
                return Error::new(
                    ErrorKind::Invalid,
                    format!(
                        "This folder holds the {title} version of the game. Choose another folder."
                    ),
                );
            }
            // Player-facing texts: never the code or the server's status line.
            CoreError::AccessDenied(_) => return Error::new(ErrorKind::AccessEnded, OUR_FAULT),
            CoreError::Play { message, .. } => {
                // A refusal of a `/play/v1` request (`not_in_channel`, `rate_limited`, ...): the
                // server's plain-text message (ruling R7); trying again later can work.
                let m = message.trim();
                let m = if m.is_empty() { OUR_FAULT } else { m };
                return Error::new(ErrorKind::Network, m);
            }
            CoreError::Cancelled => ErrorKind::Cancelled,
            CoreError::Busy(_) => ErrorKind::Busy,
            CoreError::DiskFull(_) => ErrorKind::DiskFull,
            CoreError::HashMismatch { .. } => {
                crate::diag::log("update", &format!("damaged download: {e}"));
                return Error::new(ErrorKind::Damaged, DAMAGED);
            }
            CoreError::NotFound(_) => {
                crate::diag::log("update", &e.to_string());
                return Error::new(ErrorKind::Unavailable, UNAVAILABLE);
            }
            CoreError::Http(_) => {
                crate::diag::log("update", &e.to_string());
                return Error::new(ErrorKind::Network, UNREACHABLE);
            }
            CoreError::BadSignature => ErrorKind::BadSignature,
            CoreError::FileLocked(_) => ErrorKind::FileLocked,
            CoreError::Io(_) => ErrorKind::Io,
            CoreError::Invalid(_)
            | CoreError::InvalidPath(_)
            | CoreError::Json(_)
            | CoreError::UnsupportedSchema(_)
            | CoreError::NoBuild(_) => ErrorKind::Invalid,
        };
        Error::new(kind, e.to_string())
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::new(ErrorKind::Io, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_as_kind_and_message() {
        let v = serde_json::to_value(Error::new(ErrorKind::Busy, "x")).unwrap();
        assert_eq!(v, serde_json::json!({"kind": "Busy", "message": "x"}));
    }

    #[test]
    fn all_kind_strings() {
        use ErrorKind::*;
        let all = [
            NotConfigured,
            GameRunning,
            Busy,
            Cancelled,
            Network,
            BadSignature,
            Damaged,
            FileLocked,
            DiskFull,
            Io,
            Invalid,
            AccessEnded,
            Unavailable,
        ];
        let got: Vec<String> = all
            .iter()
            .map(|k| {
                serde_json::to_value(k)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(
            got,
            [
                "NotConfigured",
                "GameRunning",
                "Busy",
                "Cancelled",
                "Network",
                "BadSignature",
                "Damaged",
                "FileLocked",
                "DiskFull",
                "Io",
                "Invalid",
                "AccessEnded",
                "Unavailable"
            ]
        );
    }

    #[test]
    fn access_denied_is_access_ended_with_the_channel_in_plain_words() {
        let denied = || CoreError::AccessDenied("revoked".into());
        let e = Error::in_channel(denied(), Some("beta"));
        assert_eq!(e.kind, ErrorKind::AccessEnded);
        assert_eq!(e.message, "Your Beta access has ended.");
        // No channel named (never the case for a private channel): no code, no invented wording.
        let e = Error::from(denied());
        assert_eq!(e.kind, ErrorKind::AccessEnded);
        assert_eq!(e.message, OUR_FAULT);
        // Other errors are mapped as before.
        assert_eq!(
            Error::in_channel(CoreError::Cancelled, Some("beta")),
            Error::from(CoreError::Cancelled)
        );
    }

    #[test]
    fn play_refusals_show_the_servers_message() {
        let play = |status, message: &str| CoreError::Play {
            status,
            code: "not_in_channel".into(),
            message: message.into(),
        };
        let e = Error::from(play(403, "This release is no longer available. Try again."));
        assert_eq!(e.kind, ErrorKind::Network);
        assert_eq!(e.message, "This release is no longer available. Try again.");
        let e = Error::from(play(429, "  "));
        assert_eq!(e.kind, ErrorKind::Network);
        assert_eq!(e.message, OUR_FAULT);
    }

    #[test]
    fn core_error_mapping() {
        let k = |e: CoreError| Error::from(e).kind;
        assert_eq!(k(CoreError::Cancelled), ErrorKind::Cancelled);
        assert_eq!(k(CoreError::Busy("a".into())), ErrorKind::Busy);
        assert_eq!(k(CoreError::DiskFull("a".into())), ErrorKind::DiskFull);
        assert_eq!(k(CoreError::BadSignature), ErrorKind::BadSignature);
        // A damaged download is not a key problem, and the player never sees the hashes.
        assert_eq!(
            Error::from(CoreError::HashMismatch {
                expected: "a".into(),
                actual: "b".into()
            }),
            Error::new(
                ErrorKind::Damaged,
                "A downloaded file was damaged. Try again."
            )
        );
        assert_eq!(k(CoreError::FileLocked("a".into())), ErrorKind::FileLocked);
        assert_eq!(
            Error::from(CoreError::Http(
                "p/prj_x/channels/live.json: error sending request for url (https://cdn.example/p/prj_x)".into()
            )),
            Error::new(
                ErrorKind::Network,
                "Couldn't reach the update server."
            )
        );
        // The player never sees the address.
        assert_eq!(
            Error::from(CoreError::NotFound("p/prj_x/channels/live.json".into())),
            Error::new(
                ErrorKind::Unavailable,
                "This game isn't available right now. Try again later."
            )
        );
        assert_eq!(k(CoreError::Io(std::io::Error::other("a"))), ErrorKind::Io);
        assert_eq!(k(CoreError::Invalid("a".into())), ErrorKind::Invalid);
        assert_eq!(k(CoreError::UnsupportedSchema(9)), ErrorKind::Invalid);
        assert_eq!(
            k(CoreError::AccessDenied("ended".into())),
            ErrorKind::AccessEnded
        );
        assert_eq!(
            k(CoreError::Json(
                serde_json::from_str::<u8>("x").unwrap_err()
            )),
            ErrorKind::Invalid
        );
    }
}
