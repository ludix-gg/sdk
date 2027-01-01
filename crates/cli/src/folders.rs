//! `folders.toml`: the game and channel `ldx switch` remembers for a folder. It is beside `credentials.toml`, in the
//! user's own settings folder, so it can't be uploaded with a game or shared through git. It is not part of
//! `credentials.toml` because released versions of `ldx` refuse that file with fields they don't know.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::{credentials_path, write_private};

/// What one folder uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The game's `prj_` id.
    pub project: String,
    pub channel: String,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(channel: &str) -> Entry {
        Entry {
            project: "prj_a".into(),
            channel: channel.into(),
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
