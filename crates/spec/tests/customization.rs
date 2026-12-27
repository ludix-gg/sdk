//! The customization option types (theme, palette, font, media, position, sections, widgets) and `unsupported`:
//! the template rules beyond the schema (shared fixtures in `spec/templates/`) and the value checks, with the
//! contract's exact paths and messages.

use image::{ImageFormat, RgbImage};
use ludix_spec::template::{check_template, check_values, resolve, Issue, Source};
use serde_json::{json, Value};
use std::path::Path;

fn fixture(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/templates")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn pm(issues: &[Issue]) -> Vec<(String, String)> {
    issues
        .iter()
        .map(|i| (i.path.clone(), i.message.clone()))
        .collect()
}

fn one(path: &str, message: &str) -> Vec<(String, String)> {
    vec![(path.to_string(), message.to_string())]
}

// ---- template rules ----

#[test]
fn customization_fixture_is_valid() {
    assert_eq!(
        pm(&check_template(&fixture("valid/customization.json"))),
        []
    );
}

#[test]
fn template_rule_fixtures() {
    for (name, path, message) in [
        (
            "theme-default-not-in-modes",
            "/options/0/default",
            "default is not one of the modes",
        ),
        (
            "theme-two",
            "/options/1",
            "at most one theme option is allowed",
        ),
        (
            "palette-duplicate-role",
            "/options/0/roles/1/id",
            "duplicate colour id",
        ),
        (
            "palette-duplicate-preset",
            "/options/0/presets/1/id",
            "duplicate preset id",
        ),
        (
            "palette-preset-missing-colour",
            "/options/0/presets/0/light",
            "preset must set every colour",
        ),
        (
            "palette-preset-unknown-colour",
            "/options/0/presets/0/dark/glow",
            "unknown colour",
        ),
        (
            "palette-two",
            "/options/1",
            "at most one palette option is allowed",
        ),
        ("font-unknown", "/options/0/fonts/1", "unknown font"),
        (
            "font-without-default",
            "/options/0",
            "needs a default (only a game's own font may go without)",
        ),
        (
            "font-default-not-in-fonts",
            "/options/0/default",
            "default is not one of the fonts",
        ),
        (
            "position-default",
            "/options/0/default",
            "default is not one of the positions",
        ),
        (
            "sections-duplicate-id",
            "/options/0/sections/1/id",
            "duplicate section id",
        ),
        (
            "sections-two",
            "/options/1",
            "at most one sections option is allowed",
        ),
        (
            "widgets-duplicate-slot",
            "/options/0/slots/1/id",
            "duplicate slot id",
        ),
        (
            "widgets-two",
            "/options/1",
            "at most one widgets option is allowed",
        ),
        (
            "unsupported-duplicate",
            "/unsupported/1/feature",
            "duplicate feature",
        ),
        (
            "unsupported-has-option",
            "/unsupported/1/feature",
            "template has this option",
        ),
    ] {
        let issues = check_template(&fixture(&format!("invalid/{name}.json")));
        assert_eq!(pm(&issues), one(path, message), "{name}");
        assert!(
            issues.iter().all(|i| i.source == Source::Template),
            "{name}"
        );
    }
}

#[test]
fn a_games_own_font_may_have_no_default() {
    let t = fixture("valid/pergame-own-font.json");
    assert_eq!(pm(&check_template(&t)), []);
}

#[test]
fn top_level_only_types_are_refused_per_game_by_the_schema() {
    for t in ["theme", "palette", "sections"] {
        let issues = check_template(&fixture(&format!("invalid/pergame-{t}.json")));
        assert!(!issues.is_empty(), "{t}");
        assert!(
            issues.iter().all(|i| i.path.starts_with("/options/0")),
            "{t}: {issues:?}"
        );
    }
}

#[test]
fn widgets_at_most_one_per_game_item() {
    let mut t = fixture("valid/customization.json");
    let w = json!({ "key": "widgets", "type": "widgets", "label": "W", "kinds": ["trailer"],
        "slots": [{ "id": "side", "label": "Side" }], "max": 1 });
    let mut w2 = w.clone();
    w2["key"] = json!("more");
    t["options"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "key": "games", "type": "perGame", "label": "Games",
        "item": [w, w2] }));
    // One top-level widgets option and one per game is fine; two in the item is not.
    let n = t["options"].as_array().unwrap().len() - 1;
    assert_eq!(
        pm(&check_template(&t)),
        one(
            &format!("/options/{n}/item/1"),
            "at most one widgets option is allowed"
        )
    );
}

#[test]
fn unsupported_feature_maps_to_its_standard_key() {
    for (feature, key) in [
        ("theme", "theme"),
        ("palette", "palette"),
        ("titleFont", "titleFont"),
        ("bodyFont", "bodyFont"),
        ("background", "background"),
        ("logoPosition", "logoPosition"),
        ("sections", "sections"),
        ("navigation", "navigation"),
        ("splash", "splashImage"),
        ("windowShape", "windowShape"),
        ("windowSize", "windowSize"),
        ("widgets", "widgets"),
    ] {
        let mut t = fixture("valid/customization.json");
        t["unsupported"] = json!([{ "feature": feature, "reason": "No." }]);
        let opts = t["options"].as_array_mut().unwrap();
        if !opts.iter().any(|o| o["key"] == key) {
            // The fixture leaves windowSize out (it lists it as unsupported).
            opts.push(json!({ "key": key, "type": "select", "label": "Size",
                "choices": [{ "id": "mini", "label": "Mini" }, { "id": "large", "label": "Large" }] }));
        }
        assert_eq!(
            pm(&check_template(&t)),
            one("/unsupported/0/feature", "template has this option"),
            "{feature}"
        );
        t["options"]
            .as_array_mut()
            .unwrap()
            .retain(|o| o["key"] != key);
        assert_eq!(pm(&check_template(&t)), [], "{feature} without {key}");
    }
}

#[test]
fn palette_preset_missing_in_both_modes_reports_both() {
    let mut t = fixture("valid/customization.json");
    let p = t["options"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["type"] == "palette")
        .unwrap();
    p["presets"][0]["dark"]
        .as_object_mut()
        .unwrap()
        .remove("foreground");
    p["presets"][0]["light"]
        .as_object_mut()
        .unwrap()
        .remove("mutedForeground");
    let got: Vec<String> = check_template(&t).into_iter().map(|i| i.path).collect();
    assert_eq!(
        got,
        ["/options/3/presets/0/dark", "/options/3/presets/0/light"]
    );
}

// ---- values ----

/// The customization fixture with `values` (serverName and appIcon filled in) checked in a temp dir.
fn values_in(extra: Value, files: &[(&str, &[u8])]) -> Vec<(String, String)> {
    let dir = tempfile::tempdir().unwrap();
    RgbImage::from_pixel(256, 256, image::Rgb([1, 2, 3]))
        .save_with_format(dir.path().join("icon.png"), ImageFormat::Png)
        .unwrap();
    for (name, bytes) in files {
        std::fs::write(dir.path().join(name), bytes).unwrap();
    }
    let mut values = json!({ "serverName": "My Server", "appIcon": "icon.png" });
    for (k, v) in extra.as_object().unwrap() {
        values[k] = v.clone();
    }
    pm(&check_values(
        &fixture("valid/customization.json"),
        &values,
        None,
        dir.path(),
    ))
}

fn val(key: &str, v: Value) -> Vec<(String, String)> {
    values_in(json!({ key: v }), &[])
}

#[test]
fn choice_like_values() {
    assert_eq!(val("theme", json!("light")), []);
    assert_eq!(val("titleFont", json!("pixel")), []);
    assert_eq!(val("logoPosition", json!("center")), []);
    for (key, bad) in [
        ("theme", json!("sepia")),
        ("theme", json!(1)),
        ("titleFont", json!("heebo")),
        ("bodyFont", json!(null)),
        ("logoPosition", json!("bottom")),
    ] {
        assert_eq!(
            val(key, bad.clone()),
            one(&format!("/values/{key}"), "must be one of the choices"),
            "{key} {bad}"
        );
    }
}

#[test]
fn palette_values() {
    assert_eq!(val("palette", json!({})), []);
    assert_eq!(
        val("palette", json!({ "dark": { "background": "#000000" } })),
        []
    );
    assert_eq!(
        val(
            "palette",
            json!({ "dark": {}, "light": { "foreground": "#ABCDEF", "border": "#123456" } })
        ),
        []
    );
    for bad in [
        json!("#000000"),
        json!([]),
        json!({ "dim": {} }),
        json!(null),
    ] {
        assert_eq!(
            val("palette", bad.clone()),
            one("/values/palette", "must be a palette: {dark, light}"),
            "{bad}"
        );
    }
    assert_eq!(
        val("palette", json!({ "light": ["#000000"] })),
        one("/values/palette/light", "must be an object of colours")
    );
    assert_eq!(
        val("palette", json!({ "dark": { "glow": "#000000" } })),
        one("/values/palette/dark/glow", "unknown colour")
    );
    assert_eq!(
        val("palette", json!({ "dark": { "a/b": "#000000" } })),
        one("/values/palette/dark/a~1b", "unknown colour")
    );
    assert_eq!(
        val("palette", json!({ "dark": { "foreground": "red" } })),
        one(
            "/values/palette/dark/foreground",
            "must be a #rrggbb colour"
        )
    );
}

fn sec(order: &[(&str, bool)]) -> Value {
    Value::Array(
        order
            .iter()
            .map(|(id, visible)| json!({ "id": id, "visible": visible }))
            .collect(),
    )
}

const DECLARED: [&str; 5] = ["welcome", "play", "news", "changelog", "widgets"];

#[test]
fn sections_values() {
    let all = |v: bool| -> Vec<(&str, bool)> { DECLARED.iter().map(|id| (*id, v)).collect() };
    assert_eq!(val("sections", sec(&all(true))), []);
    // Hide some, reorder the movable ones around the fixed `play` (index 1).
    assert_eq!(
        val(
            "sections",
            sec(&[
                ("news", false),
                ("play", true),
                ("widgets", true),
                ("welcome", false),
                ("changelog", true)
            ])
        ),
        []
    );
    assert_eq!(
        val("sections", json!({})),
        one("/values/sections", "must be a list of sections")
    );
    let mut v = sec(&all(true));
    v[2] = json!({ "id": "news" });
    assert_eq!(
        val("sections", v),
        one("/values/sections/2", "must be a section: {id, visible}")
    );
    let mut v = sec(&all(true));
    v[2] = json!({ "id": "news", "visible": "yes" });
    assert_eq!(
        val("sections", v),
        one("/values/sections/2", "must be a section: {id, visible}")
    );
    let mut v = sec(&all(true));
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "store", "visible": true }));
    assert_eq!(
        val("sections", v),
        one("/values/sections/5/id", "unknown section")
    );
    let mut v = sec(&all(true));
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "news", "visible": true }));
    assert_eq!(
        val("sections", v),
        one("/values/sections/5/id", "section listed twice")
    );
    let mut v = sec(&all(true));
    v.as_array_mut().unwrap().remove(3);
    assert_eq!(
        val("sections", v),
        one("/values/sections", "missing section: changelog")
    );
    let mut v = sec(&all(true));
    v[1]["visible"] = json!(false);
    assert_eq!(
        val("sections", v),
        one("/values/sections/1/visible", "this section can't be hidden")
    );
    assert_eq!(
        val(
            "sections",
            sec(&[
                ("play", true),
                ("welcome", true),
                ("news", true),
                ("changelog", true),
                ("widgets", true)
            ])
        ),
        one("/values/sections/0/id", "this section can't be moved")
    );
}

#[test]
fn a_move_is_held_back_while_the_list_has_other_problems() {
    let moved = [
        ("play", true),
        ("welcome", true),
        ("news", true),
        ("changelog", true),
    ];
    // `widgets` is missing: only that is reported, not the move of the fixed `play`.
    assert_eq!(
        val("sections", sec(&moved)),
        one("/values/sections", "missing section: widgets")
    );
    let mut v = sec(&moved);
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "store", "visible": true }));
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "widgets", "visible": true }));
    assert_eq!(
        val("sections", v),
        one("/values/sections/4/id", "unknown section")
    );
    let mut v = sec(&moved);
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "news", "visible": true }));
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "widgets", "visible": true }));
    assert_eq!(
        val("sections", v),
        one("/values/sections/4/id", "section listed twice")
    );
    let mut v = sec(&moved);
    v.as_array_mut().unwrap().push(json!({ "id": "widgets" }));
    assert_eq!(
        val("sections", v),
        one("/values/sections/4", "must be a section: {id, visible}")
    );
    // A hidden fixed section is no reason to hold the move back.
    let mut v = sec(&moved);
    v[0]["visible"] = json!(false);
    v.as_array_mut()
        .unwrap()
        .push(json!({ "id": "widgets", "visible": true }));
    assert_eq!(
        val("sections", v),
        vec![
            (
                "/values/sections/0/visible".to_string(),
                "this section can't be hidden".to_string()
            ),
            (
                "/values/sections/0/id".to_string(),
                "this section can't be moved".to_string()
            ),
        ]
    );
}

fn wid(list: Value) -> Vec<(String, String)> {
    val("widgets", list)
}

#[test]
fn widgets_accepted() {
    assert_eq!(
        wid(json!([
            { "kind": "serverStatus", "slot": "side", "label": "Status" },
            { "kind": "countdown", "slot": "bottom", "title": "Season 3", "at": "2027-02-28T18:30:00Z",
              "done": "Live now", "hideWhenEnded": true },
            { "kind": "discord", "slot": "side", "invite": "https://discord.gg/abc-DEF9", "serverId": "123456789012345678",
              "label": "Join us" },
            { "kind": "trailer", "slot": "bottom", "url": "https://example.com/trailer", "title": "Trailer" }
        ])),
        []
    );
    assert_eq!(
        wid(json!([
            { "kind": "playerCount", "slot": "side" },
            { "kind": "discord", "slot": "side", "invite": "https://discord.com/invite/xy" },
            { "kind": "countdown", "slot": "side", "title": "Leap", "at": "2028-02-29T23:59:59Z" }
        ])),
        []
    );
}

#[test]
fn widgets_common_rules() {
    assert_eq!(
        wid(json!({})),
        one("/values/widgets", "must be a list of widgets")
    );
    let w = json!({ "kind": "playerCount", "slot": "side" });
    assert_eq!(
        wid(json!([w, w, w, w, w])),
        one("/values/widgets", "at most 4 widgets")
    );
    assert_eq!(
        wid(json!(["x"])),
        one("/values/widgets/0", "must be a widget")
    );
    assert_eq!(
        wid(json!([{ "kind": "weather", "slot": "side" }])),
        one("/values/widgets/0/kind", "unknown widget kind")
    );
    assert_eq!(
        wid(json!([{ "slot": "side" }])),
        one("/values/widgets/0/kind", "unknown widget kind")
    );
    assert_eq!(
        wid(json!([{ "kind": "playerCount", "slot": "top" }])),
        one("/values/widgets/0/slot", "unknown slot")
    );
    assert_eq!(
        wid(json!([{ "kind": "playerCount" }])),
        one("/values/widgets/0/slot", "required field missing")
    );
    assert_eq!(
        wid(json!([{ "kind": "playerCount", "slot": "side", "title": "x" }])),
        one("/values/widgets/0/title", "unknown field")
    );
}

#[test]
fn widget_kind_not_offered_by_the_option() {
    let mut t = fixture("valid/customization.json");
    let w = t["options"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["type"] == "widgets")
        .unwrap();
    w["kinds"] = json!(["trailer"]);
    let dir = tempfile::tempdir().unwrap();
    let issues = check_values(
        &t,
        &json!({ "widgets": [{ "kind": "playerCount", "slot": "side" }] }),
        None,
        dir.path(),
    );
    assert!(pm(&issues).contains(&(
        "/values/widgets/0/kind".to_string(),
        "unknown widget kind".to_string()
    )));
}

fn w1(v: Value) -> Vec<(String, String)> {
    wid(json!([v]))
}

#[test]
fn widget_text_fields() {
    let p = "/values/widgets/0";
    assert_eq!(
        w1(json!({ "kind": "serverStatus", "slot": "side", "label": "x".repeat(41) })),
        one(
            &format!("{p}/label"),
            "must be a string of at most 40 characters"
        )
    );
    assert_eq!(
        w1(json!({ "kind": "serverStatus", "slot": "side", "label": "é".repeat(40) })),
        []
    );
    assert_eq!(
        w1(
            json!({ "kind": "discord", "slot": "side", "invite": "https://discord.gg/ab", "label": 3 })
        ),
        one(
            &format!("{p}/label"),
            "must be a string of at most 40 characters"
        )
    );
    let cd = |extra: Value| {
        let mut v = json!({ "kind": "countdown", "slot": "side", "title": "T", "at": "2027-01-01T00:00:00Z" });
        for (k, x) in extra.as_object().unwrap() {
            if x.is_null() {
                v.as_object_mut().unwrap().remove(k);
            } else {
                v[k] = x.clone();
            }
        }
        w1(v)
    };
    assert_eq!(
        cd(json!({ "title": null })),
        one(&format!("{p}/title"), "required field missing")
    );
    assert_eq!(
        cd(json!({ "title": "  " })),
        one(&format!("{p}/title"), "required value is empty")
    );
    assert_eq!(
        cd(json!({ "title": "x".repeat(61) })),
        one(
            &format!("{p}/title"),
            "must be a string of at most 60 characters"
        )
    );
    assert_eq!(
        cd(json!({ "done": "x".repeat(61) })),
        one(
            &format!("{p}/done"),
            "must be a string of at most 60 characters"
        )
    );
    assert_eq!(cd(json!({ "hideWhenEnded": false })), []);
    assert_eq!(
        cd(json!({ "hideWhenEnded": "yes" })),
        one(&format!("{p}/hideWhenEnded"), "must be a boolean")
    );
    assert_eq!(
        cd(json!({ "at": null })),
        one(&format!("{p}/at"), "required field missing")
    );
    for bad in [
        "2027-01-01 00:00:00Z",
        "2027-01-01T00:00:00",
        "2027-01-01T00:00:00+02:00",
        "2027-01-01T00:00:00.000Z",
        "2027-13-01T00:00:00Z",
        "2027-00-10T00:00:00Z",
        "2027-02-29T00:00:00Z",
        "2100-02-29T00:00:00Z",
        "2027-04-31T00:00:00Z",
        "2027-01-00T00:00:00Z",
        "2027-01-01T24:00:00Z",
        "2027-01-01T23:60:00Z",
        "2027-01-01T23:59:60Z",
        "2027-01-01T00:00:00Z\n",
    ] {
        assert_eq!(
            cd(json!({ "at": bad })),
            one(&format!("{p}/at"), "must be a date and time in UTC"),
            "{bad:?}"
        );
    }
    assert_eq!(
        cd(json!({ "at": 5 })),
        one(&format!("{p}/at"), "must be a date and time in UTC")
    );
    assert_eq!(
        cd(json!({ "at": "0000-01-01T00:00:00Z" })),
        one(&format!("{p}/at"), "must be a date and time in UTC")
    );
    for ok in [
        "2000-02-29T12:00:00Z",
        "2027-12-31T23:59:59Z",
        "0001-01-01T00:00:00Z",
    ] {
        assert_eq!(cd(json!({ "at": ok })), [], "{ok}");
    }
}

#[test]
fn widget_discord_and_trailer() {
    let p = "/values/widgets/0";
    let dc = |invite: Value, server: Option<&str>| {
        let mut v = json!({ "kind": "discord", "slot": "side", "invite": invite });
        if invite.is_null() {
            v.as_object_mut().unwrap().remove("invite");
        }
        if let Some(s) = server {
            v["serverId"] = json!(s);
        }
        w1(v)
    };
    assert_eq!(
        dc(Value::Null, None),
        one(&format!("{p}/invite"), "required field missing")
    );
    for bad in [
        "http://discord.gg/abc",
        "https://discord.gg/a",
        "https://discord.gg/abc/def",
        "https://discord.gg/abc?x=1",
        "https://discord.com/abc",
        "https://discordapp.com/invite/abc",
        "https://evil.example/discord.gg/abc",
        "https://discord.gg/abc_def",
    ] {
        assert_eq!(
            dc(json!(bad), None),
            one(&format!("{p}/invite"), "must be a Discord invite link"),
            "{bad}"
        );
    }
    let ok = json!("https://discord.gg/abc");
    assert_eq!(dc(ok.clone(), Some("12345678901234567")), []);
    assert_eq!(dc(ok.clone(), Some("12345678901234567890")), []);
    for bad in [
        "1234567890123456",
        "123456789012345678901",
        "12345678901234567a",
        "",
    ] {
        assert_eq!(
            dc(ok.clone(), Some(bad)),
            one(&format!("{p}/serverId"), "must be a Discord server ID"),
            "{bad}"
        );
    }
    let tr = |url: Value| w1(json!({ "kind": "trailer", "slot": "side", "url": url }));
    for ok in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://youtu.be/dQw4w9WgXcQ",
        "https://vimeo.com/76979871",
        "https://cdn.example.com/t.mp4",
    ] {
        assert_eq!(tr(json!(ok)), [], "{ok}");
    }
    for bad in [
        json!("http://youtu.be/x"),
        json!("HTTPS://x"),
        json!("javascript:alert(1)"),
        json!("https://x y"),
        json!(1),
    ] {
        assert_eq!(
            tr(bad.clone()),
            one(&format!("{p}/url"), "must be an https link"),
            "{bad}"
        );
    }
    assert_eq!(
        w1(json!({ "kind": "trailer", "slot": "side" })),
        one(&format!("{p}/url"), "required field missing")
    );
}

// ---- media ----

const MP4: &[u8] = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2";
const WEBM: &[u8] = b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\xf7\x81\x01";

fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbImage::from_pixel(w, h, image::Rgb([9, 9, 9]))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn media_values() {
    let png = png_bytes(1280, 720);
    for (name, bytes) in [
        ("bg.mp4", MP4),
        ("bg.webm", WEBM),
        ("bg.png", png.as_slice()),
    ] {
        assert_eq!(
            values_in(json!({ "background": name }), &[(name, bytes)]),
            [],
            "{name}"
        );
    }
    // Pictures keep the picture rules; videos don't have dimensions.
    let small = png_bytes(64, 64);
    assert_eq!(
        values_in(json!({ "background": "s.png" }), &[("s.png", &small)]),
        vec![
            (
                "/values/background".to_string(),
                "image is narrower than minWidth 1280 (64x64)".to_string()
            ),
            (
                "/values/background".to_string(),
                "image is shorter than minHeight 720 (64x64)".to_string()
            ),
        ]
    );
    assert_eq!(
        values_in(
            json!({ "background": "x.bin" }),
            &[("x.bin", b"GIF89a.......")]
        ),
        one(
            "/values/background",
            "not a supported picture or video (accepted: png, jpeg, webp, mp4, webm)"
        )
    );
    // Other ISO base media files (AVIF, HEIC, QuickTime, 3GP) share `ftyp`; only mp4 brands count.
    for brand in ["avif", "heic", "qt  ", "3gp4"] {
        let mut bytes = b"\0\0\0\x18ftyp".to_vec();
        bytes.extend_from_slice(brand.as_bytes());
        bytes.extend_from_slice(b"\0\0\0\0mif1");
        assert_eq!(
            values_in(json!({ "background": "x.bin" }), &[("x.bin", &bytes)]),
            one(
                "/values/background",
                "not a supported picture or video (accepted: png, jpeg, webp, mp4, webm)"
            ),
            "{brand}"
        );
    }
    for brand in ["mp42", "M4V ", "dash"] {
        let mut bytes = b"\0\0\0\x18ftyp".to_vec();
        bytes.extend_from_slice(brand.as_bytes());
        assert_eq!(
            values_in(json!({ "background": "v.mp4" }), &[("v.mp4", &bytes)]),
            [],
            "{brand}"
        );
    }
    assert_eq!(
        values_in(json!({ "background": "../x.mp4" }), &[]),
        one(
            "/values/background",
            "path must stay inside the config file's folder"
        )
    );
    assert_eq!(
        values_in(json!({ "background": "gone.mp4" }), &[]),
        one("/values/background", "file not found: gone.mp4")
    );
}

#[test]
fn media_formats_and_size() {
    let mut t = fixture("valid/customization.json");
    t["options"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o["key"] != "appIcon");
    let opt = t["options"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["type"] == "media")
        .unwrap();
    opt["formats"] = json!(["png", "jpeg"]);
    opt["maxBytes"] = json!(30);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("v.mp4"), MP4).unwrap();
    std::fs::write(dir.path().join("big.webm"), [WEBM, &[0u8; 40]].concat()).unwrap();
    let check = |file: &str| {
        pm(&check_values(
            &t,
            &json!({ "background": file }),
            None,
            dir.path(),
        ))
    };
    assert_eq!(
        check("v.mp4"),
        one("/values/background", "is a mp4 video; accepted: png, jpeg")
    );
    assert_eq!(
        check("big.webm"),
        one(
            "/values/background",
            "file is 53 bytes, over the limit of 30 bytes"
        )
    );
    let only_video = {
        let mut t = t.clone();
        let o = t["options"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["type"] == "media")
            .unwrap();
        o["formats"] = json!(["webm"]);
        o["maxBytes"] = json!(1000);
        t
    };
    let issues = check_values(
        &only_video,
        &json!({ "background": "v.mp4" }),
        None,
        dir.path(),
    );
    assert_eq!(
        pm(&issues),
        one("/values/background", "is a mp4 video; accepted: webm")
    );
}

#[test]
fn media_files_are_copied_like_images() {
    let root = tempfile::tempdir().unwrap();
    let (tpl, cfg) = (root.path().join("tpl"), root.path().join("cfg"));
    std::fs::create_dir_all(&tpl).unwrap();
    std::fs::create_dir_all(cfg.join("media")).unwrap();
    std::fs::write(
        tpl.join("template.json"),
        fixture("valid/customization.json").to_string(),
    )
    .unwrap();
    RgbImage::from_pixel(256, 256, image::Rgb([1, 2, 3]))
        .save_with_format(cfg.join("icon.png"), ImageFormat::Png)
        .unwrap();
    std::fs::write(cfg.join("media/bg.webm"), WEBM).unwrap();
    let config = json!({
        "template": { "id": "custom", "version": "1.3.0" },
        "values": { "serverName": "My Server", "appIcon": "icon.png", "background": "media/bg.webm" },
        "system": {
            "cdn": "https://cdn.example.com",
            "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                        "exe": "game.exe", "installDir": "Game" }],
            "launcher": { "project": "p1", "channel": "stable" }
        }
    });
    std::fs::write(cfg.join("config.json"), config.to_string()).unwrap();
    let res = resolve(&tpl, &cfg.join("config.json")).unwrap();
    assert!(res.image_paths["background"].ends_with("bg.webm"));
    assert_eq!(res.values["theme"], "system");
    assert_eq!(res.values["titleFont"], "fantasy");
}

#[test]
fn per_game_media_files_are_copied_like_images() {
    let root = tempfile::tempdir().unwrap();
    let (tpl, cfg) = (root.path().join("tpl"), root.path().join("cfg"));
    std::fs::create_dir_all(&tpl).unwrap();
    std::fs::create_dir_all(cfg.join("main")).unwrap();
    let mut t = fixture("valid/customization.json");
    t["options"].as_array_mut().unwrap().push(json!({ "key": "games", "type": "perGame", "label": "Games", "item": [
        { "key": "clip", "type": "media", "label": "Clip", "formats": ["mp4", "png"], "maxBytes": 100000 }
    ]}));
    std::fs::write(tpl.join("template.json"), t.to_string()).unwrap();
    RgbImage::from_pixel(256, 256, image::Rgb([1, 2, 3]))
        .save_with_format(cfg.join("icon.png"), ImageFormat::Png)
        .unwrap();
    std::fs::write(cfg.join("main/clip.mp4"), MP4).unwrap();
    let config = json!({
        "template": { "id": "custom", "version": "1.3.0" },
        "values": { "serverName": "My Server", "appIcon": "icon.png",
                    "games": { "main": { "clip": "main/clip.mp4" } } },
        "system": {
            "cdn": "https://cdn.example.com",
            "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                        "exe": "game.exe", "installDir": "Game" }],
            "launcher": { "project": "p1", "channel": "stable" }
        }
    });
    std::fs::write(cfg.join("config.json"), config.to_string()).unwrap();
    let res = resolve(&tpl, &cfg.join("config.json")).unwrap();
    let full = &res.image_paths["games/main/clip"];
    assert!(
        full.is_absolute() && full.ends_with("main/clip.mp4"),
        "{full:?}"
    );
}

#[test]
fn per_game_font_position_widgets_media() {
    let mut t = fixture("valid/customization.json");
    t["options"].as_array_mut().unwrap().push(json!({ "key": "games", "type": "perGame", "label": "Games", "item": [
        { "key": "font", "type": "font", "label": "Font", "fonts": ["fantasy", "scifi"], "default": "fantasy" },
        { "key": "spot", "type": "position", "label": "Spot", "positions": ["left", "right"], "default": "left" },
        { "key": "clip", "type": "media", "label": "Clip", "formats": ["mp4"], "maxBytes": 1000 },
        { "key": "widgets", "type": "widgets", "label": "W", "kinds": ["trailer"],
          "slots": [{ "id": "side", "label": "Side" }], "max": 1 }
    ]}));
    assert_eq!(pm(&check_template(&t)), []);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("c.webm"), WEBM).unwrap();
    let issues = check_values(
        &t,
        &json!({ "games": { "main": {
            "font": "pixel", "spot": "center", "clip": "c.webm",
            "widgets": [{ "kind": "trailer", "slot": "side", "url": "http://x.example" }]
        } } }),
        Some(&["main"]),
        dir.path(),
    );
    let got = pm(&issues);
    for want in [
        ("/values/games/main/font", "must be one of the choices"),
        ("/values/games/main/spot", "must be one of the choices"),
        ("/values/games/main/clip", "is a webm video; accepted: mp4"),
        ("/values/games/main/widgets/0/url", "must be an https link"),
    ] {
        assert!(
            got.contains(&(want.0.to_string(), want.1.to_string())),
            "{want:?} in {got:?}"
        );
    }
}

/// A value's file name must end in a picture or video extension, whatever its bytes: the build names its copy after
/// the ending, and a `.js` or `.css` copy would be read as code.
#[test]
fn a_media_file_must_be_named_as_media() {
    for name in ["bg.js", "bg.css", "bg.mjs", "bg"] {
        let issues = values_in(json!({ "background": name }), &[(name, MP4)]);
        assert_eq!(issues.len(), 1, "{name}: {issues:?}");
        assert_eq!(issues[0].0, "/values/background");
        assert!(
            issues[0].1.starts_with(
                "the file name must end in .png, .jpg, .jpeg, .webp, .mp4, .m4v, .webm"
            ),
            "{name}: {}",
            issues[0].1
        );
    }
    for name in ["bg.mp4", "BG.MP4", "bg.m4v"] {
        assert_eq!(
            values_in(json!({ "background": name }), &[(name, MP4)]),
            [],
            "{name}"
        );
    }
}
