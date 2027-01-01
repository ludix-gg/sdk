//! `ldx news`: what each command sends and says, and when nothing is sent.

use std::path::Path;
use std::sync::{Arc, Mutex};

use ludix_cli::api::Api;
use ludix_cli::everyday::Game;
use ludix_cli::news::{add, delete, edit, list, set_hidden, Fields};
use serde_json::{json, Value};

mod fake;
use fake::*;
mod ldx;
use ldx::ldx;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

fn post(id: &str, title: &str, hidden: bool) -> Value {
    json!({"post_id": id, "title": title, "url": null, "image": null, "image_url": "https://signed.example/x",
           "published_at": "2027-01-02T10:00:00Z", "hidden": hidden, "created_at": "x", "updated_at": "x"})
}

/// Answers every change with `published`, and a publish of its own with `again`; `refuse` refuses changes.
fn serve(
    features: Value,
    published: bool,
    again: bool,
    refuse: Option<Answer>,
) -> (Game, Arc<Mutex<Vec<Req>>>) {
    let (base, seen) = fake_server(move |_, req| {
        let json = |status, v: Value| (status, vec![], v.to_string());
        let path = req.path.strip_prefix(&p("")).unwrap_or_default();
        match (req.method.as_str(), path) {
            ("GET", "") => json(200, json!({ "features": features })),
            ("GET", "/news") => json(
                200,
                json!([
                    post("np_2", "Season\u{1b}[31m 2", false),
                    post("np_1", "Winter", true)
                ]),
            ),
            (_, "/news/publish") => json(200, json!({ "published": again })),
            _ if refuse.is_some() => refuse.clone().unwrap(),
            ("POST", "/media") => json(201, json!({"url": "https://cdn/p/a.png", "size": 1})),
            ("DELETE", _) => json(200, json!({ "published": published })),
            _ => {
                let mut p = post("np_3", "Old title", false);
                for (k, v) in req.body.as_object().unwrap() {
                    p[k] = v.clone();
                }
                json(201, json!({"post": p, "published": published}))
            }
        }
    });
    let game = Game {
        api: Api::with_base(&base, PID, "ldx_test"),
        token: "ldx_test".into(),
        id: PID.into(),
        name: "Aurora Online".into(),
        flag: String::new(),
    };
    (game, seen)
}

fn good() -> (Game, Arc<Mutex<Vec<Req>>>) {
    serve(json!(["expected_seq", "news"]), true, true, None)
}

/// The requests that change something: method, path, body.
fn sent(seen: &Mutex<Vec<Req>>) -> Vec<(String, String, Value)> {
    let seen = seen.lock().unwrap();
    (seen.iter().filter(|r| r.method != "GET"))
        .map(|r| (r.method.clone(), r.path.replace(&p(""), ""), r.body.clone()))
        .collect()
}

fn one(method: &str, path: &str, body: Value) -> (String, String, Value) {
    (method.into(), path.into(), body)
}

fn said(out: Captured) -> Vec<String> {
    out.out.into_inner().unwrap()
}

fn text<T>(r: anyhow::Result<T>) -> Result<T, String> {
    r.map_err(|e| format!("{e:#}"))
}

fn titled(title: &str) -> Fields<'_> {
    Fields {
        title: Some(title),
        ..Fields::default()
    }
}

#[tokio::test]
async fn lists_posts_for_people_and_scripts() {
    let (game, _) = good();
    let out = Captured::default();
    list(&game, false, &out).await.unwrap();
    assert_eq!(
        said(out),
        [
            "np_2  2027-01-02  Season 2",
            "np_1  2027-01-02  Winter  (hidden)"
        ]
    );
    let out = Captured::default();
    list(&game, true, &out).await.unwrap();
    let v: Value = serde_json::from_str(&said(out).join("\n")).unwrap();
    assert_eq!(
        v[1],
        json!({"post_id": "np_1", "title": "Winter", "url": null, "image": null,
               "published_at": "2027-01-02T10:00:00Z", "hidden": true}),
        "no image_url: for a private game it is a signed link, which would end up in a build's log"
    );
}

#[tokio::test]
async fn adds_a_post_with_its_picture() {
    let (game, seen) = good();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pic.dat");
    std::fs::write(&file, PNG).unwrap();
    let out = Captured::default();
    let fields = Fields {
        title: Some(" Season 2 "),
        link: Some(Some("https://a.example/s2")),
        image: Some(Some(&file)),
    };
    add(&game, fields, false, false, &out).await.unwrap();
    assert_eq!(said(out), ["Aurora Online: posted \"Season 2\"", "np_3"]);
    assert_eq!(
        sent(&seen),
        [
            one("POST", "/media", Value::Null),
            one(
                "POST",
                "/news",
                json!({"title": "Season 2", "url": "https://a.example/s2", "image": "https://cdn/p/a.png"})
            ),
        ]
    );
    let seen = seen.lock().unwrap();
    let media = seen.iter().find(|r| r.path.ends_with("/media")).unwrap();
    assert_eq!(media.raw, PNG);
}

#[tokio::test]
async fn a_hidden_post_and_json() {
    let (game, seen) = good();
    let out = Captured::default();
    add(&game, titled("Later"), true, true, &out).await.unwrap();
    let v: Value = serde_json::from_str(&said(out).join("\n")).unwrap();
    assert_eq!(
        (&v["post_id"], &v["hidden"], &v["published"]),
        (&json!("np_3"), &json!(true), &json!(true))
    );
    let body = json!({"title": "Later", "hidden": true});
    assert_eq!(sent(&seen), [one("POST", "/news", body)]);
}

#[tokio::test]
async fn edit_sends_only_what_is_named() {
    let (game, seen) = good();
    let clear = Fields {
        title: None,
        link: Some(None),
        image: Some(None),
    };
    for (fields, body) in [
        (titled("New"), json!({"title": "New"})),
        (clear, json!({"url": null, "image": null})),
    ] {
        seen.lock().unwrap().clear();
        let out = Captured::default();
        edit(&game, "np_2", fields, &out).await.unwrap();
        assert!(said(out)[0].starts_with("Aurora Online: changed \""));
        assert_eq!(sent(&seen), [one("PATCH", "/news/np_2", body)]);
    }
}

#[tokio::test]
async fn hides_shows_and_deletes() {
    let (game, seen) = good();
    let out = Captured::default();
    set_hidden(&game, "np_2", true, &out).await.unwrap();
    set_hidden(&game, "np_1", false, &out).await.unwrap();
    let asked = Mutex::new(Vec::new());
    let no = |q: &str| {
        asked.lock().unwrap().push(q.to_string());
        Ok(false)
    };
    assert!(!delete(&game, "np_1", false, &no, &out).await.unwrap());
    assert_eq!(sent(&seen).len(), 2, "the answer was no");
    assert!(delete(&game, "np_1", true, &no, &out).await.unwrap());
    assert_eq!(
        *asked.lock().unwrap(),
        ["Aurora Online: delete \"Winter\" for good? [y/N] "]
    );
    assert_eq!(
        sent(&seen),
        [
            one("PATCH", "/news/np_2", json!({"hidden": true})),
            one("PATCH", "/news/np_1", json!({"hidden": false})),
            one("DELETE", "/news/np_1", Value::Null),
        ]
    );
    assert_eq!(
        said(out),
        [
            "Aurora Online: hid \"Old title\"",
            "Aurora Online: now shows \"Old title\"",
            "Aurora Online: deleted \"Winter\""
        ]
    );
}

#[tokio::test]
async fn nothing_is_sent_for_a_wrong_post_or_an_older_server() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.png");
    std::fs::write(&file, PNG).unwrap();
    let fields = || Fields {
        title: Some("T"),
        link: None,
        image: Some(Some(&file)),
    };
    let out = Captured::default();
    let yes = |_: &str| Ok(true);

    let (game, seen) = good();
    let missing = "Aurora Online has no news post np_9. To see them: ldx news";
    for r in [
        edit(&game, "np_9", fields(), &out).await,
        set_hidden(&game, "np_9", true, &out).await,
        delete(&game, "np_9", false, &yes, &out).await.map(|_| ()),
    ] {
        assert_eq!(text(r), Err(missing.to_string()));
    }
    assert!(sent(&seen).is_empty());

    for features in [json!(["expected_seq"]), Value::Null] {
        let (game, seen) = serve(features, true, true, None);
        for r in [
            list(&game, false, &out).await,
            add(&game, fields(), false, false, &out).await,
            edit(&game, "np_1", fields(), &out).await,
            delete(&game, "np_1", true, &yes, &out).await.map(|_| ()),
        ] {
            let want = "Ludix can't do this yet. Use the console for now";
            assert_eq!(text(r), Err(want.to_string()));
        }
        assert!(sent(&seen).is_empty());
    }
}

#[tokio::test]
async fn bad_fields_are_refused_before_any_request() {
    let (game, seen) = good();
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, data: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        path
    };
    let mut big = PNG.to_vec();
    big.resize(1024 * 1024 + 1, 0);
    let (big, not) = (write("big.png", &big), write("not.png", b"hello"));
    let long = "é".repeat(101);
    let image = |path| Fields {
        image: Some(Some(path)),
        ..titled("T")
    };
    let link = |link| Fields {
        link: Some(Some(link)),
        ..titled("T")
    };
    let cases: Vec<(Fields<'_>, &str)> = vec![
        (titled("  "), "the title is empty"),
        (titled(&long), "the title has 101 characters"),
        (link("aurora.example"), "isn't a web link"),
        (link("javascript:alert(1)"), "isn't a web link"),
        (link("https://a.example/a b"), "isn't a web link"),
        (image(&big), "is 1.1 MB. A picture can be at most 1 MB"),
        (image(&not), "isn't a PNG, JPEG, WebP or GIF picture"),
        (image(dir.path()), "isn't a picture file"),
        (image(Path::new("no-such.png")), "cannot read no-such.png"),
    ];
    for (fields, want) in cases {
        let e = text(add(&game, fields, false, false, &Captured::default()).await).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn saved_but_not_published_is_tried_again_then_an_error() {
    let news = json!(["news"]);
    let (game, seen) = serve(news.clone(), false, true, None);
    let out = Captured::default();
    add(&game, titled("T"), false, false, &out).await.unwrap();
    assert_eq!(sent(&seen)[1].1, "/news/publish");

    let (game, _) = serve(news, false, false, None);
    let out = Captured::default();
    let e = text(add(&game, titled("T"), false, true, &out).await).unwrap_err();
    assert!(
        e.starts_with("the post is saved, but") && e.ends_with("ldx news show np_3"),
        "{e}"
    );
    let v: Value = serde_json::from_str(&said(out).join("\n")).unwrap();
    assert_eq!(
        (&v["post_id"], &v["published"]),
        (&json!("np_3"), &json!(false)),
        "a script still gets the id"
    );
    let out = Captured::default();
    let e = text(set_hidden(&game, "np_2", true, &out).await).unwrap_err();
    assert!(e.ends_with("ldx news hide np_3"), "{e}");
    let yes = |_: &str| Ok(true);
    let e = text(delete(&game, "np_2", false, &yes, &out).await).unwrap_err();
    assert!(e.starts_with("the post is deleted, but"), "{e}");
}

#[tokio::test]
async fn the_servers_refusals_are_shown_as_they_are() {
    for (status, code) in [
        (403, "token_without_user"),
        (409, "news_limit"),
        (409, "game_stopped"),
        (422, "invalid_image"),
        (429, "rate_limited"),
    ] {
        let body = json!({"detail": "A sentence."}).to_string();
        let refuse = (status, vec![("X-Ludix-Code", code.to_string())], body);
        let (game, _) = serve(json!(["news"]), true, true, Some(refuse));
        let out = Captured::default();
        let e = text(add(&game, titled("T"), false, false, &out).await);
        assert_eq!(e, Err("A sentence.".to_string()), "{code}");
    }
    // Anything else could have been done all the same.
    let (game, seen) = serve(
        json!(["news"]),
        true,
        true,
        Some((502, vec![], "bad gateway".into())),
    );
    let e = text(add(&game, titled("T"), false, false, &Captured::default()).await).unwrap_err();
    assert!(
        e.contains("may be there already") && e.contains("502"),
        "{e}"
    );
    assert_eq!(sent(&seen).len(), 1, "not sent again");
}

#[test]
fn the_command_line() {
    let run = |args: &[&str]| {
        let out = ldx().arg("news").args(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, err) = run(&["delete", "np_1"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("Pass --yes to delete without asking"), "{err}");
    let (code, err) = run(&["--json", "hide", "np_1"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("--json is for the list"), "{err}");
    for wrong in [
        &["edit", "np_1"][..],
        &["edit", "np_1", "--link", "https://a.b", "--no-link"],
        &["edit", "np_1", "--image", "a.png", "--no-image"],
        &["add"],
    ] {
        assert_eq!(run(wrong).0, Some(2), "{wrong:?}");
    }
    // These get as far as the login they don't have; --project works before and after the command.
    for right in [
        &[][..],
        &["--json"],
        &["add", "T", "--hidden", "--json"],
        &["--project", "x", "add", "T"],
        &["add", "T", "--project", "x"],
        &["--json", "add", "T"],
        &["edit", "np_1", "--title", "a", "--no-link", "--no-image"],
    ] {
        let (code, err) = run(right);
        assert_eq!(code, Some(1), "{right:?}: {err}");
        assert!(err.contains("log"), "{right:?}: {err}");
    }
}
