//! Game registry: validated, canonicalised game definitions keyed by id.
//! Pure Rust (no Tauri types) so it is unit-testable without an app.

use crate::config::{canonical_lenient, resolve_inside, resolve_install_dir, BaseDirs, GameConfig};
use crate::error::Error;
use ludix_core::sign::PublicKey;
use serde::Serialize;
use std::path::PathBuf;

/// A registered game with everything resolved and validated at registration time.
#[derive(Debug, Clone)]
pub struct Game {
    pub config: GameConfig,
    /// Canonical install dir (symlinks/junctions resolved; may not exist yet).
    pub install_dir: PathBuf,
    pub public_key: PublicKey,
    /// Canonical launch exe, inside `install_dir` at registration time. Launch must re-check.
    pub launch_exe: Option<PathBuf>,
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
        let public_key = PublicKey::from_base64(&cfg.public_key)?;
        let (install_dir, launch_exe) = self.resolve_dir(&cfg)?;
        self.games.push(Game {
            config: cfg,
            install_dir,
            public_key,
            launch_exe,
        });
        Ok(())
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
