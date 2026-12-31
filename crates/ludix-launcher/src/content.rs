//! The launcher's news and welcome message: the server publishes `p/{project}/news.json` and
//! `welcome.json` on the CDN, the core fetches and cleans them (`news`, `welcome` commands), so
//! the page needs no network access and never sees a link or image the core did not vet.
//! Pure parsing here; the fetch is in [`crate::fetch`].

use serde::{Deserialize, Serialize};
use url::Url;

/// Largest `news.json` read.
pub const NEWS_MAX_BYTES: usize = 64 * 1024;
/// Largest `welcome.json` read.
pub const WELCOME_MAX_BYTES: usize = 128 * 1024;
/// Most posts kept.
pub const MAX_POSTS: usize = 20;
/// Longest post title kept, in characters.
pub const MAX_TITLE: usize = 100;

/// The cleaned news list handed to the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct News {
    pub updated_at: String,
    pub posts: Vec<NewsPost>,
}

/// One post. `url` is an http(s) link; `image` is on the baked CDN.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewsPost {
    pub id: String,
    pub title: String,
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// The welcome message: Markdown, rendered (and made safe) by the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Welcome {
    pub updated_at: String,
    pub markdown: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNews {
    version: u64,
    updated_at: String,
    #[serde(default)]
    posts: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawWelcome {
    version: u64,
    updated_at: String,
    markdown: String,
}

fn text(post: &serde_json::Value, key: &str) -> Option<String> {
    post.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parse `news.json`. Requires `version` 1. A post without `id`, `title` or `date` is skipped; a
/// `url` that is not http(s) or an `image` that is not under `cdn` is dropped (the post stays);
/// at most [`MAX_POSTS`] posts and [`MAX_TITLE`]-character titles are kept.
pub fn parse_news(body: &[u8], cdn: &Url) -> Result<News, String> {
    parse_news_with(body, |i| {
        Url::parse(i)
            .ok()
            .filter(|i| under_cdn(cdn, i.as_str()))
            .map(String::from)
    })
}

/// [`parse_news`] with the rule for a post's `image`: the address the page loads, or `None` to drop it.
pub fn parse_news_with(
    body: &[u8],
    image: impl Fn(&str) -> Option<String>,
) -> Result<News, String> {
    let raw: RawNews = serde_json::from_slice(body)
        .map_err(|e| format!("news.json is not the expected JSON: {e}"))?;
    if raw.version != 1 {
        return Err(format!("news.json has unsupported version {}", raw.version));
    }
    let posts = raw
        .posts
        .iter()
        .filter_map(|p| {
            let (id, title, date) = (text(p, "id")?, text(p, "title")?, text(p, "date")?);
            Some(NewsPost {
                id,
                title: title.chars().take(MAX_TITLE).collect(),
                date,
                url: text(p, "url")
                    .and_then(|u| crate::web::web_url(&u).ok())
                    .map(String::from),
                image: text(p, "image").and_then(|i| image(&i)),
            })
        })
        .take(MAX_POSTS)
        .collect();
    Ok(News {
        updated_at: raw.updated_at,
        posts,
    })
}

/// Parse `welcome.json`. Requires `version` 1.
pub fn parse_welcome(body: &[u8]) -> Result<Welcome, String> {
    let raw: RawWelcome = serde_json::from_slice(body)
        .map_err(|e| format!("welcome.json is not the expected JSON: {e}"))?;
    if raw.version != 1 {
        return Err(format!(
            "welcome.json has unsupported version {}",
            raw.version
        ));
    }
    Ok(Welcome {
        updated_at: raw.updated_at,
        markdown: raw.markdown,
    })
}

/// Whether `candidate` is a URL on `cdn` (without userinfo): same scheme, host and port, and a path inside the CDN's
/// own path (so a CDN at `/public` accepts `/public/x.png` but not `/publicity/x.png`).
pub fn under_cdn(cdn: &Url, candidate: &str) -> bool {
    let Ok(u) = Url::parse(candidate) else {
        return false;
    };
    let prefix = format!("{}/", cdn.path().trim_end_matches('/'));
    u.username().is_empty()
        && u.password().is_none()
        && u.scheme() == cdn.scheme()
        && u.host_str().is_some()
        && u.host_str() == cdn.host_str()
        && u.port_or_known_default() == cdn.port_or_known_default()
        && u.path().starts_with(&prefix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cdn() -> Url {
        Url::parse("http://localhost:9000/public").unwrap()
    }

    #[test]
    fn parses_and_cleans_news() {
        let hebrew = "שלום עולם ".repeat(15);
        assert!(hebrew.chars().count() >= 150);
        let body = json!({
            "version": 1, "updatedAt": "2026-12-03T10:00:00Z",
            "posts": [
                {"id": "np_1", "title": "Good", "date": "2026-12-02T18:00:00Z",
                 "url": "https://forum.example.com/t/1",
                 "image": "http://localhost:9000/public/p/x/media/a.png"},
                {"id": "np_2", "title": "Bad links", "date": "2026-12-01T00:00:00Z",
                 "url": "javascript:alert(1)", "image": "https://evil.example/x.png"},
                {"id": "np_3", "title": hebrew, "date": "2026-11-30T00:00:00Z"}
            ]
        });
        let n = parse_news(body.to_string().as_bytes(), &cdn()).unwrap();
        assert_eq!(n.updated_at, "2026-12-03T10:00:00Z");
        assert_eq!(n.posts.len(), 3);
        assert_eq!(
            n.posts[0].url.as_deref(),
            Some("https://forum.example.com/t/1")
        );
        assert!(n.posts[0].image.is_some());
        assert_eq!(n.posts[1].title, "Bad links");
        assert_eq!(
            (n.posts[1].url.as_ref(), n.posts[1].image.as_ref()),
            (None, None)
        );
        assert_eq!(n.posts[2].title.chars().count(), MAX_TITLE);
        assert!(hebrew.starts_with(&n.posts[2].title));

        let many: Vec<_> = (0..25)
            .map(|i| json!({"id": format!("np_{i}"), "title": "t", "date": "d"}))
            .collect();
        let body = json!({"version": 1, "updatedAt": "x", "posts": many});
        let n = parse_news(body.to_string().as_bytes(), &cdn()).unwrap();
        assert_eq!(n.posts.len(), MAX_POSTS);
        assert_eq!(n.posts[19].id, "np_19");
    }

    #[test]
    fn serialises_camel_case_without_absent_options() {
        let body = br#"{"version":1,"updatedAt":"u","posts":[{"id":"a","title":"t","date":"d"}]}"#;
        let n = parse_news(body, &cdn()).unwrap();
        assert_eq!(
            serde_json::to_string(&n).unwrap(),
            r#"{"updatedAt":"u","posts":[{"id":"a","title":"t","date":"d"}]}"#
        );
    }

    #[test]
    fn returns_the_serialised_urls() {
        let body = json!({"version": 1, "updatedAt": "x", "posts": [
            {"id": "a", "title": "t", "date": "d", "url": " HTTPS://Forum.Example.com ",
             "image": "http://LOCALHOST:9000/public/p/x/a b.png"}]});
        let n = parse_news(body.to_string().as_bytes(), &cdn()).unwrap();
        assert_eq!(
            n.posts[0].url.as_deref(),
            Some("https://forum.example.com/")
        );
        assert_eq!(
            n.posts[0].image.as_deref(),
            Some("http://localhost:9000/public/p/x/a%20b.png")
        );
    }

    #[test]
    fn rejects_other_versions() {
        assert!(parse_news(br#"{"version":1,"posts":[]}"#, &cdn()).is_err());
        assert!(parse_news(br#"{"version":2,"updatedAt":"x","posts":[]}"#, &cdn()).is_err());
        assert!(parse_news(br#"{"updatedAt":"x","posts":[]}"#, &cdn()).is_err());
        assert!(parse_news(b"<html>", &cdn()).is_err());
        assert!(parse_welcome(br#"{"version":2,"updatedAt":"x","markdown":"hi"}"#).is_err());
        assert!(parse_welcome(br#"{"updatedAt":"x","markdown":"hi"}"#).is_err());
    }

    #[test]
    fn skips_incomplete_posts() {
        let body = json!({"version": 1, "updatedAt": "x", "posts": [
            {"title": "no id", "date": "d"},
            {"id": "a", "date": "d"},
            {"id": "b", "title": "no date"},
            {"id": "c", "title": 5, "date": "d"},
            "not an object",
            {"id": "ok", "title": "kept", "date": "d"}
        ]});
        let n = parse_news(body.to_string().as_bytes(), &cdn()).unwrap();
        assert_eq!(n.posts.len(), 1);
        assert_eq!(n.posts[0].id, "ok");
    }

    #[test]
    fn under_cdn_respects_prefix() {
        let c = cdn();
        assert!(under_cdn(
            &c,
            "http://localhost:9000/public/p/x/media/a.png"
        ));
        assert!(!under_cdn(
            &c,
            "http://localhost:9000/publicity/p/x/media/a.png"
        ));
        assert!(!under_cdn(&c, "http://localhost:9000/public"));
        assert!(!under_cdn(
            &c,
            "http://localhost:9000/public/../secret/a.png"
        ));
        assert!(!under_cdn(&c, "https://localhost:9000/public/p/x/a.png"));
        assert!(!under_cdn(&c, "http://localhost:9001/public/p/x/a.png"));
        assert!(!under_cdn(&c, "http://evil.example/public/p/x/a.png"));
        assert!(!under_cdn(&c, "/public/p/x/a.png"));
        assert!(!under_cdn(
            &c,
            "http://user@localhost:9000/public/p/x/a.png"
        ));
        assert!(!under_cdn(&c, "http://u:p@localhost:9000/public/p/x/a.png"));
        let root = Url::parse("https://cdn.ludix.gg/").unwrap();
        assert!(under_cdn(&root, "https://cdn.ludix.gg/p/x/a.png"));
        assert!(under_cdn(&root, "https://cdn.ludix.gg:443/p/x/a.png"));
    }

    #[test]
    fn parses_welcome() {
        let w = parse_welcome(
            r##"{"version":1,"updatedAt":"2026-12-03T10:00:00Z","markdown":"# שלום\n\nhi"}"##
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(w.markdown, "# שלום\n\nhi");
        assert_eq!(
            serde_json::to_value(&w).unwrap(),
            json!({"updatedAt": "2026-12-03T10:00:00Z", "markdown": "# שלום\n\nhi"})
        );
        assert!(parse_welcome(br#"{"version":1,"updatedAt":"x"}"#).is_err());
    }
}
