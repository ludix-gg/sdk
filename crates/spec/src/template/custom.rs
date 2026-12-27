//! The customization option types (`theme`, `palette`, `font`, `position`, `sections`, `widgets`; `media` is in
//! `image.rs`) and the template's `unsupported` list: the template rules beyond the schema and the value checks,
//! with the paths and messages of the customization-options contract (the kit gives the same).

use super::issue::{Issue, Source};
use super::rules::{arr, is_color, is_http_url, s};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// `fonts.json`: the font catalogue a `font` option may offer from.
pub const FONTS_JSON: &str = include_str!("../../schemas/fonts.json");

pub(crate) static FONT_IDS: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(FONTS_JSON).expect("fonts.json is JSON");
    arr(&v, "fonts")
        .iter()
        .map(|f| s(f, "id").to_string())
        .collect()
});

/// An `unsupported` feature and the standard option key that provides it.
const FEATURE_KEYS: [(&str, &str); 12] = [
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
];

static AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z\z").unwrap()
});
static SERVER_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9]{17,20}\z").unwrap());
static INVITE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\Ahttps://(?:discord\.gg/|discord\.com/invite/)[A-Za-z0-9-]{2,32}\z").unwrap()
});

pub(crate) fn pointer_token(t: &str) -> String {
    t.replace('~', "~0").replace('/', "~1")
}

fn push(out: &mut Vec<Issue>, source: Source, path: impl Into<String>, message: impl Into<String>) {
    out.push(Issue::new(source, path, message));
}

/// Reports the second and later uses of an `id` in `items` at `<path>/<field>/<i>/id`.
fn unique_ids(
    out: &mut Vec<Issue>,
    source: Source,
    path: &str,
    items: &[Value],
    field: &str,
    message: &str,
) {
    let mut seen = BTreeSet::new();
    for (i, it) in items.iter().enumerate() {
        if !seen.insert(s(it, "id")) {
            push(out, source, format!("{path}/{field}/{i}/id"), message);
        }
    }
}

fn default_in(out: &mut Vec<Issue>, source: Source, path: &str, o: &Value, list: &str, word: &str) {
    if !arr(o, list).iter().any(|c| Some(c) == o.get("default")) {
        push(
            out,
            source,
            format!("{path}/default"),
            format!("default is not one of the {word}"),
        );
    }
}

/// The rules beyond the schema for one option of a new type at `path` (template side). The at-most-one rules are
/// counted by the caller, per options level.
pub(crate) fn check_option(out: &mut Vec<Issue>, source: Source, path: &str, o: &Value) {
    match s(o, "type") {
        "theme" => default_in(out, source, path, o, "modes", "modes"),
        "position" => default_in(out, source, path, o, "positions", "positions"),
        "font" => {
            for (i, f) in arr(o, "fonts").iter().enumerate() {
                if !f.as_str().is_some_and(|f| FONT_IDS.contains(f)) {
                    push(out, source, format!("{path}/fonts/{i}"), "unknown font");
                }
            }
            if o.get("default").is_some() {
                default_in(out, source, path, o, "fonts", "fonts");
            } else if !path.contains("/item/") {
                push(
                    out,
                    source,
                    path,
                    "needs a default (only a game's own font may go without)",
                );
            }
        }
        "palette" => {
            let roles = arr(o, "roles");
            unique_ids(out, source, path, roles, "roles", "duplicate colour id");
            let presets = arr(o, "presets");
            unique_ids(out, source, path, presets, "presets", "duplicate preset id");
            let declared: BTreeSet<&str> = roles.iter().map(|r| s(r, "id")).collect();
            for (i, preset) in presets.iter().enumerate() {
                for mode in ["dark", "light"] {
                    let mp = format!("{path}/presets/{i}/{mode}");
                    let set = preset.get(mode).and_then(Value::as_object);
                    if !declared
                        .iter()
                        .all(|r| set.is_some_and(|m| m.contains_key(*r)))
                    {
                        push(out, source, mp.clone(), "preset must set every colour");
                    }
                    for role in set.into_iter().flat_map(|m| m.keys()) {
                        if !declared.contains(role.as_str()) {
                            push(
                                out,
                                source,
                                format!("{mp}/{}", pointer_token(role)),
                                "unknown colour",
                            );
                        }
                    }
                }
            }
        }
        "sections" => unique_ids(
            out,
            source,
            path,
            arr(o, "sections"),
            "sections",
            "duplicate section id",
        ),
        "widgets" => unique_ids(
            out,
            source,
            path,
            arr(o, "slots"),
            "slots",
            "duplicate slot id",
        ),
        _ => {}
    }
}

/// The types of which an options level may hold at most one.
pub(crate) const AT_MOST_ONE: [&str; 5] = ["theme", "palette", "sections", "widgets", "blocks"];

/// The template's `unsupported` list: features unique, none whose standard option the template has.
pub(crate) fn check_unsupported(out: &mut Vec<Issue>, template: &Value) {
    let keys: BTreeSet<&str> = arr(template, "options")
        .iter()
        .map(|o| s(o, "key"))
        .collect();
    let mut seen = BTreeSet::new();
    for (i, u) in arr(template, "unsupported").iter().enumerate() {
        let feature = s(u, "feature");
        let p = format!("/unsupported/{i}/feature");
        if !seen.insert(feature) {
            push(out, Source::Template, p, "duplicate feature");
        } else if FEATURE_KEYS
            .iter()
            .any(|(f, k)| *f == feature && keys.contains(k))
        {
            push(out, Source::Template, p, "template has this option");
        }
    }
}

// ---- values ----

/// A `palette` value: `{dark?: {<role>: "#rrggbb"}, light?: {...}}`.
pub(crate) fn check_palette_value(out: &mut Vec<Issue>, path: &str, opt: &Value, v: &Value) {
    let src = Source::Config;
    let Some(obj) = v
        .as_object()
        .filter(|o| o.keys().all(|k| k == "dark" || k == "light"))
    else {
        push(out, src, path, "must be a palette: {dark, light}");
        return;
    };
    let declared: BTreeSet<&str> = arr(opt, "roles").iter().map(|r| s(r, "id")).collect();
    for (mode, colours) in obj {
        let mp = format!("{path}/{mode}");
        let Some(colours) = colours.as_object() else {
            push(out, src, mp, "must be an object of colours");
            continue;
        };
        for (role, c) in colours {
            let rp = format!("{mp}/{}", pointer_token(role));
            if !declared.contains(role.as_str()) {
                push(out, src, rp, "unknown colour");
            } else if !is_color(c) {
                push(out, src, rp, "must be a #rrggbb colour");
            }
        }
    }
}

/// A `sections` value: `[{id, visible}]`, every declared id once. Whether a fixed section kept its place is judged
/// only once the list is otherwise right (every id once, all entries well formed), so a missing or extra entry
/// is not also reported as a move.
pub(crate) fn check_sections_value(out: &mut Vec<Issue>, path: &str, opt: &Value, v: &Value) {
    let src = Source::Config;
    let Some(list) = v.as_array() else {
        push(out, src, path, "must be a list of sections");
        return;
    };
    let declared = arr(opt, "sections");
    let index: BTreeMap<&str, usize> = declared
        .iter()
        .enumerate()
        .map(|(i, d)| (s(d, "id"), i))
        .collect();
    let before = out.len();
    let mut seen = BTreeSet::new();
    let mut placed = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let ep = format!("{path}/{i}");
        let well_formed = e
            .as_object()
            .is_some_and(|o| o.len() == 2 && o.get("id").is_some_and(Value::is_string))
            && e.get("visible").is_some_and(Value::is_boolean);
        if !well_formed {
            // A known id still counts as listed, so it isn't also reported missing.
            if let Some(id) = e.get("id").and_then(Value::as_str) {
                if index.contains_key(id) {
                    seen.insert(id);
                }
            }
            push(out, src, ep, "must be a section: {id, visible}");
            continue;
        }
        let id = s(e, "id");
        let Some(&d) = index.get(id) else {
            push(out, src, format!("{ep}/id"), "unknown section");
            continue;
        };
        if !seen.insert(id) {
            push(out, src, format!("{ep}/id"), "section listed twice");
            continue;
        }
        if e["visible"] == false && declared[d].get("hideable") == Some(&Value::Bool(false)) {
            push(
                out,
                src,
                format!("{ep}/visible"),
                "this section can't be hidden",
            );
        }
        placed.push((i, d));
    }
    for d in declared {
        if !seen.contains(s(d, "id")) {
            push(out, src, path, format!("missing section: {}", s(d, "id")));
        }
    }
    let clean = out[before..]
        .iter()
        .all(|x| x.message == "this section can't be hidden");
    if clean {
        for (i, d) in placed {
            if i != d && declared[d].get("movable") == Some(&Value::Bool(false)) {
                push(
                    out,
                    src,
                    format!("{path}/{i}/id"),
                    "this section can't be moved",
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Field {
    Text(usize),
    Bool,
    At,
    ServerId,
    Invite,
    Https,
}

/// The fields of a widget kind besides `kind` and `slot`: `(name, rule, required)`.
fn kind_fields(kind: &str) -> Option<&'static [(&'static str, Field, bool)]> {
    use Field::*;
    Some(match kind {
        "serverStatus" | "playerCount" => &[("label", Text(40), false)],
        "countdown" => &[
            ("title", Text(60), true),
            ("at", At, true),
            ("done", Text(60), false),
            ("hideWhenEnded", Bool, false),
        ],
        "discord" => &[
            ("invite", Invite, true),
            ("serverId", ServerId, false),
            ("label", Text(40), false),
        ],
        "trailer" => &[("url", Https, true), ("title", Text(60), false)],
        _ => return None,
    })
}

/// `YYYY-MM-DDTHH:MM:SSZ` naming a real moment (month 1-12, a day of that month, hour < 24, minute and second < 60).
pub(crate) fn is_utc_date_time(v: &Value) -> bool {
    let Some(c) = v.as_str().and_then(|t| AT.captures(t)) else {
        return false;
    };
    let n = |i: usize| c[i].parse::<u32>().unwrap_or(u32::MAX);
    let (y, mo, d, h, mi, se) = (n(1), n(2), n(3), n(4), n(5), n(6));
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match mo {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    y >= 1 && (1..=days).contains(&d) && h < 24 && mi < 60 && se < 60
}

fn is_https(v: &Value) -> bool {
    is_http_url(v) && v.as_str().is_some_and(|u| u.starts_with("https://"))
}

/// Why `x` breaks `rule`, or `None`.
pub(crate) fn field_problem(rule: Field, x: &Value, required: bool) -> Option<String> {
    match rule {
        Field::Text(n) => match x.as_str() {
            Some(t) if t.chars().count() <= n => {
                (required && t.trim().is_empty()).then(|| "required value is empty".to_string())
            }
            _ => Some(format!("must be a string of at most {n} characters")),
        },
        Field::Bool => (!x.is_boolean()).then(|| "must be a boolean".into()),
        Field::At => (!is_utc_date_time(x)).then(|| "must be a date and time in UTC".into()),
        Field::ServerId => (!x.as_str().is_some_and(|t| SERVER_ID.is_match(t)))
            .then(|| "must be a Discord server ID".into()),
        Field::Invite => (!x.as_str().is_some_and(|t| INVITE.is_match(t)))
            .then(|| "must be a Discord invite link".into()),
        Field::Https => (!is_https(x)).then(|| "must be an https link".into()),
    }
}

/// A `widgets` value: at most `max` widgets, each exactly its kind's fields.
pub(crate) fn check_widgets_value(out: &mut Vec<Issue>, path: &str, opt: &Value, v: &Value) {
    let src = Source::Config;
    let Some(list) = v.as_array() else {
        push(out, src, path, "must be a list of widgets");
        return;
    };
    let max = opt["max"].as_u64().unwrap_or(0) as usize;
    if list.len() > max {
        push(out, src, path, format!("at most {max} widgets"));
    }
    let kinds = arr(opt, "kinds");
    let slots: BTreeSet<&str> = arr(opt, "slots").iter().map(|x| s(x, "id")).collect();
    for (i, w) in list.iter().enumerate() {
        let wp = format!("{path}/{i}");
        let Some(obj) = w.as_object() else {
            push(out, src, wp, "must be a widget");
            continue;
        };
        let fields = match w.get("kind") {
            Some(k) if kinds.contains(k) => kind_fields(s(w, "kind")),
            _ => None,
        };
        let Some(fields) = fields else {
            push(out, src, format!("{wp}/kind"), "unknown widget kind");
            continue;
        };
        for k in obj.keys() {
            if k != "kind" && k != "slot" && !fields.iter().any(|(f, _, _)| f == k) {
                push(
                    out,
                    src,
                    format!("{wp}/{}", pointer_token(k)),
                    "unknown field",
                );
            }
        }
        match w.get("slot") {
            None => push(out, src, format!("{wp}/slot"), "required field missing"),
            Some(x) if !x.as_str().is_some_and(|x| slots.contains(x)) => {
                push(out, src, format!("{wp}/slot"), "unknown slot")
            }
            _ => {}
        }
        for &(name, rule, required) in fields {
            let fp = format!("{wp}/{name}");
            let Some(x) = w.get(name) else {
                if required {
                    push(out, src, fp, "required field missing");
                }
                continue;
            };
            if let Some(m) = field_problem(rule, x, required) {
                push(out, src, fp, m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn font_catalogue_loads() {
        for id in ["fantasy", "scifi", "modern", "heebo", "serif"] {
            assert!(FONT_IDS.contains(id), "{id}");
        }
        assert_eq!(FONT_IDS.len(), 11);
    }

    #[test]
    fn utc_date_times() {
        assert!(is_utc_date_time(&json!("2024-02-29T00:00:00Z")));
        assert!(!is_utc_date_time(&json!("1900-02-29T00:00:00Z")));
        assert!(is_utc_date_time(&json!("2000-02-29T00:00:00Z")));
        assert!(!is_utc_date_time(&json!("0000-01-01T00:00:00Z")));
        assert!(is_utc_date_time(&json!("0001-01-01T00:00:00Z")));
        assert!(!is_utc_date_time(&json!("2027-06-31T00:00:00Z")));
        assert!(!is_utc_date_time(&json!("２０２７-01-01T00:00:00Z")));
    }
}
