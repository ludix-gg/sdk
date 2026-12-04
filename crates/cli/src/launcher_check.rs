//! `ldx launcher check` and `ldx launcher check-template`: the same checks a build runs first, on their own.
//!
//! Exit codes: 0 fine, 2 issues (one `source:path: message` line each on stderr, or `{"issues": [...]}` on stdout
//! with `--json`), 3 the template needs another SDK than the one this `ldx` was built from.

use ludix_spec::template::{check_template, resolve, sdk_in_range, Issue, SdkRangeError, Source};
use std::fmt;
use std::path::Path;

/// The SDK this `ldx` belongs to; a template's `sdk` range is checked against it.
pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Ends `ldx` with this exit code; the problems were already printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitWith(pub u8);

impl fmt::Display for ExitWith {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "exit {}", self.0)
    }
}

impl std::error::Error for ExitWith {}

/// Exit code for issues in the template or config.
pub const EXIT_ISSUES: u8 = 2;
/// Exit code for a template outside this SDK's range.
pub const EXIT_SDK: u8 = 3;

/// One `source:path: message` line per issue on stderr, or `{"issues": [...]}` on stdout.
pub fn print_issues(issues: &[Issue], json: bool) {
    if json {
        println!("{}", serde_json::json!({ "issues": issues }));
    } else {
        for i in issues {
            eprintln!("{i}");
        }
    }
}

fn finish(issues: &[Issue], json: bool, code: u8) -> anyhow::Result<()> {
    print_issues(issues, json);
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ExitWith(code).into())
    }
}

/// `ldx launcher check DIR --config FILE`: the template in `dir`, the config, its values and images, the SDK range.
pub fn check(dir: &Path, config: &Path, json: bool) -> anyhow::Result<()> {
    let resolved = match resolve(dir, config) {
        Ok(r) => r,
        Err(issues) => return finish(&issues, json, EXIT_ISSUES),
    };
    match sdk_in_range(&resolved.template, SDK_VERSION) {
        Ok(()) => finish(&[], json, 0),
        Err(e @ SdkRangeError::OutOfRange { .. }) => finish(
            &[Issue::new(Source::Template, "/sdk", e.to_string())],
            json,
            EXIT_SDK,
        ),
        // resolve() already refused an unparseable range; keep the exit code right if that ever changes.
        Err(SdkRangeError::Invalid) => finish(
            &[Issue::new(
                Source::Template,
                "/sdk",
                "sdk is not a valid semver range",
            )],
            json,
            EXIT_ISSUES,
        ),
    }
}

/// `ldx launcher check-template DIR`: the template's `template.json` alone (for template authors and releases).
pub fn check_template_dir(dir: &Path, json: bool) -> anyhow::Result<()> {
    let path = dir.join("template.json");
    let issues = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            vec![Issue::new(Source::Template, "", "template.json not found")]
        }
        Err(e) => vec![Issue::new(
            Source::Template,
            "",
            format!("template.json is not readable JSON: {e}"),
        )],
        Ok(text) => match serde_json::from_str(&text) {
            Ok(t) => check_template(&t),
            Err(e) => vec![Issue::new(
                Source::Template,
                "",
                format!("template.json is not readable JSON: {e}"),
            )],
        },
    };
    finish(&issues, json, EXIT_ISSUES)
}

/// `ldx launcher build`: runs the build, prints its problems (`source:path: message` lines for invalid input,
/// one `ldx: ...` line otherwise) and ends with the build's exit code.
pub fn build(args: crate::build::BuildArgs) -> anyhow::Result<()> {
    use crate::build::{BuildError, Built};
    match crate::build::build(&args) {
        Ok(Built::Installer(out)) => {
            println!("ldx: ok: {}", out.display());
            Ok(())
        }
        Ok(Built::Staged(dir)) => {
            println!("ldx: staged: {}", dir.display());
            Ok(())
        }
        Err(BuildError::Invalid(issues)) => finish(&issues, false, EXIT_ISSUES),
        Err(e) => {
            eprintln!("ldx: {e}");
            Err(ExitWith(e.exit_code()).into())
        }
    }
}
