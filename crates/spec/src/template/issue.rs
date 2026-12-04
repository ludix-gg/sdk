//! One problem found while checking a template or a build config.

use serde::Serialize;
use std::fmt;

/// Which file an [`Issue`]'s path points into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Source {
    /// The build `config.json` (`{template, values, system}`).
    #[serde(rename = "config")]
    Config,
    /// The template's `template.json`.
    #[serde(rename = "template")]
    Template,
    /// A command-line argument (the path is the flag, e.g. `--version`).
    #[serde(rename = "args")]
    Args,
    /// The generated `launcher.config.json` (the core's own check).
    #[serde(rename = "launcher.config.json")]
    LauncherConfig,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Source::Config => "config",
            Source::Template => "template",
            Source::Args => "args",
            Source::LauncherConfig => "launcher.config.json",
        })
    }
}

/// A problem at a JSON pointer (`path`) in `source`. Paths are stable: the console maps them onto form fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub source: Source,
    pub path: String,
    pub message: String,
}

impl Issue {
    pub fn new(source: Source, path: impl Into<String>, message: impl Into<String>) -> Self {
        Issue {
            source,
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Issue {
    /// `source:path: message`, the line `ldx` prints.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.source, self.path, self.message)
    }
}
