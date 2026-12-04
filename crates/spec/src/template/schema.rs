//! The JSON Schemas (`spec/template.schema.json`, `spec/config.schema.json`) and their errors as [`Issue`]s.
//!
//! The crate carries its own copy of the schemas in `schemas/` (crates.io packages only files inside the crate);
//! `tests/schemas.rs` fails when the copy differs from `spec/`.

use super::issue::{Issue, Source};
use jsonschema::error::ValidationErrorKind;
use jsonschema::{ValidationError, Validator};
use serde_json::{json, Value};
use std::sync::LazyLock;

pub const TEMPLATE_SCHEMA: &str = include_str!("../../schemas/template.schema.json");
pub const CONFIG_SCHEMA: &str = include_str!("../../schemas/config.schema.json");

fn build(schema: &Value) -> Validator {
    jsonschema::draft202012::options()
        .build(schema)
        .expect("the bundled schema compiles")
}

static TEMPLATE_VALUE: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(TEMPLATE_SCHEMA).expect("template schema is JSON"));

pub(crate) static TEMPLATE: LazyLock<Validator> = LazyLock::new(|| build(&TEMPLATE_VALUE));

pub(crate) static CONFIG: LazyLock<Validator> =
    LazyLock::new(|| build(&serde_json::from_str(CONFIG_SCHEMA).expect("config schema is JSON")));

/// One launch option (an entry of a `launchOptions` value), against the template schema's `$defs/launchOption`.
pub(crate) static LAUNCH_OPTION: LazyLock<Validator> = LazyLock::new(|| {
    build(&json!({
        "$schema": TEMPLATE_VALUE["$schema"],
        "$defs": TEMPLATE_VALUE["$defs"],
        "$ref": "#/$defs/launchOption"
    }))
});

fn last_segment(e: &ValidationError) -> Option<String> {
    e.instance_path()
        .as_str()
        .rsplit('/')
        .next()
        .map(str::to_string)
}

/// One (pointer, message) per leaf problem. For a `oneOf`/`anyOf`, report the branch the instance was aiming at:
/// a branch whose `type`/`kind` discriminator (`const`) did not match is not what the author meant.
fn flatten(err: &ValidationError) -> Vec<(String, String)> {
    if let ValidationErrorKind::OneOfNotValid { context } | ValidationErrorKind::AnyOf { context } =
        err.kind()
    {
        if !context.is_empty() {
            let aimed: Vec<&Vec<ValidationError<'static>>> = context
                .iter()
                .filter(|branch| {
                    !branch.iter().any(|e| {
                        matches!(e.kind(), ValidationErrorKind::Constant { .. })
                            && matches!(last_segment(e).as_deref(), Some("type" | "kind"))
                    })
                })
                .collect();
            if let Some(best) = aimed.iter().min_by_key(|b| b.len()) {
                return best.iter().flat_map(flatten).collect();
            }
            return vec![(
                err.instance_path().as_str().to_string(),
                "does not match any allowed shape".into(),
            )];
        }
    }
    vec![(err.instance_path().as_str().to_string(), err.to_string())]
}

/// Every schema problem of `instance`, sorted by path, each prefixed with `base`.
pub(crate) fn issues(
    validator: &Validator,
    instance: &Value,
    source: Source,
    base: &str,
) -> Vec<Issue> {
    let mut errors: Vec<ValidationError> = validator.iter_errors(instance).collect();
    errors.sort_by_key(|e| {
        e.instance_path()
            .as_str()
            .split('/')
            .map(str::to_string)
            .collect::<Vec<_>>()
    });
    errors
        .iter()
        .flat_map(flatten)
        .map(|(p, m)| Issue::new(source, format!("{base}{p}"), m))
        .collect()
}
