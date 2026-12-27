//! Launcher templates (`template.json`) and build configs (`{template, values, system}`): the checks the build,
//! the console's save check and `ldx launcher check` run. Mirrors the kit's `checkTemplate()`/`checkConfig()` for
//! the template rules (shared fixtures in `spec/templates/`), plus the value checks only a build can do.

mod blocks;
mod custom;
mod games;
mod image;
mod issue;
mod languages;
mod launcher_text;
mod name;
mod pattern;
pub(crate) mod rules;
pub(crate) mod schema;
mod values;

use blocks::built_size;
pub use blocks::{blocks_problems, own_window, BlocksContext, PictureCheck, Problems, BLOCKS_JSON};
pub use custom::FONTS_JSON;
pub use image::{ICON_MAX_BYTES, ICON_MIN_SIZE, MAX_PIXELS};
pub use issue::{Issue, Source};
pub use languages::{languages_problems, LANGUAGES_JSON};
pub use launcher_text::{launcher_text_problems, LAUNCHER_TEXT_JSON};
pub use name::{is_reserved_name, sanitise_product_name};
pub use pattern::{check_text_pattern, MAX_REPEAT};
pub use rules::{is_color, is_http_url, is_loopback_url, MAX_URL_LENGTH};
pub use values::{
    check_values, check_values_with_games, resolve, Resolved, MAX_GAMES, MAX_LAUNCH_OPTIONS,
    PER_GAME_KEY, SERVER_NAME_KEY,
};

use serde_json::Value;
use std::collections::BTreeSet;

/// The schema, then the rules JSON Schema cannot express. Same result set as the kit's `checkTemplate()`.
pub fn check_template(template: &Value) -> Vec<Issue> {
    let errors = schema::issues(&schema::TEMPLATE, template, Source::Template, "");
    if !errors.is_empty() {
        return errors;
    }
    let mut out = Vec::new();
    rules::check_options(
        &mut out,
        Source::Template,
        "/options",
        rules::arr(template, "options"),
    );
    custom::check_unsupported(&mut out, template);
    if node_semver::Range::parse(rules::s(template, "sdk")).is_err() {
        out.push(Issue::new(
            Source::Template,
            "/sdk",
            "sdk is not a valid semver range",
        ));
    }
    out
}

/// The shape of a build config (the kit's `checkConfig()`), plus the build's own rules: unique game ids, an
/// https CDN (plain http only for a loopback test stack: the launcher self-updates from it), a template reference.
pub fn check_config_shape(config: &Value) -> Vec<Issue> {
    let errors = schema::issues(&schema::CONFIG, config, Source::Config, "");
    if !errors.is_empty() {
        return errors;
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, g) in rules::arr(&config["system"], "games").iter().enumerate() {
        if !seen.insert(rules::s(g, "id").to_string()) {
            out.push(Issue::new(
                Source::Config,
                format!("/system/games/{i}/id"),
                "duplicate game id",
            ));
        }
    }
    // `site` (the "powered by" link) is optional; both follow the same rule.
    for (key, required) in [("cdn", true), ("site", false)] {
        let url = &config["system"][key];
        if url.is_null() && !required {
            continue;
        }
        let path = format!("/system/{key}");
        if !is_http_url(url) {
            out.push(Issue::new(
                Source::Config,
                path,
                "must be an http or https URL",
            ));
        } else {
            let c = url.as_str().unwrap_or("");
            if !c.to_ascii_lowercase().starts_with("https://") && !is_loopback_url(c) {
                out.push(Issue::new(
                    Source::Config,
                    path,
                    "must be https (http only for localhost)",
                ));
            }
        }
    }
    if config.get("template").is_none() {
        out.push(Issue::new(
            Source::Config,
            "/template",
            "template id and version are required for a template build",
        ));
    }
    out
}

/// Why a template's `sdk` range refuses an SDK version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdkRangeError {
    /// The range itself does not parse (an invalid template: exit 2).
    Invalid,
    /// The SDK is outside the range (exit 3).
    OutOfRange {
        template: String,
        range: String,
        sdk: String,
    },
}

impl std::fmt::Display for SdkRangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SdkRangeError::Invalid => f.write_str("template:/sdk: sdk is not a valid semver range"),
            SdkRangeError::OutOfRange {
                template,
                range,
                sdk,
            } => write!(
                f,
                "template {template} needs SDK {range}, but this is SDK {sdk}"
            ),
        }
    }
}

/// Whether `sdk_version` satisfies the template's `sdk` range, read with npm's range rules (`^`, `~`, `x`, `||`,
/// hyphen ranges, space-separated comparators), as templates have always been written.
pub fn sdk_in_range(template: &Value, sdk_version: &str) -> Result<(), SdkRangeError> {
    let range = rules::s(template, "sdk");
    let parsed = node_semver::Range::parse(range).map_err(|_| SdkRangeError::Invalid)?;
    let out_of_range = || SdkRangeError::OutOfRange {
        template: rules::s(template, "id").to_string(),
        range: range.to_string(),
        sdk: sdk_version.to_string(),
    };
    let version = node_semver::Version::parse(sdk_version).map_err(|_| out_of_range())?;
    if version.satisfies(&parsed) {
        Ok(())
    } else {
        Err(out_of_range())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(name: &str) -> Value {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../spec/templates")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    fn paths(issues: &[Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.path.as_str()).collect()
    }

    #[test]
    fn per_game_template_rules() {
        assert_eq!(
            paths(&check_template(&fixture(
                "invalid/pergame-and-top-launch-options.json"
            ))),
            ["/options/2"]
        );
        assert_eq!(
            paths(&check_template(&fixture(
                "invalid/pergame-two-launch-options.json"
            ))),
            ["/options/1/item/1"]
        );
        assert_eq!(
            paths(&check_template(&fixture(
                "invalid/pergame-duplicate-item-key.json"
            ))),
            ["/options/1/item/1/key"]
        );
    }

    #[test]
    fn text_launch_option_pattern_must_compile() {
        let mut t = fixture("valid/hero-like.json");
        let opts = t["options"].as_array_mut().unwrap();
        let (i, lo) = opts
            .iter_mut()
            .enumerate()
            .find(|(_, o)| o["type"] == "launchOptions")
            .unwrap();
        let defaults = lo["default"].as_array_mut().unwrap();
        let (j, text) = defaults
            .iter_mut()
            .enumerate()
            .find(|(_, d)| d["kind"] == "text")
            .unwrap();
        text["pattern"] = json!("([a-z");
        let issues = check_template(&t);
        let want = format!("/options/{i}/default/{j}/pattern");
        assert!(
            issues
                .iter()
                .any(|x| x.source == Source::Template && x.path == want),
            "{issues:?}"
        );
    }

    #[test]
    fn duplicate_option_key_is_a_template_issue() {
        let mut t = fixture("valid/hero-like.json");
        t["options"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "key": "serverName", "type": "bool", "label": "dup" }));
        assert!(check_template(&t)
            .iter()
            .any(|i| i.source == Source::Template));
    }

    #[test]
    fn bad_sdk_range_is_reported() {
        let mut t = fixture("valid/hero-like.json");
        t["sdk"] = json!(">>=x.y");
        assert!(check_template(&t).iter().any(|i| i.path == "/sdk"));
    }

    fn config() -> Value {
        json!({
            "template": { "id": "hero", "version": "1.0.0" },
            "values": {},
            "system": {
                "cdn": "https://cdn.example.com",
                "games": [{ "id": "main", "project": "p1", "publicKey": "pk", "channel": "stable",
                            "exe": "game.exe", "installDir": "Game" }],
                "launcher": { "project": "p1", "channel": "stable" }
            }
        })
    }

    #[test]
    fn config_cdn_https_or_loopback() {
        for cdn in [
            "http://cdn.customer.com",
            "http://10.0.0.5:9000/public",
            "http://localhost.evil.com",
        ] {
            let mut c = config();
            c["system"]["cdn"] = json!(cdn);
            let got: Vec<_> = check_config_shape(&c)
                .into_iter()
                .map(|i| (i.path, i.message))
                .collect();
            assert_eq!(
                got,
                [(
                    "/system/cdn".to_string(),
                    "must be https (http only for localhost)".to_string()
                )]
            );
        }
        for cdn in [
            "https://cdn.customer.com",
            "http://localhost:9000/public",
            "http://127.0.0.1:9000",
            "http://[::1]:9000",
            "http://cdn.localhost/x",
        ] {
            let mut c = config();
            c["system"]["cdn"] = json!(cdn);
            assert_eq!(check_config_shape(&c), [], "{cdn}");
        }
    }

    #[test]
    fn config_site_https_or_loopback() {
        for site in ["http://staging.ludix.gg", "http://10.0.0.5"] {
            let mut c = config();
            c["system"]["site"] = json!(site);
            let got: Vec<_> = check_config_shape(&c)
                .into_iter()
                .map(|i| (i.path, i.message))
                .collect();
            assert_eq!(
                got,
                [(
                    "/system/site".to_string(),
                    "must be https (http only for localhost)".to_string()
                )],
                "{site}"
            );
        }
        for site in [
            "https://ludix.gg",
            "https://staging.ludix.gg/",
            "http://localhost:4321",
        ] {
            let mut c = config();
            c["system"]["site"] = json!(site);
            assert_eq!(check_config_shape(&c), [], "{site}");
        }
    }

    #[test]
    fn config_duplicate_game_ids() {
        let mut c = config();
        let g = c["system"]["games"][0].clone();
        c["system"]["games"].as_array_mut().unwrap().push(g);
        assert_eq!(paths(&check_config_shape(&c)), ["/system/games/1/id"]);
    }

    #[test]
    fn config_needs_a_template_reference() {
        let mut c = config();
        c.as_object_mut().unwrap().remove("template");
        assert_eq!(paths(&check_config_shape(&c)), ["/template"]);
    }
}
