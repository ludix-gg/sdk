//! The Discord widget's data: the core reads Discord's public `widget.json` of a server (guild) whose widget the
//! owner turned on, and hands the page only the server's name, how many members are online and the widget's invite.
//! The page loads nothing from Discord itself (no iframe, no avatars).

use serde::{Deserialize, Serialize};
use url::Url;

/// Largest `widget.json` read. It lists up to 100 online members, so it is bigger than what is kept.
pub const MAX_BYTES: usize = 256 * 1024;
/// Longest server name kept, in chars.
const MAX_NAME: usize = 100;

/// What the page gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordWidget {
    pub name: String,
    pub presence_count: u64,
    /// The widget's invite (`https://discord.com/invite/<code>`), when the owner set an invite channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instant_invite: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    name: String,
    presence_count: u64,
    #[serde(default)]
    instant_invite: Option<String>,
}

/// A Discord server id: a snowflake, 17 to 20 digits.
pub fn valid_guild_id(id: &str) -> bool {
    (17..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// Where the widget of `guild_id` is; None for an id that is not a snowflake (the page cannot pass a URL or path).
pub fn widget_url(guild_id: &str) -> Option<Url> {
    valid_guild_id(guild_id)
        .then(|| {
            Url::parse(&format!(
                "https://discord.com/api/guilds/{guild_id}/widget.json"
            ))
            .ok()
        })
        .flatten()
}

/// An invite link kept only when it is a plain Discord invite: `https://discord.com/invite/<code>` or
/// `https://discord.gg/<code>`, the code letters, digits and `-`.
fn clean_invite(s: &str) -> Option<String> {
    let u = Url::parse(s).ok()?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
    {
        return None;
    }
    let code = match u.host_str()? {
        "discord.gg" => u.path().strip_prefix('/')?,
        "discord.com" | "discordapp.com" => u.path().strip_prefix("/invite/")?,
        _ => return None,
    };
    let ok = !code.is_empty()
        && code.len() <= 64
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    ok.then(|| format!("https://discord.com/invite/{code}"))
}

/// Parse `widget.json`: the name (control characters dropped, at most 100 chars), the online count and a vetted invite.
pub fn parse(body: &[u8]) -> Result<DiscordWidget, String> {
    let raw: Raw = serde_json::from_slice(body)
        .map_err(|e| format!("Discord widget: unexpected body: {e}"))?;
    let name: String = raw
        .name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect::<String>()
        .trim()
        .to_string();
    Ok(DiscordWidget {
        name,
        presence_count: raw.presence_count,
        instant_invite: raw.instant_invite.as_deref().and_then(clean_invite),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guild_ids_are_snowflakes_only() {
        assert!(valid_guild_id("123456789012345678"));
        assert!(!valid_guild_id("1234"));
        assert!(!valid_guild_id("12345678901234567a"));
        assert!(!valid_guild_id("123456789012345678/../x"));
        assert_eq!(
            widget_url("123456789012345678").unwrap().as_str(),
            "https://discord.com/api/guilds/123456789012345678/widget.json"
        );
        assert!(widget_url("../users/@me").is_none());
    }

    #[test]
    fn parses_the_widget_and_drops_the_rest() {
        let w = parse(
            br#"{"id":"1","name":" Aurora \u0007Online ","instant_invite":"https://discord.com/invite/AbC-12",
                "channels":[],"members":[{"avatar_url":"https://cdn.discordapp.com/x.png"}],"presence_count":42}"#,
        )
        .unwrap();
        assert_eq!(
            w,
            DiscordWidget {
                name: "Aurora Online".into(),
                presence_count: 42,
                instant_invite: Some("https://discord.com/invite/AbC-12".into())
            }
        );
        let json = serde_json::to_value(&w).unwrap();
        assert_eq!(json["presenceCount"], 42);
        assert!(json.get("members").is_none());
    }

    #[test]
    fn keeps_only_plain_discord_invites() {
        assert_eq!(
            clean_invite("https://discord.gg/abc").as_deref(),
            Some("https://discord.com/invite/abc")
        );
        for bad in [
            "http://discord.gg/abc",
            "https://evil.example/invite/abc",
            "https://discord.com/channels/1/2",
            "https://user@discord.gg/abc",
            "https://discord.gg/a%20b",
            "javascript:alert(1)",
        ] {
            assert_eq!(clean_invite(bad), None, "{bad}");
        }
        let w = parse(br#"{"name":"x","presence_count":0,"instant_invite":null}"#).unwrap();
        assert_eq!(w.instant_invite, None);
    }

    #[test]
    fn rejects_other_shapes() {
        assert!(parse(br#"{"code":50004,"message":"Widget Disabled"}"#).is_err());
        assert!(parse(b"<html>").is_err());
        assert!(parse(br#"{"name":"x","presence_count":-1}"#).is_err());
    }
}
