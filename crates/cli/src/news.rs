//! `ldx news`: the game's news posts, as the console's News page has them. Changes show to players right away.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};

use crate::api::{NewsPost, NewsSaved, Refused};
use crate::everyday::{Ask, Game};
use crate::out::Out;
use crate::ui::{clean, paint, Kind};

/// The server's limits, checked here first so that nothing is sent for a post that can't be made.
const MAX_TITLE: usize = 100;
const MAX_LINK: usize = 2000;
const MAX_IMAGE: u64 = 1024 * 1024;

/// What `add` and `edit` put in a post; `None` leaves it out, or as it is.
#[derive(Debug, Default)]
pub struct Fields<'a> {
    pub title: Option<&'a str>,
    /// `Some(None)` takes the link away.
    pub link: Option<Option<&'a str>>,
    /// `Some(None)` takes the picture away.
    pub image: Option<Option<&'a Path>>,
}

/// Every post, newest first.
pub async fn list(game: &Game, json: bool, out: &dyn Out) -> Result<()> {
    supported(game).await?;
    let posts = game.api.list_news().await?;
    if json {
        out.result(&serde_json::to_string_pretty(&posts)?);
    } else if posts.is_empty() {
        out.say(&format!(
            "{} has no news yet. To add a post: ldx news add \"Title\"{}",
            game.name, game.flag
        ));
    } else {
        for p in &posts {
            let hidden = match p.hidden {
                true => format!("  {}", paint(Kind::Note, "(hidden)")),
                false => String::new(),
            };
            let date = p.published_at.get(..10).unwrap_or(&p.published_at);
            out.say(&format!(
                "{}  {date}  {}{hidden}",
                p.post_id,
                clean(&p.title)
            ));
        }
    }
    Ok(())
}

pub async fn add(
    game: &Game,
    fields: Fields<'_>,
    hidden: bool,
    json: bool,
    out: &dyn Out,
) -> Result<()> {
    let (mut body, image) = checked(&fields)?;
    supported(game).await?;
    upload(game, image, &mut body).await?;
    if hidden {
        body.insert("hidden".into(), json!(true));
    }
    let saved = game.api.add_news(&Value::Object(body)).await;
    let saved = saved.map_err(|e| match may_have_arrived(&e) {
        true => e.context(format!(
            "no clear answer from Ludix, so the post may be there already. Look at ldx news{} before trying again",
            game.flag
        )),
        false => e,
    })?;
    let published = published(game, saved.published).await;
    if json {
        let mut v = serde_json::to_value(&saved.post)?;
        v["published"] = json!(published);
        out.result(&serde_json::to_string_pretty(&v)?);
    } else {
        let done = if hidden { "saved for later" } else { "posted" };
        say_done(game, done, &saved.post, out);
        out.say(&saved.post.post_id);
    }
    not_shown(game, &saved.post, published)
}

pub async fn edit(game: &Game, id: &str, fields: Fields<'_>, out: &dyn Out) -> Result<()> {
    let (mut body, image) = checked(&fields)?;
    find(game, id).await?;
    upload(game, image, &mut body).await?;
    let saved = game.api.change_news(id, &Value::Object(body)).await?;
    changed(game, "changed", saved, out).await
}

/// `hide` and `show`.
pub async fn set_hidden(game: &Game, id: &str, hidden: bool, out: &dyn Out) -> Result<()> {
    find(game, id).await?;
    let saved = (game.api.change_news(id, &json!({ "hidden": hidden }))).await?;
    changed(game, if hidden { "hid" } else { "now shows" }, saved, out).await
}

/// Whether it was deleted: false when the answer was no.
pub async fn delete(game: &Game, id: &str, yes: bool, ask: Ask<'_>, out: &dyn Out) -> Result<bool> {
    let post = find(game, id).await?;
    let question = format!(
        "{}: delete {} for good? [y/N] ",
        game.name,
        titled(&post.title)
    );
    if !yes && !ask(&question)? {
        return Ok(false);
    }
    let sent = game.api.delete_news(id).await?;
    say_done(game, "deleted", &post, out);
    if !published(game, sent).await {
        bail!(
            "the post is deleted, but the launchers' news could not be updated, so players may still see it. \
             The next change to the game's news tries again"
        );
    }
    Ok(true)
}

/// Before anything is sent: an older server has no news routes.
async fn supported(game: &Game) -> Result<()> {
    if !game.api.has_feature("news").await? {
        bail!("Ludix can't do this yet. Use the console for now");
    }
    Ok(())
}

async fn find(game: &Game, id: &str) -> Result<NewsPost> {
    supported(game).await?;
    let posts = game.api.list_news().await?;
    (posts.into_iter().find(|p| p.post_id == id)).ok_or_else(|| {
        anyhow!(
            "{} has no news post {id}. To see them: ldx news{}",
            game.name,
            game.flag
        )
    })
}

/// A picture that passed the checks.
struct Image(Vec<u8>);

/// The request's fields, without the picture's: that one is uploaded first.
fn checked(f: &Fields<'_>) -> Result<(Map<String, Value>, Option<Image>)> {
    let mut body = Map::new();
    if let Some(title) = f.title {
        let title = title.trim();
        match title.chars().count() {
            0 => bail!("the title is empty"),
            n if n > MAX_TITLE => {
                bail!("the title has {n} characters. It can have at most {MAX_TITLE}")
            }
            _ => body.insert("title".into(), json!(title)),
        };
    }
    if let Some(link) = f.link {
        if let Some(link) = link {
            check_link(link)?;
        }
        body.insert("url".into(), json!(link));
    }
    let image = match f.image {
        Some(Some(path)) => Some(read_image(path)?),
        Some(None) => {
            body.insert("image".into(), Value::Null);
            None
        }
        None => None,
    };
    Ok((body, image))
}

fn check_link(link: &str) -> Result<()> {
    let web =
        url::Url::parse(link).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
    if !web || !link.contains("://") || link.contains(|c: char| c.is_whitespace() || c.is_control())
    {
        bail!("{link:?} isn't a web link. It must start with https:// or http://");
    }
    if link.chars().count() > MAX_LINK {
        bail!("the link is longer than {MAX_LINK} characters");
    }
    Ok(())
}

fn read_image(path: &Path) -> Result<Image> {
    let shown = path.display();
    let meta = std::fs::metadata(path).with_context(|| format!("cannot read {shown}"))?;
    if !meta.is_file() {
        bail!("{shown} isn't a picture file");
    }
    if meta.len() > MAX_IMAGE {
        bail!(
            "{shown} is {:.1} MB. A picture can be at most 1 MB",
            (meta.len() as f64 / MAX_IMAGE as f64).max(1.1)
        );
    }
    let data = std::fs::read(path).with_context(|| format!("cannot read {shown}"))?;
    if !is_image(&data) {
        bail!("{shown} isn't a PNG, JPEG, WebP or GIF picture");
    }
    Ok(Image(data))
}

/// By content, as the server does: the file's name says nothing sure.
fn is_image(data: &[u8]) -> bool {
    data.starts_with(b"\x89PNG\r\n\x1a\n")
        || data.starts_with(b"\xff\xd8\xff")
        || data.starts_with(b"GIF87a")
        || data.starts_with(b"GIF89a")
        || (data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"))
}

async fn upload(game: &Game, image: Option<Image>, body: &mut Map<String, Value>) -> Result<()> {
    if let Some(Image(data)) = image {
        let url = game.api.upload_news_image(data).await?;
        body.insert("image".into(), json!(url));
    }
    Ok(())
}

/// Whether the launchers' news has the change. The server saves first and writes their file after, which can fail on
/// its own, so that part is tried once more.
async fn published(game: &Game, done: bool) -> bool {
    done || game.api.publish_news().await.unwrap_or(false)
}

async fn changed(game: &Game, what: &str, saved: NewsSaved, out: &dyn Out) -> Result<()> {
    let published = published(game, saved.published).await;
    say_done(game, what, &saved.post, out);
    not_shown(game, &saved.post, published)
}

/// The error for a change that is saved but not in the launchers' news. Saying again what the post is tries again.
fn not_shown(game: &Game, post: &NewsPost, published: bool) -> Result<()> {
    if published {
        return Ok(());
    }
    bail!(
        "the post is saved, but the launchers' news could not be updated, so players don't see the change yet.\n\
         To try again: ldx news {} {}{}",
        if post.hidden { "hide" } else { "show" },
        post.post_id,
        game.flag
    )
}

fn say_done(game: &Game, what: &str, post: &NewsPost, out: &dyn Out) {
    let line = format!("{}: {what} {}", game.name, titled(&post.title));
    out.say(&paint(Kind::Ok, &line));
}

fn titled(title: &str) -> String {
    format!("\"{}\"", clean(title))
}

/// Whether the server may have done what it was asked although this is an error.
fn may_have_arrived(e: &anyhow::Error) -> bool {
    let sent = |c: &(dyn std::error::Error + 'static)| {
        c.downcast_ref::<reqwest::Error>()
            .is_none_or(|e| !e.is_connect())
    };
    e.downcast_ref::<Refused>().is_none() && e.chain().all(sent)
}
