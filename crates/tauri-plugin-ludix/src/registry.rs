//! Game registry: validated, canonicalised game definitions keyed by id.
//! Pure Rust (no Tauri types) so it is unit-testable without an app.

use crate::config::{
    canonical_lenient, channel_dir, is_within, resolve_inside, resolve_install_dir, BaseDirs,
    GameConfig,
};
use crate::error::Error;
use ludix_core::sign::PublicKey;
use ludix_core::system::{Family, WINDOWS};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A registered game with everything resolved and validated at registration time.
#[derive(Debug, Clone)]
pub struct Game {
    pub config: GameConfig,
    /// Canonical install dir (symlinks/junctions resolved; may not exist yet).
    pub install_dir: PathBuf,
    pub public_key: PublicKey,
    /// Canonical launch exe, inside `install_dir` at registration time. Launch must re-check.
    pub launch_exe: Option<PathBuf>,
    /// Folders chosen for channels other than the default one (canonical), by channel name.
    /// A channel without an entry uses the sibling [`channel_dir`] of `install_dir`.
    pub channel_dirs: BTreeMap<String, PathBuf>,
    /// Channels that have no folder until one is chosen ([`Registry::require_channel_dir_choice`]):
    /// they never fall back to the sibling folder.
    pub needs_choice: BTreeSet<String>,
    /// Only invited players have it ([`Registry::add_private`]): no channel, the default one included, is ever read
    /// from the public CDN unless the host sets a remote that does.
    pub private: bool,
}

/// What JS sees for each game. Deliberately excludes the public key and absolute exe path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInfo {
    pub id: String,
    pub project: String,
    pub channel: String,
    pub install_dir: String,
    pub launchable: bool,
    pub allow_extra_args: bool,
}

#[derive(Debug)]
pub struct Registry {
    base: BaseDirs,
    games: Vec<Game>,
}

impl Registry {
    pub fn new(base: BaseDirs) -> Registry {
        Registry {
            base,
            games: Vec::new(),
        }
    }

    pub fn register(&mut self, cfg: GameConfig) -> Result<(), Error> {
        let game = self.checked(cfg)?;
        self.games.push(game);
        Ok(())
    }

    /// Adds a private game, or replaces the private game with the same id and project (its channels keep their
    /// folders). The rules of [`Registry::register`], and its folder must not overlap another game's. `saved_dir` is
    /// the folder the player chose for it; one that can't be used is ignored (`Ok(false)`). On any error nothing
    /// changes.
    pub fn add_private(&mut self, cfg: GameConfig, saved_dir: Option<&str>) -> Result<bool, Error> {
        let id = cfg.id.clone();
        let pos = self.games.iter().position(|g| g.config.id == id);
        let old = match pos {
            Some(i) if self.games[i].private && self.games[i].config.project == cfg.project => {
                Some((i, self.games.remove(i)))
            }
            _ => None,
        };
        let made = self.checked(cfg).and_then(|g| {
            match self
                .games
                .iter()
                .find(|o| nests(&o.install_dir, &g.install_dir))
            {
                Some(o) => Err(Error::invalid(format!(
                    "game {id:?}: the install folder must not overlap the folder of game {:?}",
                    o.config.id
                ))),
                None => Ok(g),
            }
        });
        let (at, mut game) = match (made, old) {
            (Err(e), old) => {
                if let Some((i, old)) = old {
                    self.games.insert(i, old);
                }
                return Err(e);
            }
            (Ok(mut g), Some((i, old))) => {
                g.channel_dirs = old.channel_dirs;
                g.needs_choice = old.needs_choice;
                (i, g)
            }
            (Ok(g), None) => (self.games.len(), g),
        };
        game.private = true;
        self.games.insert(at, game);
        Ok(match saved_dir {
            Some(dir) => self.replace_install_dir(&id, dir).is_ok(),
            None => true,
        })
    }

    /// Forgets the private game `id`; `false` when there is none.
    pub fn remove_private(&mut self, id: &str) -> bool {
        let before = self.games.len();
        self.games.retain(|g| !(g.private && g.config.id == id));
        self.games.len() != before
    }

    /// The game of `cfg`, everything resolved and validated.
    fn checked(&self, cfg: GameConfig) -> Result<Game, Error> {
        if cfg.id.trim().is_empty() {
            return Err(Error::invalid("game id is empty"));
        }
        if cfg.project.trim().is_empty() || cfg.channel.trim().is_empty() {
            return Err(Error::invalid(format!(
                "game {:?}: project and channel must not be empty",
                cfg.id
            )));
        }
        if self.games.iter().any(|g| g.config.id == cfg.id) {
            return Err(Error::invalid(format!(
                "game id {:?} is already registered",
                cfg.id
            )));
        }
        if let Some(s) = cfg.system.as_deref().filter(|s| *s != WINDOWS) {
            return Err(Error::invalid(format!(
                "game {:?}: system {s:?} (leave it out, or use \"windows\")",
                cfg.id
            )));
        }
        let cfg = cfg.on(Family::current());
        let public_key = PublicKey::from_base64(&cfg.public_key)?;
        let (install_dir, launch_exe) = self.resolve_dir(&cfg)?;
        Ok(Game {
            config: cfg,
            install_dir,
            public_key,
            launch_exe,
            channel_dirs: BTreeMap::new(),
            needs_choice: BTreeSet::new(),
            private: false,
        })
    }

    /// Canonical install dir and launch exe for `cfg.install_dir`, by the registration rules.
    fn resolve_dir(&self, cfg: &GameConfig) -> Result<(PathBuf, Option<PathBuf>), Error> {
        let install_dir = canonical_lenient(&resolve_install_dir(&cfg.install_dir, &self.base)?)?;
        let mut launch_exe = None;
        if let Some(l) = &cfg.launch {
            launch_exe = Some(resolve_inside(&install_dir, &l.exe)?);
            if let Some(cwd) = &l.cwd {
                resolve_inside(&install_dir, cwd)?;
            }
        }
        Ok((install_dir, launch_exe))
    }

    /// Re-point game `id` at `install_dir` (same rules as registration), replacing its entry in
    /// place. On any error the old entry is untouched. Returns the updated info.
    pub fn replace_install_dir(&mut self, id: &str, install_dir: &str) -> Result<GameInfo, Error> {
        let pos = self
            .games
            .iter()
            .position(|g| g.config.id == id)
            .ok_or_else(|| Error::not_configured(id))?;
        let mut cfg = self.games[pos].config.clone();
        cfg.install_dir = install_dir.to_string();
        let (dir, launch_exe) = self.resolve_dir(&cfg)?;
        if let Some((ch, _)) = self.games[pos]
            .channel_dirs
            .iter()
            .find(|(_, d)| nests(d, &dir))
        {
            return Err(Error::invalid(format!(
                "game {id:?}: the install folder must not overlap the folder of channel {ch:?}"
            )));
        }
        let g = &mut self.games[pos];
        g.config = cfg;
        g.install_dir = dir;
        g.launch_exe = launch_exe;
        Ok(info(g))
    }

    pub fn get(&self, id: &str) -> Result<&Game, Error> {
        self.games
            .iter()
            .find(|g| g.config.id == id)
            .ok_or_else(|| Error::not_configured(id))
    }

    pub fn infos(&self) -> Vec<GameInfo> {
        self.games.iter().map(info).collect()
    }

    /// The channel an operation on game `id` targets: `None` for the default (baked) channel,
    /// whether omitted or named, else the channel name. `NotConfigured` for an unknown game,
    /// `Invalid` for a name the server would not accept (see [`is_channel_name`]).
    pub fn channel_key(&self, id: &str, channel: Option<&str>) -> Result<Option<String>, Error> {
        let g = self.get(id)?;
        match channel {
            None => Ok(None),
            Some(c) if c == g.config.channel => Ok(None),
            Some(c) if !is_channel_name(c) => Err(Error::invalid(format!(
                "game {id:?}: {c:?} is not a channel name (lower-case letters, digits and '-', up to 32)"
            ))),
            Some(c) => Ok(Some(c.to_string())),
        }
    }

    /// The computed sibling folder of channel `ch` (canonical), `None` for a drive root.
    fn sibling(g: &Game, ch: &str) -> Result<Option<PathBuf>, Error> {
        match channel_dir(&g.install_dir, ch) {
            Ok(d) => Ok(Some(canonical_lenient(&d)?)),
            Err(_) => Ok(None),
        }
    }

    /// Forget the folder chosen for channel `channel` (not the default one) of game `id`; it then
    /// uses its sibling folder again. A no-op when none was chosen.
    pub fn clear_channel_dir(&mut self, id: &str, channel: &str) -> Result<(), Error> {
        if let Some(ch) = self.channel_key(id, Some(channel))? {
            if let Some(g) = self.games.iter_mut().find(|g| g.config.id == id) {
                g.channel_dirs.remove(&ch);
                g.needs_choice.remove(&ch);
            }
        }
        Ok(())
    }

    /// Make channel `channel` (not the default one) of game `id` wait for a chosen folder: any
    /// chosen folder is forgotten and [`Registry::channel_install_dir`] is `Ok(None)` until
    /// [`Registry::set_channel_dir`] (or [`Registry::clear_channel_dir`]). For a saved folder that
    /// can't be used any more: the channel's files are never put somewhere else silently.
    pub fn require_channel_dir_choice(&mut self, id: &str, channel: &str) -> Result<(), Error> {
        let Some(ch) = self.channel_key(id, Some(channel))? else {
            return Err(Error::invalid(format!(
                "game {id:?}: the default channel's folder is the install folder"
            )));
        };
        let g = self
            .games
            .iter_mut()
            .find(|g| g.config.id == id)
            .ok_or_else(|| Error::not_configured(id))?;
        g.channel_dirs.remove(&ch);
        g.needs_choice.insert(ch);
        Ok(())
    }

    /// Folder of `channel` of game `id` (`None` = the default channel): the install dir for the
    /// default channel; for another one the folder set with [`Registry::set_channel_dir`], else
    /// the sibling [`channel_dir`] of the install dir (canonical). `Ok(None)` when that sibling
    /// cannot be derived (the install dir is a drive root): the player has to choose a folder.
    /// `Invalid` if the folder (after links) overlaps the install dir, or if it is the computed
    /// sibling and overlaps a folder chosen for another channel (which would share its files and
    /// state).
    pub fn channel_install_dir(
        &self,
        id: &str,
        channel: Option<&str>,
    ) -> Result<Option<PathBuf>, Error> {
        let Some(ch) = self.channel_key(id, channel)? else {
            return Ok(Some(self.get(id)?.install_dir.clone()));
        };
        let g = self.get(id)?;
        if g.needs_choice.contains(&ch) {
            return Ok(None);
        }
        let dir = match g.channel_dirs.get(&ch) {
            Some(d) => d.clone(),
            None => {
                let Some(d) = Self::sibling(g, &ch)? else {
                    return Ok(None);
                };
                if let Some((other, _)) = g.channel_dirs.iter().find(|(_, o)| nests(o, &d)) {
                    return Err(Error::invalid(format!(
                        "game {id:?}: the folder of channel {ch:?} overlaps the folder chosen for channel {other:?}"
                    )));
                }
                d
            }
        };
        if nests(&dir, &g.install_dir) {
            return Err(Error::invalid(format!(
                "game {id:?}: the folder of channel {ch:?} overlaps the install folder"
            )));
        }
        Ok(Some(dir))
    }

    /// Use `dir` (resolved like `installDir`) as the folder of channel `channel` of game `id`,
    /// which must not be the default channel. Refused with `Invalid` when the folder equals,
    /// contains or is inside the game's install dir, another channel's chosen folder, or the
    /// sibling folder of any channel in `in_use` (channels with a slot or remote) that has no
    /// chosen folder. Returns the canonical folder. On any error the old setting is kept.
    pub fn set_channel_dir(
        &mut self,
        id: &str,
        channel: &str,
        dir: &str,
        in_use: &[String],
    ) -> Result<PathBuf, Error> {
        let Some(ch) = self.channel_key(id, Some(channel))? else {
            return Err(Error::invalid(format!(
                "game {id:?}: the default channel's folder is the install folder (set_install_dir)"
            )));
        };
        let dir = canonical_lenient(&resolve_install_dir(dir, &self.base)?)?;
        let pos = self
            .games
            .iter()
            .position(|g| g.config.id == id)
            .ok_or_else(|| Error::not_configured(id))?;
        let g = &self.games[pos];
        if nests(&dir, &g.install_dir) {
            return Err(Error::invalid(format!(
                "game {id:?}: the folder of channel {ch:?} must not overlap the install folder"
            )));
        }
        if let Some((other, _)) = g
            .channel_dirs
            .iter()
            .find(|(c, d)| **c != ch && nests(d, &dir))
        {
            return Err(Error::invalid(format!(
                "game {id:?}: the folder of channel {ch:?} must not overlap the folder of channel {other:?}"
            )));
        }
        for other in in_use {
            if *other == ch || g.channel_dirs.contains_key(other) || g.needs_choice.contains(other)
            {
                continue;
            }
            if let Some(s) = Self::sibling(g, other)? {
                if nests(&s, &dir) {
                    return Err(Error::invalid(format!(
                        "game {id:?}: the folder of channel {ch:?} must not overlap the folder of channel {other:?}"
                    )));
                }
            }
        }
        self.games[pos].needs_choice.remove(&ch);
        self.games[pos].channel_dirs.insert(ch, dir.clone());
        Ok(dir)
    }
}

/// A non-default channel name, as the server accepts them: `^[a-z0-9][a-z0-9-]{0,31}$`.
pub fn is_channel_name(c: &str) -> bool {
    let b = c.as_bytes();
    (1..=32).contains(&b.len())
        && b[0] != b'-'
        && b.iter()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || *x == b'-')
}

/// `a` equals, contains or is inside `b` (both canonical).
fn nests(a: &Path, b: &Path) -> bool {
    is_within(a, b) || is_within(b, a)
}

fn info(g: &Game) -> GameInfo {
    GameInfo {
        id: g.config.id.clone(),
        project: g.config.project.clone(),
        channel: g.config.channel.clone(),
        install_dir: dunce::simplified(&g.install_dir)
            .to_string_lossy()
            .into_owned(),
        launchable: g.config.launch.is_some(),
        allow_extra_args: g.config.launch.as_ref().is_some_and(|l| l.allow_extra_args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use base64::{engine::general_purpose::STANDARD, Engine};

    fn key() -> String {
        // Compressed Ed25519 base point: a valid public key.
        let mut b = [0x66u8; 32];
        b[0] = 0x58;
        STANDARD.encode(b)
    }

    fn cfg(id: &str, dir: &str) -> GameConfig {
        serde_json::from_value(serde_json::json!({
            "id": id, "project": "prj_1", "publicKey": key(), "installDir": dir,
            "launch": { "exe": "main.exe" }
        }))
        .unwrap()
    }

    fn registry() -> (tempfile::TempDir, Registry) {
        let t = tempfile::tempdir().unwrap();
        let base = BaseDirs {
            exe_dir: std::fs::canonicalize(t.path()).unwrap(),
            app_data: t.path().join("appdata"),
            local_data: t.path().join("localdata"),
        };
        (t, Registry::new(base))
    }

    #[test]
    fn register_and_list() {
        let (_t, mut r) = registry();
        r.register(cfg("a", "ga")).unwrap();
        r.register(cfg("b", "{localData}/gb")).unwrap();
        let infos = r.infos();
        assert_eq!(
            infos.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert!(infos[0].launchable && !infos[0].allow_extra_args);
        assert!(r.get("a").unwrap().install_dir.ends_with("ga"));
        assert!(
            r.get("b").unwrap().install_dir.ends_with("localdata/gb")
                || r.get("b").unwrap().install_dir.ends_with(r"localdata\gb")
        );
        assert!(!infos[0].install_dir.starts_with("\\\\?\\"));
        let v = serde_json::to_value(&infos[0]).unwrap();
        assert!(v.get("installDir").is_some() && v.get("publicKey").is_none());
    }

    #[test]
    fn private_games_come_and_go() {
        let (_t, mut r) = registry();
        r.register(cfg("a", "ga")).unwrap();
        // Never in another game's folder, and never in place of a game of the launcher.
        for bad in [cfg("p", "ga"), cfg("p", "ga/sub"), cfg("a", "gp")] {
            assert_eq!(
                r.add_private(bad, None).unwrap_err().kind,
                ErrorKind::Invalid
            );
        }
        assert_eq!(r.infos().len(), 1);

        assert!(r.add_private(cfg("p", "gp"), Some("moved")).unwrap());
        assert!(r.get("p").unwrap().install_dir.ends_with("moved"));
        r.set_channel_dir("p", "beta", "gp-beta", &[]).unwrap();
        // A newer card: the channels keep their folders; a folder that can't be used is ignored.
        assert!(!r.add_private(cfg("p", "gp2"), Some("{x}/y")).unwrap());
        let g = r.get("p").unwrap();
        assert!(g.private && g.install_dir.ends_with("gp2"));
        assert!(g.channel_dirs["beta"].ends_with("gp-beta"));
        // A bad newer one leaves the game as it was.
        assert!(r.add_private(cfg("p", "ga"), None).is_err());
        assert!(r.get("p").unwrap().install_dir.ends_with("gp2"));

        assert!(!r.remove_private("a"), "not a private game");
        assert!(r.remove_private("p") && !r.remove_private("p"));
        assert_eq!(r.infos().len(), 1);
    }

    #[test]
    fn unknown_game_is_not_configured() {
        let (_t, r) = registry();
        assert_eq!(r.get("zz").unwrap_err().kind, ErrorKind::NotConfigured);
    }

    #[test]
    fn duplicate_id_rejected() {
        let (_t, mut r) = registry();
        r.register(cfg("a", "ga")).unwrap();
        let e = r.register(cfg("a", "other")).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        assert_eq!(r.infos().len(), 1);
    }

    #[test]
    fn invalid_configs_rejected() {
        let (_t, mut r) = registry();
        let mut c = cfg("", "g");
        assert_eq!(r.register(c.clone()).unwrap_err().kind, ErrorKind::Invalid);
        c = cfg("a", "g");
        c.public_key = "not-base64!!".into();
        assert_eq!(r.register(c).unwrap_err().kind, ErrorKind::Invalid);
        let mut c = cfg("a", "g");
        c.launch.as_mut().unwrap().exe = "../evil.exe".into();
        assert_eq!(r.register(c).unwrap_err().kind, ErrorKind::Invalid);
        let mut c = cfg("a", "g");
        c.launch.as_mut().unwrap().cwd = Some("../..".into());
        assert_eq!(r.register(c).unwrap_err().kind, ErrorKind::Invalid);
        assert!(r.infos().is_empty());
    }
}
