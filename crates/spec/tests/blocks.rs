//! A `blocks` option's value: the shared cases in `spec/vectors/blocks.json` (also run by the kit's `blocksProblems`),
//! and the check as part of `check_values` and `resolve`.

use ludix_spec::template::{blocks_problems, check_template, check_values, resolve, BlocksContext};
use serde_json::{json, Value};
use std::path::Path;

fn spec(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

/// The vectors' own rule for pictures.
fn picture(path: &str, _setting: &Value, value: &Value) -> Vec<(String, String)> {
    if value == "picture.png" {
        vec![]
    } else {
        vec![(path.into(), "bad picture".into())]
    }
}

fn problems(value: &Value, games: Option<&[&str]>, size: Option<&str>) -> Vec<(String, String)> {
    let ctx = BlocksContext {
        game_ids: games,
        size,
    };
    let mut out = blocks_problems(value, "", &ctx, &mut picture);
    out.sort();
    out
}

#[test]
fn shared_vectors() {
    let vectors = spec("vectors/blocks.json");
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 100);
    let mut failed = vec![];
    for c in cases {
        let games: Option<Vec<&str>> = c["games"]
            .as_array()
            .map(|g| g.iter().filter_map(Value::as_str).collect());
        let got = problems(&c["value"], games.as_deref(), c["size"].as_str());
        let mut want: Vec<(String, String)> = c["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let s = |k: &str| e[k].as_str().unwrap().to_string();
                (s("path"), s("message"))
            })
            .collect();
        want.sort();
        if got != want {
            failed.push(format!("{}\n  got  {got:?}\n  want {want:?}", c["name"]));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_value_over_256_kb_is_refused_without_looking_further() {
    let value = |letters: usize| json!({ "start": "hero", "blocks": {}, "sizes": {}, "x": "é".repeat(letters) });
    let room = 256 * 1024 - value(0).to_string().len();
    let message = |letters: usize| problems(&value(letters), None, None).remove(0).1;
    assert_eq!(message(room / 2), "unknown field");
    assert_eq!(message(room / 2 + 1), "is larger than 256 KB");
}

/// A value for `valid/blocks.json`: Play in the large size, and `blocks` next to it.
fn look(sizes: Value, blocks: Value) -> Value {
    let mut all = json!({ "p": { "type": "play" } });
    for (k, v) in blocks.as_object().unwrap() {
        all[k] = v.clone();
    }
    json!({ "serverName": "Aurora", "games": { "main": {} }, "page": { "start": "hero", "blocks": all, "sizes": sizes } })
}

fn large() -> Value {
    json!({ "large": { "page": { "children": [{ "id": "p" }] } } })
}

fn found(template: &Value, values: &Value, games: Option<&[&str]>, dir: &Path) -> Vec<String> {
    check_values(template, values, games, dir)
        .into_iter()
        .map(|i| format!("{}: {}", i.path, i.message))
        .collect()
}

#[test]
fn the_option_always_needs_a_value() {
    let t = spec("templates/valid/blocks.json");
    assert_eq!(check_template(&t), []);
    let dir = tempfile::tempdir().unwrap();
    let mut v = look(large(), json!({}));
    assert_eq!(found(&t, &v, None, dir.path()), [""; 0]);
    v.as_object_mut().unwrap().remove("page");
    assert_eq!(
        found(&t, &v, None, dir.path()),
        ["/values/page: required value missing"]
    );
}

#[test]
fn template_rules() {
    let two = check_template(&spec("templates/invalid/blocks-two.json"));
    assert!(two
        .iter()
        .any(|i| i.message == "at most one blocks option is allowed"));
    let with_size = |change: &dyn Fn(&mut Value)| {
        let mut t = spec("templates/valid/blocks.json");
        change(&mut t["options"][1]);
        let issues = check_template(&t).into_iter();
        issues.map(|i| (i.path, i.message)).collect::<Vec<_>>()
    };
    assert_eq!(
        with_size(&|o| o["choices"][0]["id"] = json!("large")),
        [
            (
                "/options/1/default".into(),
                "default is not one of the choices".into()
            ),
            (
                "/options/1/choices/0/id".into(),
                "not a window size blocks can be arranged for".into()
            )
        ]
    );
    assert_eq!(
        with_size(&|o| {
            o.as_object_mut().unwrap().remove("default");
        }),
        [("/options/1".into(), "needs a default".into())]
    );
}

#[test]
fn window_size_says_which_arrangement_is_built() {
    let mut t = spec("templates/valid/blocks.json");
    let dir = tempfile::tempdir().unwrap();
    for (chosen, built) in [
        (None, "large"),
        (Some("standard"), "large"),
        (Some("wide"), "large"),
        (Some("compact"), "compact"),
        (Some("mini"), "mini"),
    ] {
        let mut v = look(json!({}), json!({}));
        if let Some(c) = chosen {
            v["windowSize"] = json!(c);
        }
        assert_eq!(
            found(&t, &v, None, dir.path()),
            [format!(
                "/values/page/sizes/{built}: required value missing"
            )],
            "{chosen:?}"
        );
        v["page"]["sizes"][built] = large()["large"].clone();
        assert_eq!(found(&t, &v, None, dir.path()), [""; 0], "{chosen:?}");
    }
    let mut v = look(json!({}), json!({}));
    for wrong in [json!("huge"), Value::Null] {
        v["windowSize"] = wrong;
        assert_eq!(
            found(&t, &v, None, dir.path()),
            ["/values/windowSize: must be one of the choices"]
        );
    }
    v.as_object_mut().unwrap().remove("windowSize");
    t["options"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o["key"] != "windowSize");
    assert_eq!(
        found(&t, &v, None, dir.path()),
        ["/values/page/sizes/large: required value missing"]
    );
}

#[test]
fn several_games_need_a_game_list() {
    let t = spec("templates/valid/blocks.json");
    let dir = tempfile::tempdir().unwrap();
    let mut v = look(large(), json!({}));
    v["games"] = json!({ "a": {}, "b": {} });
    let want = ["/values/page/sizes/large: needs a Game list: the launcher has several games"];
    assert_eq!(found(&t, &v, None, dir.path()), want);
    assert_eq!(found(&t, &v, Some(&["a", "b"]), dir.path()), want);
}

#[test]
fn pictures_are_files_next_to_the_config() {
    let mut t = spec("templates/valid/blocks.json");
    t["sdk"] = json!("*");
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, v: &Value| {
        std::fs::write(dir.path().join(name), v.to_string()).unwrap();
    };
    write("template.json", &t);
    image::RgbImage::new(64, 32)
        .save(dir.path().join("logo.png"))
        .unwrap();
    let blocks = |file: &str| json!({ "l": { "type": "logo", "settings": { "source": "own", "picture": file } } });
    let config = |file: &str| {
        json!({
            "template": { "id": t["id"], "version": t["version"] },
            "values": look(large(), blocks(file)),
            "system": {
                "cdn": "https://cdn.example.com",
                "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                            "exe": "game.exe", "installDir": "Game" }],
                "launcher": { "project": "p1", "channel": "stable" }
            }
        })
    };
    write("config.json", &config("logo.png"));
    let r = resolve(dir.path(), &dir.path().join("config.json")).unwrap();
    assert!(r.image_paths["page/l/picture"].ends_with("logo.png"));
    assert_eq!(r.values["page"]["start"], "hero");

    write("config.json", &config("gone.png"));
    let issues = resolve(dir.path(), &dir.path().join("config.json")).unwrap_err();
    assert_eq!(
        issues.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(),
        ["/values/page/blocks/l/settings/picture"]
    );
}
