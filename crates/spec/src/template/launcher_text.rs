//! A `launcherText` option's value (`textOverrides`): replacements for the launcher's own text, per language.
//! The keys, their placeholders and the length limit are `spec/launcher-text.json` (generated from the kit's
//! tables). Twin of the kit's `launcherTextProblems` (`i18n/text.ts`); shared cases in
//! `spec/vectors/launcher-text.json`.

use super::languages::{is_language_tag, max_text_languages};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// `spec/launcher-text.json`, the crate's copy (`schemas/`, byte-for-byte the spec's).
pub const LAUNCHER_TEXT_JSON: &str = include_str!("../../schemas/launcher-text.json");

static SPEC: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(LAUNCHER_TEXT_JSON).expect("launcher-text.json"));
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([A-Za-z0-9_]+)\}").unwrap());

fn pointer_token(t: &str) -> String {
    t.replace('~', "~0").replace('/', "~1")
}

fn languages() -> Vec<&'static str> {
    SPEC["languages"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// Why `text` can't replace launcher text `key` (a known key), or `None`. Twin of the kit's `overrideProblem`.
fn override_problem(key: &str, text: &Value) -> Option<String> {
    let Some(text) = text.as_str() else {
        return Some("must be a string".into());
    };
    if super::languages::is_blank(text) {
        return Some("is empty".into());
    }
    let limit = SPEC["maxLength"].as_u64().unwrap_or(0) as usize;
    if text.chars().count() > limit {
        return Some(format!("is longer than {limit} characters"));
    }
    if text
        .chars()
        .any(|c| matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
    {
        return Some("has a control character".into());
    }
    let want: Vec<&str> = SPEC["keys"][key]["placeholders"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let got: BTreeSet<&str> = PLACEHOLDER
        .captures_iter(text)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    let missing: Vec<String> = want
        .iter()
        .filter(|p| !got.contains(*p))
        .map(|p| format!("{{{p}}}"))
        .collect();
    if !missing.is_empty() {
        return Some(format!("must keep {}", missing.join(", ")));
    }
    if let Some(extra) = got.iter().find(|p| !want.contains(p)) {
        return Some(format!("{{{extra}}} is not a placeholder of this text"));
    }
    None
}

/// `(path, message)` for each problem of a `textOverrides` value, at most one per text. `base` is the value's
/// JSON pointer; each path is `base` plus `/<language>` or `/<language>/<text key>`. `any_language` (a template with a
/// `languages` option): any language tag may hold texts, not only the built-in languages.
pub fn launcher_text_problems(
    value: &Value,
    base: &str,
    any_language: bool,
) -> Vec<(String, String)> {
    let Some(langs) = value.as_object() else {
        return vec![(base.into(), "must be an object of languages".into())];
    };
    let known = languages();
    let mut out = Vec::new();
    let max = max_text_languages();
    if any_language && langs.len() > max {
        out.push((base.into(), format!("at most {max} languages allowed")));
    }
    for (lang, texts) in langs {
        let lp = format!("{base}/{}", pointer_token(lang));
        if any_language {
            if !is_language_tag(lang) {
                out.push((lp, "must be a language tag".into()));
                continue;
            }
        } else if !known.contains(&lang.as_str()) {
            out.push((
                lp,
                format!("is not a launcher language ({})", known.join(", ")),
            ));
            continue;
        }
        let Some(texts) = texts.as_object() else {
            out.push((lp, "must be an object of texts".into()));
            continue;
        };
        for (key, text) in texts {
            let problem = if SPEC["keys"].get(key).is_some() {
                override_problem(key, text)
            } else {
                Some("is not a launcher text".into())
            };
            if let Some(message) = problem {
                out.push((format!("{lp}/{}", pointer_token(key)), message));
            }
        }
    }
    out
}
