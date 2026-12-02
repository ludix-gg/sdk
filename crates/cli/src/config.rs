//! `ludix.toml` and stored credentials.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use globset::{GlobBuilder, GlobMatcher};
use serde::{Deserialize, Serialize};

/// The customer's `ludix.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Gitignore-style patterns excluded from the release.
    pub ignore: Vec<String>,
    /// Files shipped with the `preserve` policy.
    pub preserve: Vec<String>,
    /// Omitted: `None` (carry forward); `[]`: `Some(vec![])` (clear).
    pub remove: Option<Vec<String>>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config> {
        toml::from_str(text).context("invalid ludix.toml")
    }

    pub fn load(path: &Path) -> Result<Config> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    pub fn ignore_matcher(&self) -> Result<IgnoreMatcher> {
        IgnoreMatcher::new(&self.ignore)
    }

    pub fn is_preserved(&self, rel: &str) -> bool {
        let key = rel.to_lowercase();
        self.preserve
            .iter()
            .any(|p| p.trim_start_matches("./").to_lowercase() == key)
    }
}

struct Rule {
    dir_only: bool,
    anchored: bool,
    glob: GlobMatcher,
}

/// Gitignore-style matching: a pattern without `/` matches any path component,
/// one with a `/` (other than a trailing one) is anchored to the root, and a
/// trailing `/` matches directories only. Ignoring a directory ignores its content.
pub struct IgnoreMatcher {
    rules: Vec<Rule>,
}

impl IgnoreMatcher {
    pub fn new(patterns: &[String]) -> Result<IgnoreMatcher> {
        let mut rules = Vec::new();
        for raw in patterns {
            let mut p = raw.trim();
            if p.is_empty() || p.starts_with('#') {
                continue;
            }
            let dir_only = p.ends_with('/');
            p = p.trim_end_matches('/');
            let mut anchored = p.contains('/');
            p = p.trim_start_matches('/');
            if let Some(rest) = p.strip_prefix("**/") {
                anchored = false;
                p = rest;
            }
            let glob = GlobBuilder::new(p)
                .case_insensitive(true)
                .literal_separator(true)
                .build()
                .map_err(|e| anyhow!("bad ignore pattern {raw:?}: {e}"))?
                .compile_matcher();
            rules.push(Rule {
                dir_only,
                anchored,
                glob,
            });
        }
        Ok(IgnoreMatcher { rules })
    }

    /// `rel` is a `/`-separated relative path.
    pub fn is_ignored(&self, rel: &str, is_dir: bool) -> bool {
        let comps: Vec<&str> = rel.split('/').collect();
        for i in 0..comps.len() {
            let dir = i + 1 < comps.len() || is_dir;
            let prefix = comps[..=i].join("/");
            for r in &self.rules {
                if r.dir_only && !dir {
                    continue;
                }
                let target = if r.anchored {
                    prefix.as_str()
                } else {
                    comps[i]
                };
                if r.glob.is_match(target) {
                    return true;
                }
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub server: String,
    pub project: String,
    pub token: String,
}

pub fn credentials_path() -> Result<PathBuf> {
    let dir = dirs::config_dir().ok_or_else(|| anyhow!("cannot locate the OS config directory"))?;
    Ok(dir.join("ludix").join("credentials.toml"))
}

pub fn save_credentials(path: &Path, c: &Credentials) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string(c)?;
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_credentials(path: &Path) -> Result<Option<Credentials>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(
            toml::from_str(&t).with_context(|| format!("invalid {}", path.display()))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Environment variables (`LUDIX_SERVER`, `LUDIX_PROJECT`, `LUDIX_TOKEN`) override the file.
pub fn resolve_credentials(
    file: Option<Credentials>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Credentials> {
    let (fs, fp, ft) = match file {
        Some(c) => (Some(c.server), Some(c.project), Some(c.token)),
        None => (None, None, None),
    };
    let get = |key: &str, from_file: Option<String>, what: &str| {
        env(key)
            .filter(|v| !v.is_empty())
            .or(from_file)
            .ok_or_else(|| anyhow!("no {what}: run `ldx login` or set {key}"))
    };
    Ok(Credentials {
        server: get("LUDIX_SERVER", fs, "server")?,
        project: get("LUDIX_PROJECT", fp, "project")?,
        token: get("LUDIX_TOKEN", ft, "token")?,
    })
}

/// Loads the stored credentials and applies the real environment.
pub fn current_credentials() -> Result<Credentials> {
    let file = load_credentials(&credentials_path()?)?;
    resolve_credentials(file, &|k| std::env::var(k).ok())
}

/// Project id from the flag, else `LUDIX_PROJECT`, else the stored credentials.
/// Needs no token.
pub fn resolve_project(
    flag: Option<String>,
    file: Option<&Credentials>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String> {
    flag.filter(|v| !v.is_empty())
        .or_else(|| env("LUDIX_PROJECT").filter(|v| !v.is_empty()))
        .or_else(|| file.map(|c| c.project.clone()))
        .ok_or_else(|| anyhow!("no project: pass --project, set LUDIX_PROJECT or run `ldx login`"))
}

pub fn current_project(flag: Option<String>) -> Result<String> {
    let file = load_credentials(&credentials_path()?).ok().flatten();
    resolve_project(flag, file.as_ref(), &|k| std::env::var(k).ok())
}
