//! `ldx launcher check` and `ldx launcher check-template`: the same checks a build runs first, on their own.
//!
//! Exit codes: 0 fine, 2 issues (one `source:path: message` line each on stderr, or `{"issues": [...]}` on stdout
//! with `--json`), 3 the template needs another SDK than the one this `ldx` was built from.

use ludix_spec::template::{check_template, resolve, sdk_in_range, Issue, SdkRangeError, Source};
use std::fmt;
use std::path::Path;

/// The SDK this `ldx` was built with (not ldx's own version); a template's `sdk` range is checked against it.
pub const SDK_VERSION: &str = ludix_spec::SDK_VERSION;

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
/// With `json`, success prints `{"issues": [], "resolved": {template, values, system, productName}}`.
pub fn check(dir: &Path, config: &Path, json: bool) -> anyhow::Result<()> {
    let resolved = match resolve(dir, config) {
        Ok(r) => r,
        Err(issues) => return finish(&issues, json, EXIT_ISSUES),
    };
    match sdk_in_range(&resolved.template, SDK_VERSION) {
        Ok(()) => {
            if json {
                // The look as the build bakes it: the template, values with defaults filled, system, product name.
                println!(
                    "{}",
                    serde_json::json!({
                        "issues": [],
                        "resolved": {
                            "template": resolved.template,
                            "values": resolved.values,
                            "system": resolved.system,
                            "productName": resolved.product_name,
                            "imagePaths": resolved.image_paths,
                        }
                    })
                );
            }
            Ok(())
        }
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

/// `ldx launcher check-template [DIR | --file F]`: a template.json alone (for template authors, releases and the
/// server's catalogue).
pub fn check_template_file(path: &Path, json: bool) -> anyhow::Result<()> {
    let issues = match std::fs::read_to_string(path) {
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

/// A JSON file given as `--<flag>`, or the `args:--<flag>` issue saying why it can't be read.
fn read_json_arg(path: &Path, flag: &str) -> Result<serde_json::Value, Issue> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        Issue::new(
            Source::Args,
            format!("--{flag}"),
            format!("{}: {e}", path.display()),
        )
    })?;
    serde_json::from_str(&text).map_err(|e| {
        Issue::new(
            Source::Args,
            format!("--{flag}"),
            format!("{} is not JSON: {e}", path.display()),
        )
    })
}

/// `ldx launcher check-values`: a look's values against a template (no `system`), images read from `images`;
/// with `games` (a JSON array file) the look's games too.
pub fn check_values(
    template: &Path,
    values: &Path,
    images: &Path,
    games: Option<&Path>,
    json: bool,
) -> anyhow::Result<()> {
    let read = read_json_arg(template, "template").and_then(|t| {
        let v = read_json_arg(values, "values")?;
        let g = match games {
            None => None,
            Some(p) => match read_json_arg(p, "games")? {
                serde_json::Value::Array(a) => Some(a),
                _ => {
                    return Err(Issue::new(
                        Source::Args,
                        "--games",
                        format!("{} must hold a JSON array of games", p.display()),
                    ))
                }
            },
        };
        Ok((t, v, g))
    });
    let issues = match read {
        Err(issue) => vec![issue],
        Ok((t, v, None)) => ludix_spec::template::check_values(&t, &v, None, images),
        Ok((t, v, Some(g))) => ludix_spec::template::check_values_with_games(&t, &v, &g, images),
    };
    finish(&issues, json, EXIT_ISSUES)
}

/// `ldx launcher build`: runs the build, prints its problems (`source:path: message` lines for invalid input,
/// one `ldx: ...` line otherwise) and ends with the build's exit code.
pub fn build(args: crate::build::BuildArgs) -> anyhow::Result<()> {
    use crate::build::{BuildError, Built};
    // The live view's steps come from the build as it runs; the running one shows its tools' last lines.
    let session = crate::ui::Session::start("ldx launcher build", &[], 5);
    let result = crate::build::build(&args);
    session.finish(match &result {
        Ok(_) => None,
        Err(BuildError::Invalid(_)) => Some("the build config has issues"),
        Err(BuildError::SdkOutOfRange(m) | BuildError::Failed(m)) => Some(m.as_str()),
    });
    match result {
        Ok(Built::Installer(out)) => {
            println!("ldx: ok: {}", out.display());
            Ok(())
        }
        Ok(Built::Staged(dir)) => {
            println!("ldx: staged: {}", dir.display());
            Ok(())
        }
        Err(BuildError::Invalid(issues)) => finish(&issues, false, EXIT_ISSUES),
        // The live view showed it under the step that failed. Never the case for the build service, which runs
        // ldx without a terminal and reads the last "ldx: " line of stderr on exit 3.
        Err(e) if crate::ui::error_shown() => Err(ExitWith(e.exit_code()).into()),
        Err(e) => {
            eprintln!("ldx: {e}");
            Err(ExitWith(e.exit_code()).into())
        }
    }
}

/// `ldx launcher sign`: `<file>.sig` (or `out`) for the Tauri updater, from `key` (a file) or, when `None`, the key
/// text on stdin.
pub fn sign(file: &Path, key: Option<&Path>, out: Option<&Path>) -> anyhow::Result<()> {
    use crate::build::{read_tauri_key, read_tauri_key_file, sign_file, BuildError, PASSWORD_ENV};
    let run = || -> Result<std::path::PathBuf, BuildError> {
        let sk = match key {
            Some(k) => read_tauri_key_file(k)?,
            None => {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map_err(|e| {
                    BuildError::Failed(format!("cannot read the key from stdin: {e}"))
                })?;
                read_tauri_key(&text, std::env::var(PASSWORD_ENV).ok().as_deref())?
            }
        };
        let sig = sign_file(file, &sk)?;
        let out = match out {
            Some(o) => o.to_path_buf(),
            None => {
                let mut name = file.as_os_str().to_os_string();
                name.push(".sig");
                name.into()
            }
        };
        std::fs::write(&out, sig)
            .map_err(|e| BuildError::Failed(format!("cannot write {}: {e}", out.display())))?;
        Ok(out)
    };
    match run() {
        Ok(out) => {
            println!("ldx: signed: {}", out.display());
            Ok(())
        }
        Err(e) => {
            eprintln!("ldx: {e}");
            Err(ExitWith(e.exit_code()).into())
        }
    }
}
