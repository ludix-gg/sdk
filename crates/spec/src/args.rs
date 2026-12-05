//! Game argv from the baked launch options and the player's choices. Pure: no Tauri APIs.
//!
//! Only the core builds argv, and it re-validates every choice against the baked definitions on
//! each call, so a tampered `prefs.json` or a page script cannot add arguments. A text value
//! always fills exactly one argv element; no shell is involved.

use crate::baked::LaunchOption;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// The player's choice per launch-option id: a bool (checkbox) or a string (select choice id,
/// text value). A missing id means the option's default.
pub type Choices = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    /// The choice's JSON type does not fit the option's kind.
    WrongType { option: String },
    /// A select choice id the option does not define.
    UnknownChoice { option: String, choice: String },
    /// A text value longer than the option's `maxLength` (in characters).
    TooLong { option: String, max: usize },
    /// A text value that does not match the option's pattern in full.
    PatternMismatch { option: String },
    /// A choice for a launch option that does not exist.
    UnknownOption { option: String },
    /// The option's definition itself is broken (checked at startup by `BakedConfig::parse`).
    BadDefinition { option: String, message: String },
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArgError::WrongType { option } => write!(f, "{option:?}: wrong value type"),
            ArgError::UnknownChoice { option, choice } => {
                write!(f, "{option:?}: unknown choice {choice:?}")
            }
            ArgError::TooLong { option, max } => {
                write!(f, "{option:?}: longer than {max} characters")
            }
            ArgError::PatternMismatch { option } => {
                write!(f, "{option:?}: value does not match the allowed pattern")
            }
            ArgError::UnknownOption { option } => write!(f, "unknown launch option {option:?}"),
            ArgError::BadDefinition { option, message } => write!(f, "{option:?}: {message}"),
        }
    }
}

impl std::error::Error for ArgError {}

/// Arguments for all options in order: each option resolves to the player's choice, or its
/// default when there is none. Choices for unknown option ids are ignored here (see
/// [`check_choices`]).
pub fn build_args(opts: &[LaunchOption], choices: &Choices) -> Result<Vec<String>, ArgError> {
    let mut argv = Vec::new();
    for opt in opts {
        argv.extend(option_args(opt, choices.get(opt.id()))?);
    }
    Ok(argv)
}

/// [`build_args`] that also rejects choices for option ids that do not exist; used before saving.
pub fn check_choices(opts: &[LaunchOption], choices: &Choices) -> Result<(), ArgError> {
    if let Some(unknown) = choices.keys().find(|k| !opts.iter().any(|o| o.id() == *k)) {
        return Err(ArgError::UnknownOption {
            option: unknown.clone(),
        });
    }
    build_args(opts, choices).map(|_| ())
}

/// The arguments one option contributes for `choice` (or its default when `None`).
pub fn option_args(opt: &LaunchOption, choice: Option<&Value>) -> Result<Vec<String>, ArgError> {
    let id = || opt.id().to_string();
    let wrong = || ArgError::WrongType { option: id() };
    match opt {
        LaunchOption::Checkbox {
            args_on,
            args_off,
            default,
            ..
        } => {
            let on = match choice {
                None => *default,
                Some(v) => v.as_bool().ok_or_else(wrong)?,
            };
            Ok(if on {
                args_on.clone()
            } else {
                args_off.clone()
            })
        }
        LaunchOption::Select {
            choices, default, ..
        } => {
            let picked = match choice {
                None => default.as_str(),
                Some(v) => v.as_str().ok_or_else(wrong)?,
            };
            choices
                .iter()
                .find(|c| c.id == picked)
                .map(|c| c.args.clone())
                .ok_or_else(|| ArgError::UnknownChoice {
                    option: id(),
                    choice: picked.to_string(),
                })
        }
        LaunchOption::Text {
            arg_template,
            pattern,
            max_length,
            default,
            ..
        } => {
            let value = match choice {
                None => default.as_str(),
                Some(v) => v.as_str().ok_or_else(wrong)?,
            };
            if value.chars().count() > *max_length {
                return Err(ArgError::TooLong {
                    option: id(),
                    max: *max_length,
                });
            }
            let re = compile_pattern(pattern).map_err(|message| ArgError::BadDefinition {
                option: id(),
                message,
            })?;
            if !re.is_match(value.as_bytes()) {
                return Err(ArgError::PatternMismatch { option: id() });
            }
            Ok(arg_template
                .iter()
                .map(|t| t.replacen("{value}", value, 1))
                .collect())
        }
    }
}

/// Upper bound on a compiled launch-option pattern (the `regex` crate's default, made explicit).
pub const PATTERN_SIZE_LIMIT: usize = 10 * (1 << 20);

fn build_pattern(src: &str) -> Result<regex::bytes::Regex, regex::Error> {
    regex::bytes::RegexBuilder::new(src)
        .unicode(false)
        .size_limit(PATTERN_SIZE_LIMIT)
        .build()
}

/// Compile a launch-option pattern as a full match, `^(?:<pattern>)$`. The pattern must also
/// compile on its own, so unbalanced groups cannot escape the anchors.
///
/// The dialect is ASCII, the same as JavaScript without the `u` flag and Python's `re.ASCII`:
/// `\w`, `\d` and `\s` are ASCII classes, there are no Unicode classes or literals, and the
/// pattern is matched against the value's UTF-8 bytes. (A `bytes` regex keeps `[^a]` legal: on
/// `str` it would be refused with Unicode off, since it can match invalid UTF-8.)
pub fn compile_pattern(pattern: &str) -> Result<regex::bytes::Regex, String> {
    if !pattern.is_ascii() {
        // `é+` would repeat only the last UTF-8 byte of `é`.
        return Err(format!("pattern {pattern:?} is not ASCII"));
    }
    let fail = |e: regex::Error| format!("pattern {pattern:?} does not compile: {e}");
    build_pattern(pattern).map_err(fail)?;
    build_pattern(&format!("^(?:{pattern})$")).map_err(fail)
}

/// Startup check of one definition: the pattern compiles, a text template has exactly one
/// `{value}`, choice ids are unique, and the default resolves.
pub fn check_definition(opt: &LaunchOption) -> Result<(), String> {
    match opt {
        LaunchOption::Select { choices, .. } => {
            let mut seen = std::collections::BTreeSet::new();
            if let Some(dup) = choices.iter().find(|c| !seen.insert(c.id.as_str())) {
                return Err(format!("duplicate choice id {:?}", dup.id));
            }
        }
        LaunchOption::Text {
            arg_template,
            pattern,
            ..
        } => {
            compile_pattern(pattern)?;
            // Empty only with a target (`settings::option_issues` reports it otherwise).
            let holes: usize = arg_template
                .iter()
                .map(|t| t.matches("{value}").count())
                .sum();
            if holes != 1 && !arg_template.is_empty() {
                return Err(format!(
                    "argTemplate must contain {{value}} exactly once, found {holes}"
                ));
            }
        }
        LaunchOption::Checkbox { .. } => {}
    }
    option_args(opt, None)
        .map(|_| ())
        .map_err(|e| format!("default: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::baked::SelectChoice;
    use serde_json::json;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn checkbox(default: bool) -> LaunchOption {
        LaunchOption::Checkbox {
            id: "windowed".into(),
            label: "Windowed".into(),
            args_on: s(&["-windowed", "-w"]),
            default,
            args_off: vec![],
            value_on: None,
            value_off: None,
            target: None,
        }
    }

    fn select() -> LaunchOption {
        LaunchOption::Select {
            id: "quality".into(),
            label: "Quality".into(),
            choices: vec![
                SelectChoice {
                    id: "low".into(),
                    label: "Low".into(),
                    args: s(&["-quality", "low"]),
                    value: None,
                },
                SelectChoice {
                    id: "high".into(),
                    label: "High".into(),
                    args: s(&["-quality", "high"]),
                    value: None,
                },
            ],
            default: "high".into(),
            target: None,
        }
    }

    fn text(pattern: &str, max_length: usize) -> LaunchOption {
        LaunchOption::Text {
            id: "server".into(),
            label: "Server".into(),
            arg_template: s(&["-connect", "addr={value}"]),
            pattern: pattern.into(),
            max_length,
            default: "play.example.com".into(),
            target: None,
        }
    }

    fn choices(v: Value) -> Choices {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn checkbox_on_adds_args() {
        let got = build_args(&[checkbox(false)], &choices(json!({"windowed": true}))).unwrap();
        assert_eq!(got, s(&["-windowed", "-w"]));
    }

    #[test]
    fn checkbox_off_adds_nothing() {
        let got = build_args(&[checkbox(true)], &choices(json!({"windowed": false}))).unwrap();
        assert!(got.is_empty());
    }

    #[test]
    fn select_uses_choice_args() {
        let got = build_args(&[select()], &choices(json!({"quality": "low"}))).unwrap();
        assert_eq!(got, s(&["-quality", "low"]));
    }

    #[test]
    fn text_value_is_single_arg() {
        let value = r#"a b "c" --x"#;
        let got = build_args(&[text(".*", 64)], &choices(json!({ "server": value }))).unwrap();
        assert_eq!(got, vec!["-connect".to_string(), format!("addr={value}")]);
    }

    #[test]
    fn text_value_containing_placeholder_is_not_expanded_again() {
        let got = build_args(&[text(".*", 64)], &choices(json!({"server": "{value}"}))).unwrap();
        assert_eq!(got, s(&["-connect", "addr={value}"]));
    }

    #[test]
    fn text_pattern_rejects() {
        let opts = [text("[a-z.]+", 64)];
        // Full match: a matching substring is not enough.
        for bad in [
            "xx play.example.com",
            "play.example.com --evil",
            "UPPER",
            "",
        ] {
            assert_eq!(
                build_args(&opts, &choices(json!({ "server": bad }))),
                Err(ArgError::PatternMismatch {
                    option: "server".into()
                }),
                "{bad:?}"
            );
        }
        // Alternation stays inside the anchors.
        let alt = [text("abc|def", 64)];
        assert!(build_args(&alt, &choices(json!({"server": "abc"}))).is_ok());
        assert!(build_args(&alt, &choices(json!({"server": "xabc"}))).is_err());
        assert!(build_args(&alt, &choices(json!({"server": "defx"}))).is_err());
    }

    #[test]
    fn play_rejects_unknown_choice() {
        assert_eq!(
            build_args(&[select()], &choices(json!({"quality": "ultra"}))),
            Err(ArgError::UnknownChoice {
                option: "quality".into(),
                choice: "ultra".into()
            })
        );
    }

    #[test]
    fn defaults_when_no_choice() {
        let opts = [checkbox(true), select(), text("[a-z.]+", 64)];
        let got = build_args(&opts, &Choices::new()).unwrap();
        assert_eq!(
            got,
            s(&[
                "-windowed",
                "-w",
                "-quality",
                "high",
                "-connect",
                "addr=play.example.com"
            ])
        );
    }

    #[test]
    fn text_over_max_length_rejected() {
        let opts = [text(".*", 5)];
        assert!(build_args(&opts, &choices(json!({"server": "abcde"}))).is_ok());
        // Counted in characters, not bytes.
        assert!(build_args(&opts, &choices(json!({"server": "ééééé"}))).is_ok());
        assert_eq!(
            build_args(&opts, &choices(json!({"server": "abcdef"}))),
            Err(ArgError::TooLong {
                option: "server".into(),
                max: 5
            })
        );
    }

    #[test]
    fn wrong_type_rejected() {
        assert!(matches!(
            build_args(&[checkbox(false)], &choices(json!({"windowed": "yes"}))),
            Err(ArgError::WrongType { .. })
        ));
        assert!(matches!(
            build_args(&[select()], &choices(json!({"quality": 1}))),
            Err(ArgError::WrongType { .. })
        ));
    }

    #[test]
    fn check_choices_rejects_unknown_option_but_build_ignores_it() {
        let c = choices(json!({"nope": true}));
        assert!(build_args(&[checkbox(false)], &c).unwrap().is_empty());
        assert_eq!(
            check_choices(&[checkbox(false)], &c),
            Err(ArgError::UnknownOption {
                option: "nope".into()
            })
        );
    }

    #[test]
    fn definition_checks() {
        assert!(check_definition(&text("(", 10)).is_err());
        // Unbalanced groups cannot escape the anchors.
        assert!(check_definition(&text("a)|(.*", 10)).is_err());
        let mut two = text(".*", 64);
        if let LaunchOption::Text { arg_template, .. } = &mut two {
            arg_template.push("{value}".into());
        }
        assert!(check_definition(&two).is_err());
        assert!(
            check_definition(&text("[0-9]+", 64)).is_err(),
            "default must match"
        );
        assert!(check_definition(&select()).is_ok());
    }

    #[test]
    fn patterns_use_the_ascii_dialect() {
        // A hostname and long ASCII classes compile (with Unicode classes they exceed the size
        // limit).
        for p in [
            r"[\w.-]{1,253}",
            r"\w{1,500}",
            r"[\w.-]{1,1000}",
            "[^a]+",
            r"\d+\s?",
        ] {
            assert!(compile_pattern(p).is_ok(), "{p}");
        }
        // An unclosed nested class, Unicode classes and non-ASCII literals are refused. (Set
        // operations such as `[a-z&&[^q]]` compile here; validate.py and check.ts refuse them.)
        for p in ["[[a-z]+", r"\p{L}+", "é+"] {
            assert!(compile_pattern(p).is_err(), "{p}");
        }
        let host = [text(r"[\w.-]{1,253}", 253)];
        assert!(build_args(&host, &choices(json!({"server": "play.example-1.com"}))).is_ok());
        // ASCII classes: Arabic-Indic digits are not `\d`, and é is not `\w`.
        let digits = [text(r"[0-9a-z.]+|\d+", 64)];
        assert!(build_args(&digits, &choices(json!({"server": "٣٣"}))).is_err());
        let word = [text(r"[\w.]+", 64)];
        assert!(build_args(&word, &choices(json!({"server": "café"}))).is_err());
        // A negated class matches any other character, including non-ASCII ones.
        let not_space = [text(r"[^ ]+", 64)];
        assert!(build_args(&not_space, &choices(json!({"server": "café"}))).is_ok());
    }
}
