//! Errors that cross the IPC boundary as `{ "kind": "...", "message": "..." }`.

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
    FileLocked,
    DiskFull,
    Io,
    Invalid,
}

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
            CoreError::Cancelled => ErrorKind::Cancelled,
            CoreError::Busy(_) => ErrorKind::Busy,
            CoreError::DiskFull(_) => ErrorKind::DiskFull,
            CoreError::BadSignature | CoreError::HashMismatch { .. } => ErrorKind::BadSignature,
            CoreError::FileLocked(_) => ErrorKind::FileLocked,
            CoreError::Http(_) | CoreError::NotFound(_) => ErrorKind::Network,
            CoreError::Io(_) => ErrorKind::Io,
            CoreError::Invalid(_)
            | CoreError::InvalidPath(_)
            | CoreError::AccessDenied(_)
            | CoreError::Play { .. }
            | CoreError::Json(_)
            | CoreError::UnsupportedSchema(_) => ErrorKind::Invalid,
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
    fn all_ten_kind_strings() {
        use ErrorKind::*;
        let all = [
            NotConfigured,
            GameRunning,
            Busy,
            Cancelled,
            Network,
            BadSignature,
            FileLocked,
            DiskFull,
            Io,
            Invalid,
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
                "FileLocked",
                "DiskFull",
                "Io",
                "Invalid"
            ]
        );
    }

    #[test]
    fn core_error_mapping() {
        let k = |e: CoreError| Error::from(e).kind;
        assert_eq!(k(CoreError::Cancelled), ErrorKind::Cancelled);
        assert_eq!(k(CoreError::Busy("a".into())), ErrorKind::Busy);
        assert_eq!(k(CoreError::DiskFull("a".into())), ErrorKind::DiskFull);
        assert_eq!(k(CoreError::BadSignature), ErrorKind::BadSignature);
        assert_eq!(
            k(CoreError::HashMismatch {
                expected: "a".into(),
                actual: "b".into()
            }),
            ErrorKind::BadSignature
        );
        assert_eq!(k(CoreError::FileLocked("a".into())), ErrorKind::FileLocked);
        assert_eq!(k(CoreError::Http("a".into())), ErrorKind::Network);
        assert_eq!(k(CoreError::NotFound("a".into())), ErrorKind::Network);
        assert_eq!(k(CoreError::Io(std::io::Error::other("a"))), ErrorKind::Io);
        assert_eq!(k(CoreError::Invalid("a".into())), ErrorKind::Invalid);
        assert_eq!(k(CoreError::UnsupportedSchema(9)), ErrorKind::Invalid);
        assert_eq!(
            k(CoreError::Json(
                serde_json::from_str::<u8>("x").unwrap_err()
            )),
            ErrorKind::Invalid
        );
    }
}
