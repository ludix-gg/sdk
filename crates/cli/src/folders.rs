//! `folders.toml`: the game and channel `ldx switch` remembers for a folder. It is beside `credentials.toml`, in the
//! user's own settings folder, so it can't be uploaded with a game or shared through git. It is not part of
//! `credentials.toml` because released versions of `ldx` refuse that file with fields they don't know.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::{credentials_path, write_private};
use crate::game_build::Input;

/// What one folder uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The game's `prj_` id.
    pub project: String,
    pub channel: String,
    /// What the last push that used this entry sent, for `ldx status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<Sent>,
}

/// The folders and zips of a push. Each path is relative to the entry's folder when it is inside it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// `ldx push ./Game`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<PathBuf>,
    /// The common files and the ludix.toml named with `--config`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<PathBuf>,
    /// `--windows`, `--mac`, ...: the path for each system.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub builds: BTreeMap<String, PathBuf>,
}

impl Sent {
    /// `folder` is the entry's.
    pub fn new(folder: &str, input: &Input, config: Option<&Path>) -> Result<Sent> {
        let keep = |p: &Path| -> Result<PathBuf> {
            let full = PathBuf::from(key_of(p)?);
            Ok(match full.strip_prefix(folder) {
                Ok(inside) => inside.to_path_buf(),
                Err(_) => full,
            })
        };
        let mut sent = Sent {
            config: config.map(keep).transpose()?,
            ..Sent::default()
        };
        match input {
            Input::Plain(path) => sent.game = Some(keep(path)?),
            Input::Systems { builds, common } => {
                sent.common = common.as_deref().map(keep).transpose()?;
                for (system, path) in builds {
                    sent.builds.insert(system.to_string(), keep(path)?);
                }
            }
        }
        Ok(sent)
    }

    /// The same push again, with paths as seen from `here`; `None` when it names nothing this ldx knows.
    pub fn input(&self, folder: &str, here: &str) -> Option<(Input, Option<PathBuf>)> {
        let at = |p: &PathBuf| match folder == here && !p.as_os_str().is_empty() {
            true => p.clone(),
            false => Path::new(folder).join(p),
        };
        let config = self.config.as_ref().map(at);
        if let Some(path) = &self.game {
            return Some((Input::Plain(at(path)), config));
        }
        let builds: Vec<_> = (ludix_core::system::ALL.into_iter())
            .filter_map(|s| Some((s, at(self.builds.get(s)?))))
            .collect();
        let common = self.common.as_ref().map(at);
        (!builds.is_empty()).then_some((Input::Systems { builds, common }, config))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    #[serde(default)]
    pub folders: BTreeMap<String, Entry>,
}

pub fn folders_path() -> Result<PathBuf> {
    Ok(credentials_path()?.with_file_name("folders.toml"))
}

/// `dir` as the file names it: absolute, links resolved, and on Windows without the `\\?\` that resolving adds.
pub fn key_of(dir: &Path) -> Result<String> {
    let full = std::fs::canonicalize(dir)
        .with_context(|| format!("cannot open the folder {}", dir.display()))?;
    let text = (full.to_str()).ok_or_else(|| {
        anyhow!(
            "ldx can't remember the folder {}: its name is not valid text",
            full.display()
        )
    })?;
    Ok(plain(text))
}

fn plain(full: &str) -> String {
    if let Some(share) = full.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    full.strip_prefix(r"\\?\").unwrap_or(full).to_string()
}

impl Folders {
    /// A missing file is empty.
    pub fn load(path: &Path) -> Result<Folders> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Folders::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        toml::from_str(&text).with_context(|| {
            format!(
                "invalid {}. Delete it to start over: it only holds the channels set with ldx switch",
                path.display()
            )
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_private(path, &toml::to_string(self)?)
    }

    /// The entry of the folder `key`, else of the nearest folder above it, with the folder it belongs to.
    pub fn nearest(&self, key: &str) -> Option<(&str, &Entry)> {
        Path::new(key)
            .ancestors()
            .filter_map(|d| self.folders.get_key_value(d.to_str()?))
            .map(|(k, e)| (k.as_str(), e))
            .next()
    }

    /// Remembers `entry` for the folder `key`. Not for the home folder or one above it, or the top of a drive: every
    /// folder below would use the channel.
    pub fn set(&mut self, key: &str, home: Option<&Path>, entry: Entry) -> Result<()> {
        let dir = Path::new(key);
        let home = home.and_then(|h| key_of(h).ok());
        if dir.parent().is_none() || home.is_some_and(|h| Path::new(&h).starts_with(dir)) {
            bail!(
                "ldx can't remember a channel for {key}: every folder below it would use that channel. Run ldx switch \
                 in the game's own folder"
            );
        }
        self.folders.insert(key.to_string(), entry);
        Ok(())
    }
}

/// After a push that used `folder`'s entry for `project`: keeps what it sent. An entry that changed since is left alone.
pub fn remember_sent(
    file: &Path,
    folder: &str,
    project: &str,
    input: &Input,
    config: Option<&Path>,
) -> Result<()> {
    let mut folders = Folders::load(file)?;
    let Some(entry) = (folders.folders.get_mut(folder)).filter(|e| e.project == project) else {
        return Ok(());
    };
    let sent = Some(Sent::new(folder, input, config)?);
    if entry.sent != sent {
        entry.sent = sent;
        folders.save(file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(channel: &str) -> Entry {
        Entry {
            project: "prj_a".into(),
            channel: channel.into(),
            sent: None,
        }
    }

    #[test]
    fn a_windows_path_loses_the_prefix_of_resolved_paths() {
        assert_eq!(plain(r"\\?\D:\work\aurora"), r"D:\work\aurora");
        assert_eq!(plain(r"\\?\UNC\nas\games"), r"\\nas\games");
        assert_eq!(plain("/home/a/aurora"), "/home/a/aurora");
    }

    #[test]
    fn the_nearest_folder_wins_and_a_similar_name_is_another_folder() {
        let tmp = tempfile::tempdir().unwrap();
        for d in ["games/aurora/build/win", "games/aurora2"] {
            std::fs::create_dir_all(tmp.path().join(d)).unwrap();
        }
        let key = |d: &str| key_of(&tmp.path().join(d)).unwrap();
        let mut f = Folders::default();
        f.set(&key("games"), None, entry("live")).unwrap();
        f.set(&key("games/aurora"), None, entry("beta")).unwrap();
        let channel = |d: &str| f.nearest(&key(d)).map(|(k, e)| (k, e.channel.as_str()));
        let (games, aurora) = (key("games"), key("games/aurora"));
        assert_eq!(
            channel("games/aurora/build/win"),
            Some((aurora.as_str(), "beta"))
        );
        assert_eq!(channel("games/aurora"), Some((aurora.as_str(), "beta")));
        assert_eq!(channel("games/aurora2"), Some((games.as_str(), "live")));
        assert_eq!(channel("."), None);
    }

    #[test]
    fn home_what_is_above_it_and_the_top_of_a_drive_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("users/ana");
        std::fs::create_dir_all(home.join("aurora")).unwrap();
        let mut f = Folders::default();
        let top = Path::new(&key_of(&home).unwrap())
            .ancestors()
            .last()
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        for bad in [
            key_of(&home).unwrap(),
            key_of(&tmp.path().join("users")).unwrap(),
            top,
        ] {
            let e = f.set(&bad, Some(&home), entry("live")).unwrap_err();
            assert!(
                e.to_string().contains("every folder below it"),
                "{bad}: {e}"
            );
        }
        assert!(f.folders.is_empty());
        let game = key_of(&home.join("aurora")).unwrap();
        f.set(&game, Some(&home), entry("live")).unwrap();
        assert_eq!(f.folders.len(), 1);
    }

    #[test]
    fn a_push_is_remembered_from_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        for d in ["aurora/build/win", "aurora/build/mac", "shared"] {
            std::fs::create_dir_all(tmp.path().join(d)).unwrap();
        }
        let (folder, shared) = (
            key_of(&tmp.path().join("aurora")).unwrap(),
            key_of(&tmp.path().join("shared")).unwrap(),
        );
        let at = |p: &str| tmp.path().join(p);
        let input = Input::Systems {
            builds: vec![
                ("windows", at("aurora/build/win")),
                ("macos", at("aurora/build/mac")),
            ],
            common: Some(at("shared")),
        };
        let sent = Sent::new(&folder, &input, None).unwrap();
        assert_eq!(sent.builds["windows"], Path::new("build").join("win"));
        assert_eq!(sent.common, Some(PathBuf::from(&shared)), "outside: whole");
        let mut f = Folders::default();
        let mut e = entry("beta");
        e.sent = Some(sent.clone());
        f.folders.insert(folder.clone(), e);
        let path = tmp.path().join("folders.toml");
        f.save(&path).unwrap();
        assert_eq!(Folders::load(&path).unwrap(), f);

        let first = |here: &str| match sent.input(&folder, here).unwrap().0 {
            Input::Systems { builds, .. } => builds[0].1.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(first(&folder), Path::new("build").join("win"));
        assert_eq!(
            first("elsewhere"),
            Path::new(&folder).join("build").join("win")
        );
        // the folder itself is the build
        let own = Input::Plain(at("aurora"));
        let sent = Sent::new(&folder, &own, None).unwrap();
        assert_eq!(
            sent.input(&folder, &folder).unwrap().0,
            Input::Plain(PathBuf::from(&folder))
        );
        assert_eq!(Sent::default().input(&folder, &folder), None);
    }

    #[test]
    fn saved_and_read_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ludix").join("folders.toml");
        assert_eq!(Folders::load(&path).unwrap(), Folders::default());
        let f = Folders {
            folders: BTreeMap::from([(r"D:\work\aurora".to_string(), entry("beta"))]),
        };
        f.save(&path).unwrap();
        assert_eq!(Folders::load(&path).unwrap(), f);
        // A later ldx may store more.
        let text = "[folders.'/a']\nproject = \"prj_a\"\nchannel = \"beta\"\nnew = 1\n";
        std::fs::write(&path, text).unwrap();
        assert_eq!(Folders::load(&path).unwrap().folders["/a"], entry("beta"));
        std::fs::write(&path, "folders = 3").unwrap();
        let e = Folders::load(&path).unwrap_err().to_string();
        assert!(e.contains("Delete it to start over"), "{e}");
    }
}
