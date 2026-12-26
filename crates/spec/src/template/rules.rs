//! The template rules JSON Schema cannot express (the kit's `checkTemplate()` runs the same ones). Callers run them
//! only on a template that passed the schema, so required fields exist; missing ones are treated as empty.

use super::issue::{Issue, Source};
use super::pattern::check_text_pattern;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// Longest URL a value may hold.
pub const MAX_URL_LENGTH: usize = 2048;

static HTTP_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\Ahttps?://\S+\z").unwrap());
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A#[0-9a-fA-F]{6}\z").unwrap());

pub fn is_http_url(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.chars().count() <= MAX_URL_LENGTH && HTTP_URL.is_match(s))
}

pub fn is_color(v: &Value) -> bool {
    v.as_str().is_some_and(|s| COLOR.is_match(s))
}

/// A whole number from `lo` to `hi`. A bool is not a number; a whole float (JSON `90.0`) is, as in JavaScript.
pub(crate) fn whole_in(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64()
        .is_some_and(|n| n.fract() == 0.0 && (lo..=hi).contains(&n))
}

/// Whether `v` is an object with exactly the keys `keys`.
fn exactly(v: &Value, keys: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|o| o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k)))
}

/// A `gradient` value: `{angle, stops: [{color, at}, ...]}`. The same rules and messages as `gradientProblems` in
/// the kit's `gradient.ts`.
pub(crate) fn check_gradient(out: &mut Vec<Issue>, source: Source, path: &str, v: &Value) {
    if !exactly(v, &["angle", "stops"]) {
        push(
            out,
            source,
            path.to_string(),
            "must be a gradient: {angle, stops}",
        );
        return;
    }
    if !whole_in(&v["angle"], 0.0, 359.0) {
        push(
            out,
            source,
            format!("{path}/angle"),
            "must be a whole number of degrees from 0 to 359",
        );
    }
    let Some(stops) = v["stops"].as_array().filter(|s| (2..=4).contains(&s.len())) else {
        push(
            out,
            source,
            format!("{path}/stops"),
            "must have 2 to 4 stops",
        );
        return;
    };
    let mut prev: Option<f64> = None;
    for (i, stop) in stops.iter().enumerate() {
        let sp = format!("{path}/stops/{i}");
        if !exactly(stop, &["color", "at"]) {
            push(out, source, sp, "must be a stop: {color, at}");
            prev = None;
            continue;
        }
        if !is_color(&stop["color"]) {
            push(
                out,
                source,
                format!("{sp}/color"),
                "must be a #rrggbb colour",
            );
        }
        if !whole_in(&stop["at"], 0.0, 100.0) {
            push(
                out,
                source,
                format!("{sp}/at"),
                "must be a whole number from 0 to 100",
            );
            prev = None;
            continue;
        }
        let at = stop["at"].as_f64().expect("checked above");
        if prev.is_some_and(|p| at < p) {
            push(
                out,
                source,
                format!("{sp}/at"),
                "must not be before the previous stop",
            );
        }
        prev = Some(at);
    }
}

/// True when the URL's host is `localhost`, `127.0.0.1`, `[::1]` or a `*.localhost` name.
pub fn is_loopback_url(v: &str) -> bool {
    let Ok(u) = url::Url::parse(v) else {
        return false;
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1") || host.ends_with(".localhost")
}

pub(crate) fn s<'a>(o: &'a Value, k: &str) -> &'a str {
    o.get(k).and_then(Value::as_str).unwrap_or("")
}

pub(crate) fn arr<'a>(o: &'a Value, k: &str) -> &'a [Value] {
    o.get(k)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn push(out: &mut Vec<Issue>, source: Source, path: String, message: &str) {
    out.push(Issue::new(source, path, message));
}

fn check_choices(
    out: &mut Vec<Issue>,
    source: Source,
    path: &str,
    choices: &[Value],
    default: Option<&Value>,
) {
    let mut seen = BTreeSet::new();
    for (i, c) in choices.iter().enumerate() {
        if !seen.insert(s(c, "id").to_string()) {
            push(
                out,
                source,
                format!("{path}/choices/{i}/id"),
                "duplicate choice id",
            );
        }
    }
    if let Some(d) = default.filter(|d| !d.is_null()) {
        if !d.as_str().is_some_and(|d| seen.contains(d)) {
            push(
                out,
                source,
                format!("{path}/default"),
                "default is not one of the choices",
            );
        }
    }
}

/// Rules beyond the schema for launch options. `only` limits to the entries that passed the schema.
pub(crate) fn check_launch_options(
    out: &mut Vec<Issue>,
    source: Source,
    path: &str,
    items: &[Value],
    only: Option<&BTreeSet<usize>>,
) {
    let mut ids = BTreeSet::new();
    for (i, lo) in items.iter().enumerate() {
        if only.is_some_and(|o| !o.contains(&i)) {
            continue;
        }
        let p = format!("{path}/{i}");
        if !ids.insert(s(lo, "id").to_string()) {
            push(out, source, format!("{p}/id"), "duplicate launch option id");
        }
        match s(lo, "kind") {
            "select" => check_choices(out, source, &p, arr(lo, "choices"), lo.get("default")),
            "text" => {
                let pattern = s(lo, "pattern");
                let problem = check_text_pattern(pattern);
                if let Some(problem) = &problem {
                    push(
                        out,
                        source,
                        format!("{p}/pattern"),
                        &format!("pattern is not usable: {problem}"),
                    );
                }
                let d = s(lo, "default");
                let max = lo.get("maxLength").and_then(Value::as_u64).unwrap_or(0) as usize;
                if d.chars().count() > max {
                    push(
                        out,
                        source,
                        format!("{p}/default"),
                        "default is longer than maxLength",
                    );
                } else if problem.is_none()
                    && !crate::args::compile_pattern(pattern)
                        .is_ok_and(|re| re.is_match(d.as_bytes()))
                {
                    push(
                        out,
                        source,
                        format!("{p}/default"),
                        "default does not match pattern",
                    );
                }
            }
            _ => {}
        }
        // Settings values and target declarations (the entry passed the schema, so it reads as a LaunchOption).
        if let Ok(opt) = serde_json::from_value::<crate::baked::LaunchOption>(lo.clone()) {
            for (rel, m) in crate::settings::option_issues(&opt) {
                push(out, source, format!("{p}{rel}"), &m);
            }
        }
    }
}

/// One list entry against the list's `item` field definitions.
pub(crate) fn check_list_entry(
    out: &mut Vec<Issue>,
    source: Source,
    path: &str,
    entry: &Value,
    fields: &[Value],
) {
    let Some(obj) = entry.as_object() else {
        push(out, source, path.to_string(), "entry must be an object");
        return;
    };
    let known: BTreeSet<&str> = fields.iter().map(|f| s(f, "key")).collect();
    for k in obj.keys() {
        if !known.contains(k.as_str()) {
            push(out, source, format!("{path}/{k}"), "unknown field");
        }
    }
    for f in fields {
        let k = s(f, "key");
        let p = format!("{path}/{k}");
        let Some(v) = obj.get(k) else {
            if f.get("required").and_then(Value::as_bool).unwrap_or(false) {
                push(out, source, p, "required field missing");
            }
            continue;
        };
        match s(f, "type") {
            "text" => {
                let max = f.get("maxLength").and_then(Value::as_u64).unwrap_or(0) as usize;
                if v.as_str().is_none_or(|t| t.chars().count() > max) {
                    push(out, source, p, "must be a string within maxLength");
                }
            }
            "color" if !is_color(v) => push(out, source, p, "must be a #rrggbb colour"),
            "url" if !is_http_url(v) => push(out, source, p, "must be an http or https URL"),
            "bool" if !v.is_boolean() => push(out, source, p, "must be a boolean"),
            "select" if !arr(f, "choices").iter().any(|c| c.get("id") == Some(v)) => {
                push(out, source, p, "must be one of the choices")
            }
            _ => {}
        }
    }
}

fn check_links(out: &mut Vec<Issue>, source: Source, path: &str, o: &Value) {
    if o.get("maxItems").and_then(Value::as_u64).unwrap_or(0) > 5 {
        push(
            out,
            source,
            format!("{path}/maxItems"),
            "links list allows at most 5 items",
        );
    }
    let item = arr(o, "item");
    let ty = |key: &str| {
        item.iter()
            .find(|f| s(f, "key") == key)
            .map(|f| s(f, "type"))
    };
    if item.len() != 2 || ty("label") != Some("text") || ty("url") != Some("url") {
        push(
            out,
            source,
            format!("{path}/item"),
            "links item must be exactly {label: text, url: url}",
        );
    }
}

pub(crate) fn check_options(out: &mut Vec<Issue>, source: Source, path: &str, options: &[Value]) {
    let mut keys = BTreeSet::new();
    let mut launch_count = 0;
    let mut once = BTreeSet::new();
    let top_launch = options.iter().any(|o| s(o, "type") == "launchOptions");
    for (i, o) in options.iter().enumerate() {
        let p = format!("{path}/{i}");
        if !keys.insert(s(o, "key").to_string()) {
            push(out, source, format!("{p}/key"), "duplicate option key");
        }
        let t = s(o, "type");
        if super::custom::AT_MOST_ONE.contains(&t) && !once.insert(t) {
            push(
                out,
                source,
                p.clone(),
                &format!("at most one {t} option is allowed"),
            );
        }
        super::custom::check_option(out, source, &p, o);
        match t {
            "text" => {
                if let Some(d) = o.get("default").and_then(Value::as_str) {
                    let max = o.get("maxLength").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if d.chars().count() > max {
                        push(
                            out,
                            source,
                            format!("{p}/default"),
                            "default is longer than maxLength",
                        );
                    }
                }
            }
            "select" => check_choices(out, source, &p, arr(o, "choices"), o.get("default")),
            "list" => {
                check_options(out, source, &format!("{p}/item"), arr(o, "item"));
                if s(o, "key") == "links" {
                    check_links(out, source, &p, o);
                }
                if let Some(default) = o.get("default").and_then(Value::as_array) {
                    let max = o.get("maxItems").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if default.len() > max {
                        push(
                            out,
                            source,
                            format!("{p}/default"),
                            "default has more entries than maxItems",
                        );
                    }
                    for (j, en) in default.iter().enumerate() {
                        check_list_entry(
                            out,
                            source,
                            &format!("{p}/default/{j}"),
                            en,
                            arr(o, "item"),
                        );
                    }
                }
            }
            "launchOptions" => {
                launch_count += 1;
                if launch_count > 1 {
                    push(
                        out,
                        source,
                        p.clone(),
                        "at most one launchOptions option is allowed",
                    );
                }
                if let Some(d) = o.get("default").and_then(Value::as_array) {
                    check_launch_options(out, source, &format!("{p}/default"), d, None);
                }
            }
            "perGame" => {
                // The schema allows only key "games" and no perGame inside `item`, so there is at most one.
                check_options(out, source, &format!("{p}/item"), arr(o, "item"));
                if top_launch
                    && arr(o, "item")
                        .iter()
                        .any(|f| s(f, "type") == "launchOptions")
                {
                    push(
                        out,
                        source,
                        p,
                        "launch options are per game here; remove the top-level launchOptions option",
                    );
                }
            }
            _ => {}
        }
    }
    if options.iter().any(|o| s(o, "type") == "blocks") {
        check_window_size(out, source, path, options);
    }
}

/// The window size says which arrangement of the blocks is built, so each choice needs one.
fn check_window_size(out: &mut Vec<Issue>, source: Source, path: &str, options: &[Value]) {
    let Some(i) = options.iter().position(|o| s(o, "key") == "windowSize") else {
        return;
    };
    let (o, p) = (&options[i], format!("{path}/{i}"));
    if s(o, "type") != "select" {
        return push(out, source, p, "must be a select option");
    }
    for (j, c) in arr(o, "choices").iter().enumerate() {
        if super::built_size(s(c, "id")).is_none() {
            let message = "not a window size blocks can be arranged for";
            push(out, source, format!("{p}/choices/{j}/id"), message);
        }
    }
    if o.get("default").is_none() {
        push(out, source, p, "needs a default");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn urls_and_colors() {
        assert!(is_http_url(&json!("https://a.example/x")));
        assert!(!is_http_url(&json!("file:///etc/passwd")));
        assert!(!is_http_url(&json!(format!(
            "https://a/{}",
            "x".repeat(2048)
        ))));
        assert!(is_color(&json!("#8b5cf6")));
        for bad in ["8b5cf6", "#ggg", "#8b5cf6\n"] {
            assert!(!is_color(&json!(bad)), "{bad}");
        }
    }

    /// `(path, message)` of each issue `check_gradient` reports for `v` at `/values/g`.
    fn gradient(v: Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        check_gradient(&mut out, Source::Config, "/values/g", &v);
        out.into_iter().map(|i| (i.path, i.message)).collect()
    }

    fn one(path: &str, message: &str) -> Vec<(String, String)> {
        vec![(path.to_string(), message.to_string())]
    }

    fn g() -> Value {
        json!({ "angle": 90, "stops": [{ "color": "#ff3366", "at": 0 }, { "color": "#6633ff", "at": 100 }] })
    }

    #[test]
    fn gradient_accepted() {
        assert!(gradient(g()).is_empty());
        let four = json!({ "angle": 0, "stops": [{ "color": "#AABBCC", "at": 0 }, { "color": "#000000", "at": 50 },
            { "color": "#ffffff", "at": 50 }, { "color": "#123456", "at": 100 }] });
        assert!(gradient(four).is_empty());
        // JSON 90.0 is 90 to the kit (JavaScript has one number type).
        let floats = json!({ "angle": 90.0, "stops": [{ "color": "#000000", "at": 0.0 }, { "color": "#ffffff", "at": 100 }] });
        assert!(gradient(floats).is_empty());
    }

    #[test]
    fn gradient_shape() {
        let mut extra = g();
        extra["extra"] = json!(1);
        for v in [
            json!("#ff0000"),
            Value::Null,
            json!([]),
            json!({ "angle": 0 }),
            extra,
        ] {
            assert_eq!(
                gradient(v.clone()),
                one("/values/g", "must be a gradient: {angle, stops}"),
                "{v}"
            );
        }
    }

    #[test]
    fn gradient_angle() {
        for a in [json!(-1), json!(360), json!(45.5), json!("90"), json!(true)] {
            let mut v = g();
            v["angle"] = a.clone();
            assert_eq!(
                gradient(v),
                one(
                    "/values/g/angle",
                    "must be a whole number of degrees from 0 to 359"
                ),
                "{a}"
            );
        }
    }

    #[test]
    fn gradient_stop_count() {
        let s = g()["stops"].clone();
        let (a, b) = (s[0].clone(), s[1].clone());
        for stops in [json!([]), json!([a]), json!([a, b, a, b, a]), json!("x")] {
            let mut v = g();
            v["stops"] = stops.clone();
            assert_eq!(
                gradient(v),
                one("/values/g/stops", "must have 2 to 4 stops"),
                "{stops}"
            );
        }
    }

    #[test]
    fn gradient_stops() {
        let last = g()["stops"][1].clone();
        let at =
            |first: Value, second: Value| gradient(json!({ "angle": 0, "stops": [first, second] }));
        let p = "/values/g/stops";
        assert_eq!(
            at(json!({ "color": "#000000", "at": 0, "x": 1 }), last.clone()),
            one(&format!("{p}/0"), "must be a stop: {color, at}")
        );
        assert_eq!(
            at(json!({ "color": "red", "at": 0 }), last.clone()),
            one(&format!("{p}/0/color"), "must be a #rrggbb colour")
        );
        for bad in [json!(101), json!(false)] {
            assert_eq!(
                at(json!({ "color": "#000000", "at": bad }), last.clone()),
                one(&format!("{p}/0/at"), "must be a whole number from 0 to 100")
            );
        }
        assert_eq!(
            at(
                json!({ "color": "#000000", "at": 60 }),
                json!({ "color": "#ffffff", "at": 40 })
            ),
            one(&format!("{p}/1/at"), "must not be before the previous stop")
        );
        // A bad stop resets the order check, as in the kit.
        assert!(
            at(
                json!({ "color": "#000000", "at": 200 }),
                json!({ "color": "#ffffff", "at": 40 })
            )
            .len()
                == 1
        );
    }

    #[test]
    fn loopback_hosts() {
        for ok in [
            "http://localhost:9000/public",
            "http://127.0.0.1:9000",
            "http://[::1]:9000",
            "http://cdn.localhost/x",
        ] {
            assert!(is_loopback_url(ok), "{ok}");
        }
        for bad in [
            "http://cdn.customer.com",
            "http://10.0.0.5:9000/public",
            "http://localhost.evil.com",
        ] {
            assert!(!is_loopback_url(bad), "{bad}");
        }
    }
}
