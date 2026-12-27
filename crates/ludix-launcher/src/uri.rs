//! The launcher's URI scheme (spec §8.4): `ludix-<launcher project>://unlock?t=<ticket>&game=<project>&channel=<name>`.
//! Only `unlock` with those three parameters is accepted; every value is validated, and nothing in a
//! URI is ever run. `game` and `channel` only choose what to show after redeeming.

use url::Url;

/// Longest URI accepted.
pub const MAX_URI: usize = 2048;
const MAX_TICKET: usize = 128;
const MIN_TICKET: usize = 16;
const MAX_NAME: usize = 64;

/// A parsed `unlock` URI.
#[derive(Clone, PartialEq, Eq)]
pub struct Unlock {
    /// Single-use, 10-minute ticket for `/play/v1/redeem`; never logged.
    pub ticket: String,
    /// The project of the invite's game (not the launcher's own game id), if the URI names one.
    pub game: Option<String>,
    /// The channel name to select after redeeming, if the URI names one.
    pub channel: Option<String>,
}

impl std::fmt::Debug for Unlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unlock")
            .field("ticket", &"<redacted>")
            .field("game", &self.game)
            .field("channel", &self.channel)
            .finish()
    }
}

/// Why a URI was refused. For logs only: the player sees the generic invite failure text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UriError {
    /// Not a URI, too long, or not of this launcher's scheme.
    Malformed,
    /// A host/path other than `unlock`, or user info, port or fragment.
    NotUnlock,
    /// A parameter other than `t`, `game`, `channel`, or one given twice.
    UnknownParam(String),
    /// `t` is missing.
    MissingTicket,
    /// A value of the wrong length or characters.
    BadValue(&'static str),
}

impl std::fmt::Display for UriError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UriError::Malformed => write!(f, "not a URI of this launcher"),
            UriError::NotUnlock => write!(f, "only unlock URIs are accepted"),
            UriError::UnknownParam(p) => write!(f, "unexpected parameter {p:?}"),
            UriError::MissingTicket => write!(f, "the ticket is missing"),
            UriError::BadValue(p) => write!(f, "invalid {p}"),
        }
    }
}

impl std::error::Error for UriError {}

/// The launcher's URI scheme: `ludix-` plus the launcher project id, lower-cased, `_` → `-` (one rule, in
/// `ludix-spec`, shared with `ldx launcher build`, which registers it in the installer).
pub use ludix_spec::names::uri_scheme;

/// `[A-Za-z0-9_-]`, `min..=max` long.
fn plain(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Parses an `unlock` URI of `scheme` (see [`uri_scheme`]).
pub fn parse_unlock(uri: &str, scheme: &str) -> Result<Unlock, UriError> {
    let uri = uri.trim();
    if uri.len() > MAX_URI {
        return Err(UriError::Malformed);
    }
    let url = Url::parse(uri).map_err(|_| UriError::Malformed)?;
    if !url.scheme().eq_ignore_ascii_case(scheme) {
        return Err(UriError::Malformed);
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return Err(UriError::NotUnlock);
    }
    let unlock = match url.host_str() {
        Some(h) => h.eq_ignore_ascii_case("unlock") && matches!(url.path(), "" | "/"),
        None => matches!(url.path(), "unlock" | "/unlock"),
    };
    if !unlock {
        return Err(UriError::NotUnlock);
    }
    let (mut ticket, mut game, mut channel) = (None, None, None);
    for (k, v) in url.query_pairs() {
        let slot = match k.as_ref() {
            "t" => &mut ticket,
            "game" => &mut game,
            "channel" => &mut channel,
            other => return Err(UriError::UnknownParam(other.chars().take(32).collect())),
        };
        if slot.replace(v.into_owned()).is_some() {
            return Err(UriError::UnknownParam(k.into_owned()));
        }
    }
    let ticket = ticket.ok_or(UriError::MissingTicket)?;
    if !plain(&ticket, MIN_TICKET, MAX_TICKET) {
        return Err(UriError::BadValue("ticket"));
    }
    if game.as_deref().is_some_and(|g| !plain(g, 1, MAX_NAME)) {
        return Err(UriError::BadValue("game"));
    }
    if channel.as_deref().is_some_and(|c| !plain(c, 1, MAX_NAME)) {
        return Err(UriError::BadValue("channel"));
    }
    Ok(Unlock {
        ticket,
        game,
        channel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "ludix-prj-01j0abc";
    const T: &str = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde";

    #[test]
    fn scheme_is_lowercase_project_with_dashes() {
        assert_eq!(uri_scheme("prj_01J0ABC"), "ludix-prj-01j0abc");
        assert_eq!(uri_scheme("Launcher-X_y"), "ludix-launcher-x-y");
    }

    #[test]
    fn parse_unlock_accepts_only_unlock_and_known_params() {
        let ok = parse_unlock(&format!("{S}://unlock?t={T}&game=main&channel=beta"), S).unwrap();
        assert_eq!(
            ok,
            Unlock {
                ticket: T.into(),
                game: Some("main".into()),
                channel: Some("beta".into())
            }
        );
        // A trailing slash, the path form, a scheme in other case, any parameter order.
        for good in [
            format!("{S}://unlock/?channel=beta&t={T}&game=main"),
            format!("{S}:unlock?t={T}&game=main&channel=beta"),
            format!("LUDIX-PRJ-01J0ABC://UNLOCK?t={T}&game=main&channel=beta"),
        ] {
            assert_eq!(parse_unlock(&good, S).unwrap(), ok, "{good}");
        }
        // Only the ticket is required.
        let only_t = parse_unlock(&format!("{S}://unlock?t={T}"), S).unwrap();
        assert_eq!((only_t.game, only_t.channel), (None, None));

        let bad: &[(String, UriError)] = &[
            ("not a uri".into(), UriError::Malformed),
            (format!("ludix-other://unlock?t={T}"), UriError::Malformed),
            (format!("https://unlock?t={T}"), UriError::Malformed),
            (
                format!("{S}://unlock?t={T}&{}", "x".repeat(MAX_URI)),
                UriError::Malformed,
            ),
            (format!("{S}://run?t={T}"), UriError::NotUnlock),
            (format!("{S}://unlock/extra?t={T}"), UriError::NotUnlock),
            (format!("{S}://open/unlock?t={T}"), UriError::NotUnlock),
            (format!("{S}://user@unlock?t={T}"), UriError::NotUnlock),
            (format!("{S}://unlock:80?t={T}"), UriError::NotUnlock),
            (format!("{S}://unlock?t={T}#frag"), UriError::NotUnlock),
            (
                format!("{S}://unlock?t={T}&cmd=calc.exe"),
                UriError::UnknownParam("cmd".into()),
            ),
            (
                format!("{S}://unlock?t={T}&t={T}"),
                UriError::UnknownParam("t".into()),
            ),
            (format!("{S}://unlock?game=main"), UriError::MissingTicket),
            (
                format!("{S}://unlock?t=short"),
                UriError::BadValue("ticket"),
            ),
            (
                format!("{S}://unlock?t={}", "a".repeat(129)),
                UriError::BadValue("ticket"),
            ),
            (
                format!("{S}://unlock?t={T}%20x"),
                UriError::BadValue("ticket"),
            ),
            (
                format!("{S}://unlock?t={T}&game=../x"),
                UriError::BadValue("game"),
            ),
            (
                format!("{S}://unlock?t={T}&game="),
                UriError::BadValue("game"),
            ),
            (
                format!("{S}://unlock?t={T}&channel=b%22eta"),
                UriError::BadValue("channel"),
            ),
            (
                format!("{S}://unlock?t={T}&channel={}", "c".repeat(65)),
                UriError::BadValue("channel"),
            ),
        ];
        for (uri, want) in bad {
            assert_eq!(parse_unlock(uri, S).as_ref(), Err(want), "{uri}");
        }
    }

    #[test]
    fn debug_hides_the_ticket() {
        let u = parse_unlock(&format!("{S}://unlock?t={T}"), S).unwrap();
        assert!(!format!("{u:?}").contains(T));
    }
}
