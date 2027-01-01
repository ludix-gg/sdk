//! `ludix.toml` and stored credentials.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use globset::{GlobBuilder, GlobMatcher};
use ludix_core::paths::name_key;
use serde::{Deserialize, Serialize};

/// The customer's `ludix.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Gitignore-style patterns excluded from the release.
    pub ignore: Vec<String>,
    /// Gitignore-style patterns of files that `ldx push` skips by default
    /// ([`crate::scan::SKIPPED_BY_DEFAULT`], and [`crate::scan::KEY_FILES`] holding a private key) but that this
    /// release ships anyway. A pattern that matches a folder ships everything in it.
    pub include: Vec<String>,
    /// Files shipped with the `preserve` policy.
    pub preserve: Vec<String>,
    /// Gitignore-style patterns of files that may be run as programs, in Mac and Linux builds. Programs and scripts are
    /// found without it.
    pub executable: Vec<String>,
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

    pub fn include_matcher(&self) -> Result<IgnoreMatcher> {
        IgnoreMatcher::new(&self.include)
    }

    pub fn executable_matcher(&self) -> Result<IgnoreMatcher> {
        IgnoreMatcher::new(&self.executable)
    }

    /// `system` decides which names are the same ([`name_key`]).
    pub fn is_preserved(&self, system: &str, rel: &str) -> bool {
        let key = |p: &str| name_key(Some(system), p);
        !self.preserve.is_empty()
            && (self.preserve.iter()).any(|p| key(p.trim_start_matches("./")) == key(rel))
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
        self.matched(rel, is_dir).is_some()
    }

    /// The shortest part of `rel` that a rule matches: `rel` itself, or a folder above it, with a trailing `/`.
    pub fn matched(&self, rel: &str, is_dir: bool) -> Option<String> {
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
                    return Some(if dir { format!("{prefix}/") } else { prefix });
                }
            }
        }
        None
    }
}

/// The project and token one command runs with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub project: String,
    pub token: String,
}

/// One stored game: its name (for `ldx projects` and `--project <name>`) and its API token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredProject {
    pub name: String,
    pub token: String,
}

/// A token a login handed out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Granted {
    pub project_id: String,
    pub project_name: String,
    pub token: String,
}

/// `credentials.toml`: every game `ldx` is logged in to, and the default one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default)]
    pub projects: BTreeMap<String, StoredProject>,
}

/// The single-game file written by `ldx` 0.3 and earlier.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyCredentials {
    project: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum AnyCredentials {
    Current(Store),
    Legacy(LegacyCredentials),
}

/// `<OS config dir>/ludix/credentials.toml`, or `$LUDIX_CONFIG_DIR/credentials.toml` (tests and sandboxes: the
/// Windows config dir cannot be redirected through the environment).
pub fn credentials_path() -> Result<PathBuf> {
    credentials_path_from(
        std::env::var_os("LUDIX_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
    )
}

pub fn credentials_path_from(config_dir: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(dir) = config_dir {
        return Ok(dir.join("credentials.toml"));
    }
    let dir = dirs::config_dir().ok_or_else(|| anyhow!("cannot locate the OS config directory"))?;
    Ok(dir.join("ludix").join("credentials.toml"))
}

/// Writes one of `ldx`'s own files, readable only by the user on unix. Makes its folder if needed.
pub(crate) fn write_private(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Written to a new file that only this user can read from the start, then renamed over the old one: never a
    // moment when the tokens sit in a file others can open.
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    let written = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("cannot write {}", path.display()));
    }
    Ok(())
}

impl Store {
    /// A missing file is an empty store; the old `{project, token}` form is one game that is also the default.
    pub fn load(path: &Path) -> Result<Store> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let any: AnyCredentials =
            toml::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
        Ok(match any {
            AnyCredentials::Current(s) => s,
            AnyCredentials::Legacy(c) => Store {
                default: Some(c.project.clone()),
                projects: BTreeMap::from([(
                    c.project.clone(),
                    StoredProject {
                        name: c.project,
                        token: c.token,
                    },
                )]),
            },
        })
    }

    /// Always writes the current form, readable only by the user on unix.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_private(path, &toml::to_string(self)?)
    }

    /// A stored game by exact id, else by name (ignoring case). A name shared by several games is an error.
    pub fn find(&self, sel: &str) -> Result<Option<&str>> {
        if let Some((id, _)) = self.projects.get_key_value(sel) {
            return Ok(Some(id.as_str()));
        }
        let hits: Vec<&str> = self
            .projects
            .iter()
            .filter(|(_, p)| p.name.to_lowercase() == sel.to_lowercase())
            .map(|(id, _)| id.as_str())
            .collect();
        match hits.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(one)),
            many => bail!(
                "more than one stored game is called {sel:?}: {}; use the id",
                many.join(", ")
            ),
        }
    }

    /// Stores the granted tokens and returns the tokens they replaced (to revoke). The default stays if it is
    /// still stored, otherwise it becomes the first granted game.
    pub fn add(&mut self, granted: Vec<Granted>) -> Vec<String> {
        let first = granted.first().map(|g| g.project_id.clone());
        let mut replaced = Vec::new();
        for g in granted {
            let new = StoredProject {
                name: g.project_name,
                token: g.token,
            };
            if let Some(old) = self.projects.insert(g.project_id, new.clone()) {
                if old.token != new.token {
                    replaced.push(old.token);
                }
            }
        }
        let default_ok = self
            .default
            .as_ref()
            .is_some_and(|d| self.projects.contains_key(d));
        if !default_ok {
            self.default = first;
        }
        replaced
    }

    pub fn remove(&mut self, id: &str) -> Option<StoredProject> {
        if self.default.as_deref() == Some(id) {
            self.default = None;
        }
        self.projects.remove(id)
    }
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.filter(|v| !v.is_empty())
}

/// The credentials for an API command. `--project` beats `LUDIX_PROJECT` beats the stored default.
/// With `LUDIX_TOKEN` set (CI) the stored tokens are not used: the project is the flag's or `LUDIX_PROJECT`'s
/// (a stored name still maps to its id).
pub fn resolve_credentials(
    store: &Store,
    flag: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Credentials> {
    let selector = non_empty(flag.map(str::to_string)).or_else(|| non_empty(env("LUDIX_PROJECT")));
    if let Some(token) = non_empty(env("LUDIX_TOKEN")) {
        let sel = selector.ok_or_else(|| {
            anyhow!("LUDIX_TOKEN is set but no project: set LUDIX_PROJECT or pass --project")
        })?;
        let project = store.find(&sel)?.map(str::to_string).unwrap_or(sel);
        return Ok(Credentials { project, token });
    }
    let sel = selector.or_else(|| store.default.clone()).ok_or_else(|| {
        anyhow!("not logged in: run `ldx login` (or set LUDIX_PROJECT and LUDIX_TOKEN)")
    })?;
    let id = store
        .find(&sel)?
        .ok_or_else(|| anyhow!("not logged in to {sel:?}: run `ldx login` (see `ldx projects`)"))?;
    Ok(Credentials {
        project: id.to_string(),
        token: store.projects[id].token.clone(),
    })
}

/// The project for commands that need no token (`sync`, `verify`): the same order, and a value that is not a
/// stored game is used as a project id.
pub fn resolve_project(
    flag: Option<&str>,
    store: &Store,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String> {
    let sel = non_empty(flag.map(str::to_string))
        .or_else(|| non_empty(env("LUDIX_PROJECT")))
        .or_else(|| store.default.clone())
        .ok_or_else(|| {
            anyhow!("no project: pass --project, set LUDIX_PROJECT or run `ldx login`")
        })?;
    Ok(store.find(&sel)?.map(str::to_string).unwrap_or(sel))
}

/// The game named by `--project` or `LUDIX_PROJECT`, if any. Both come before a folder's remembered game.
pub fn named_project(flag: Option<&str>) -> Option<String> {
    non_empty(flag.map(str::to_string)).or_else(|| non_empty(real_env("LUDIX_PROJECT")))
}

fn real_env(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

/// Loads the stored credentials and applies `--project` and the real environment.
pub fn current_credentials(flag: Option<&str>) -> Result<Credentials> {
    let store = Store::load(&credentials_path()?)?;
    resolve_credentials(&store, flag, &real_env)
}

pub fn current_project(flag: Option<&str>) -> Result<String> {
    let store = Store::load(&credentials_path()?).unwrap_or_default();
    resolve_project(flag, &store, &real_env)
}
