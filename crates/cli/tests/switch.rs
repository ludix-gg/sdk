//! `ldx switch`: what it remembers, and when it refuses.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ludix_cli::api::Api;
use ludix_cli::everyday::Game;
use ludix_cli::folders::{key_of, Entry, Folders};
use ludix_cli::switch::{forget, switch};
use serde_json::json;

mod fake;
use fake::*;
mod ldx;
use ldx::ldx;

struct World {
    tmp: tempfile::TempDir,
    game: Game,
    seen: Arc<Mutex<Vec<Req>>>,
}

impl World {
    fn new() -> World {
        let (base, seen) = fake_server(|_, _| {
            let channels = json!([
                {"name": "beta", "seq": 3, "release_id": "rel_2", "version": "2.1.0", "private": true,
                 "everyone": false},
                {"name": "live", "seq": 7, "release_id": "rel_1", "version": "2.0.5", "everyone": true},
            ]);
            (200, vec![], channels.to_string())
        });
        let tmp = tempfile::tempdir().unwrap();
        for d in ["home/aurora/build", "settings"] {
            std::fs::create_dir_all(tmp.path().join(d)).unwrap();
        }
        World {
            tmp,
            seen,
            game: Game {
                api: Api::with_base(&base, PID, "ldx_test"),
                id: PID.into(),
                name: "Aurora Online".into(),
                token: "ldx_test".into(),
                flag: String::new(),
            },
        }
    }

    fn at(&self, p: &str) -> PathBuf {
        self.tmp.path().join(p)
    }

    fn file(&self) -> PathBuf {
        self.at("settings/folders.toml")
    }

    async fn switch(&self, channel: &str, dir: &str) -> Result<Vec<String>, String> {
        let out = Captured::default();
        let home = self.at("home");
        switch(
            &self.game,
            channel,
            &self.at(dir),
            Some(&home),
            &self.file(),
            &out,
        )
        .await
        .map_err(|e| format!("{e:#}"))?;
        Ok(out.out.into_inner().unwrap())
    }

    fn forget(&self, dir: &str) -> Result<Vec<String>, String> {
        let out = Captured::default();
        forget(&self.at(dir), &self.file(), &out).map_err(|e| format!("{e:#}"))?;
        Ok(out.out.into_inner().unwrap())
    }

    fn remembered(&self) -> Vec<(String, Entry)> {
        let f = Folders::load(&self.file()).unwrap();
        f.folders.into_iter().collect()
    }
}

fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[tokio::test]
async fn remembers_the_game_and_channel_outside_the_game() {
    let w = World::new();
    assert_eq!(
        w.switch("beta", "home/aurora").await.unwrap(),
        [
            "Aurora Online: this folder now uses beta (testers with an invite)",
            "beta has 2.1.0",
        ]
    );
    let key = key_of(&w.at("home/aurora")).unwrap();
    let entry = |channel: &str| Entry {
        project: PID.into(),
        channel: channel.into(),
        sent: None,
    };
    assert_eq!(w.remembered(), [(key.clone(), entry("beta"))]);
    assert_eq!(files(&w.at("home/aurora")), 1, "only build/, as before");
    assert_eq!(
        w.switch("live", "home/aurora").await.unwrap()[0],
        "Aurora Online: this folder now uses live (all players)"
    );
    assert_eq!(w.remembered(), [(key, entry("live"))]);
    assert!(w.seen.lock().unwrap().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn a_channel_that_isnt_there_changes_nothing() {
    let w = World::new();
    w.switch("live", "home/aurora").await.unwrap();
    let before = w.remembered();
    let e = w.switch("betta", "home/aurora").await.unwrap_err();
    assert_eq!(
        e,
        "Aurora Online has no channel betta. It has: beta, live\n\
         To start a new channel, push to it by name: ldx push ./Game --version VERSION --channel betta"
    );
    assert_eq!(w.remembered(), before);
}

#[tokio::test]
async fn the_home_folder_is_refused_before_any_request() {
    let w = World::new();
    let e = w.switch("live", "home").await.unwrap_err();
    assert!(e.contains("every folder below it"), "{e}");
    assert!(w.seen.lock().unwrap().is_empty() && !w.file().exists());
}

#[tokio::test]
async fn none_forgets_this_folder_only() {
    let w = World::new();
    let none = "This folder has no remembered channel";
    assert_eq!(w.forget("home/aurora").unwrap(), [none]);
    w.switch("beta", "home/aurora").await.unwrap();
    let e = w.forget("home/aurora/build").unwrap_err();
    assert!(
        e.starts_with("this folder uses beta because ") && e.ends_with("--none there"),
        "{e}"
    );
    assert_eq!(w.remembered().len(), 1);
    assert_eq!(
        w.forget("home/aurora").unwrap(),
        ["This folder has no remembered channel any more"]
    );
    assert!(w.remembered().is_empty());
}

#[test]
fn a_channel_or_none_is_required() {
    for args in [&[][..], &["beta", "--none"]] {
        let out = ldx().arg("switch").args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}
