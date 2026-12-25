//! A `languages` option's value: which languages the launcher offers, the fallback and whether the picker shows flags.
//! The known languages, flags and limits are `spec/languages.json` (generated from the kit). Twin of the kit's
//! `languagesProblems` (`i18n/languages.ts`); shared cases in `spec/vectors/languages.json`.

use super::custom::pointer_token;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// `spec/languages.json`, the crate's copy (`schemas/`, byte-for-byte the spec's).
pub const LANGUAGES_JSON: &str = include_str!("../../schemas/languages.json");

static SPEC: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(LANGUAGES_JSON).expect("languages.json"));

const MAX_TAG: usize = 35;

type Problems = Vec<(String, String)>;

fn limit(name: &str) -> usize {
    SPEC[name].as_u64().expect(name) as usize
}

/// Languages a `textOverrides` value may hold in a template with a `languages` option.
pub(super) fn max_text_languages() -> usize {
    limit("maxTextLanguages")
}

fn listed(name: &str) -> impl Iterator<Item = &'static str> {
    SPEC[name]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// True for a language tag the launcher's preferences can store.
pub(super) fn is_language_tag(id: &str) -> bool {
    id.len() <= MAX_TAG
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Only white space, as JavaScript's `trim` has it: with U+FEFF and without U+0085, unlike Rust's.
pub(super) fn is_blank(s: &str) -> bool {
    s.chars()
        .all(|c| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

/// Nothing to see in `name`: white space and characters without a shape. Inside a word some of them are needed (Persian,
/// emoji), so only a name of nothing else is empty.
fn is_invisible(name: &str) -> bool {
    name.chars().all(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '\u{ad}' | '\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
            )
    })
}

/// Control characters, line separators and the invisible direction marks.
fn is_unsafe(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{61c}' | '\u{200e}' | '\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn unknown_fields(o: &Map<String, Value>, path: &str, fields: &[&str], out: &mut Problems) {
    for k in o.keys().filter(|k| !fields.contains(&k.as_str())) {
        out.push((
            format!("{path}/{}", pointer_token(k)),
            "unknown field".into(),
        ));
    }
}

/// `(path, message)` for each problem of a `languages` value, with paths under `base` (`/values/languages`).
pub fn languages_problems(value: &Value, base: &str) -> Vec<(String, String)> {
    let Some(value) = value.as_object() else {
        return vec![(base.into(), "must be an object of languages".into())];
    };
    let mut out = Problems::new();
    unknown_fields(value, base, &["offered", "fallback", "flags"], &mut out);
    let mut ids = BTreeSet::new();
    let list = format!("{base}/offered");
    match value.get("offered") {
        None => out.push((list, "required value missing".into())),
        Some(Value::Array(offered)) => {
            let max = limit("maxOffered");
            if offered.is_empty() {
                out.push((list.clone(), "needs at least one language".into()));
            }
            if offered.len() > max {
                out.push((list.clone(), format!("at most {max} languages allowed")));
            }
            let mut seen = BTreeSet::new();
            for (i, e) in offered.iter().enumerate() {
                check_offered(e, &format!("{list}/{i}"), &mut ids, &mut seen, &mut out);
            }
        }
        Some(_) => out.push((list, "must be a list".into())),
    }
    match value.get("fallback") {
        None => out.push((format!("{base}/fallback"), "required value missing".into())),
        Some(f) if !f.as_str().is_some_and(|f| ids.contains(f)) => out.push((
            format!("{base}/fallback"),
            "must be one of the offered languages".into(),
        )),
        Some(_) => {}
    }
    if value.get("flags").is_some_and(|f| !f.is_boolean()) {
        out.push((format!("{base}/flags"), "must be a boolean".into()));
    }
    out
}

/// One entry of `offered`: a good, new id goes into `ids`; `seen` holds every id so far in lower case.
fn check_offered(
    e: &Value,
    p: &str,
    ids: &mut BTreeSet<String>,
    seen: &mut BTreeSet<String>,
    out: &mut Problems,
) {
    let Some(e) = e.as_object() else {
        out.push((p.into(), "must be an object".into()));
        return;
    };
    unknown_fields(e, p, &["id", "name", "dir", "flag"], out);
    let mut own = false;
    match e.get("id") {
        None => out.push((format!("{p}/id"), "required value missing".into())),
        Some(id) => match id.as_str().filter(|id| is_language_tag(id)) {
            None => out.push((format!("{p}/id"), "must be a language tag".into())),
            Some(id) => {
                let ready = listed("readyMade").find(|r| r.eq_ignore_ascii_case(id));
                let new = seen.insert(id.to_ascii_lowercase());
                match ready {
                    Some(r) if r != id => {
                        out.push((format!("{p}/id"), format!("must be written {r}")));
                    }
                    _ if !new => out.push((format!("{p}/id"), "is listed twice".into())),
                    _ => {
                        ids.insert(id.into());
                    }
                }
                own = ready.is_none();
            }
        },
    }
    let max = limit("maxName");
    let name = match e.get("name") {
        None => own.then(|| "required value missing".to_string()),
        Some(name) => match name.as_str().filter(|n| n.chars().count() <= max) {
            None => Some(format!("must be a string of at most {max} characters")),
            Some(n) if n.chars().any(is_unsafe) => Some("has a control character".into()),
            Some(n) if is_invisible(n) => Some("is empty".into()),
            Some(_) => None,
        },
    };
    if let Some(message) = name {
        out.push((format!("{p}/name"), message));
    }
    match e.get("dir") {
        None if own => out.push((format!("{p}/dir"), "required value missing".into())),
        None => {}
        Some(d) if matches!(d.as_str(), Some("ltr" | "rtl")) => {}
        Some(_) => out.push((format!("{p}/dir"), "must be ltr or rtl".into())),
    }
    let known = |f: &Value| f.as_str().is_some_and(|f| listed("flags").any(|c| c == f));
    if e.get("flag").is_some_and(|f| !f.is_null() && !known(f)) {
        out.push((format!("{p}/flag"), "is not a known flag".into()));
    }
}
