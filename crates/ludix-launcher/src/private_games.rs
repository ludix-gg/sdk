//! Private games: games only invited players have. The installer never contains them; an invited player's launcher gets
//! each one as a card signed by the launcher's update key ([`ludix_spec::card`]) and adds it to its games while it runs.
//!
//! - [`Core::baked`] is the one list of games: the built-in ones, then those of the cards this computer has access to,
//!   in the order their invites were accepted. A game that is also built in (it became public) stays the built-in one.
//! - A card is taken only with a good signature, for this launcher, this channel and the invite's game, never from an
//!   older launcher release than the card already held, and only when the game passes a built-in game's checks. A bad
//!   card is logged and its game isn't shown.
//! - [`DIR`]`/<project>/` holds the last card and its pictures, so the game works offline with the last known access. It
//!   is deleted when the access ends.
//! - The page gets pictures from an address that never leaves this computer ([`picture_address`]), downloaded on first
//!   use and checked by their hash.
//! - Files of a game whose access ended stay until the player removes them ([`KEPT_FILE`]).

use crate::access::{
    self, DeviceCredential, KnownAccess, PlayError, SignedCard, StoredCredential, OUR_FAULT,
};
use crate::channels::{GameEnded, Notice};
use crate::spec::BakedConfig;
use crate::Core;
use base64::Engine as _;
use ludix_spec::card::{is_picture_name, CardError, GameCard};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_ludix::error::{Error, ErrorKind};
use tauri_plugin_ludix::events::ClearedChannelDto;
use tauri_plugin_ludix::ludix_core::system::Family;
use tauri_plugin_ludix::LudixExt;

/// Sent when the launcher's games changed; the page reads `config` again.
pub const GAMES_CHANGED_EVENT: &str = "ludix://games-changed";
/// The folder of cards and pictures, next to `prefs.json`.
pub const DIR: &str = "private-games";
/// Which ended games still have files here, next to `prefs.json`.
pub const KEPT_FILE: &str = "kept-games.json";
pub use ludix_spec::names::PICTURE_SCHEME;

const CARD_FILE: &str = "card.json";
/// Pictures the card names.
const CARD_PICTURES: &str = "card";
/// Pictures of the game's news, welcome message and release notes.
const CONTENT_PICTURES: &str = "content";
/// Most bytes in one answer to a request for a part of a video.
const MAX_PART: u64 = 2 * 1024 * 1024;

fn log(m: &str) {
    tauri_plugin_ludix::diag::log("private games", m);
}

/// An accepted card.
struct Held {
    card: GameCard,
    sha256: String,
}

/// A game in the list now.
#[derive(Clone)]
struct Shown {
    card: GameCard,
    sha256: String,
}

#[derive(Default)]
struct State {
    /// Project → its card.
    held: BTreeMap<String, Held>,
    /// Projects whose card needs a newer launcher.
    newer: BTreeSet<String>,
    /// In list order.
    shown: Vec<Shown>,
    /// The list [`sync`] made and the launcher doesn't show yet, until [`publish`].
    next: Option<Arc<BakedConfig>>,
}

pub(crate) struct PrivateGames {
    dir: PathBuf,
    kept_path: PathBuf,
    state: Mutex<State>,
    /// Held across reads and writes of [`KEPT_FILE`].
    kept: Mutex<()>,
    /// One download per picture at a time.
    downloads: Mutex<HashMap<PathBuf, Arc<tauri::async_runtime::Mutex<()>>>>,
}

/// An ended game's files on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptGame {
    name: String,
    dirs: Vec<PathBuf>,
}

/// `kept_files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptFiles {
    pub game: String,
    pub name: String,
    pub installed_bytes: u64,
}

/// Why a game has no card here after its invite was accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missing {
    /// The card needs a newer launcher.
    Newer,
    Other,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The address of picture `name` of `project`'s game, as the page loads it. Only this launcher answers it
/// ([`respond`]).
pub fn picture_address(project: &str, name: &str) -> String {
    let base = if cfg!(windows) {
        format!("http://{PICTURE_SCHEME}.localhost")
    } else {
        format!("{PICTURE_SCHEME}://localhost")
    };
    format!("{base}/{project}/{name}")
}

/// `markdown` of `project`'s game with its own pictures (`<sha256>.<ext>`) as addresses the page can load.
pub(crate) fn local_pictures(markdown: &str, project: &str) -> String {
    static NAME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        regex::Regex::new(r#"(^|[\s(<"'])([0-9a-f]{64}\.[a-z0-9]{1,5})\b"#).expect("valid")
    })
    .replace_all(markdown, |c: &regex::Captures<'_>| {
        format!("{}{}", &c[1], picture_address(project, &c[2]))
    })
    .into_owned()
}

/// Whether `signature` (a Tauri `.sig`) is `text` signed by the launcher's update key `pubkey` (a Tauri `.pub`).
fn verify(text: &str, signature: &str, pubkey: &str) -> Result<(), String> {
    let decode = |s: &str| -> Result<String, String> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(s.trim())
            .map_err(|e| e.to_string())?;
        String::from_utf8(bytes).map_err(|e| e.to_string())
    };
    let key = minisign_verify::PublicKey::decode(&decode(pubkey)?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&decode(signature)?).map_err(|e| e.to_string())?;
    key.verify(text.as_bytes(), &sig, true)
        .map_err(|e| e.to_string())
}

fn read(signed: &SignedCard, baked: &BakedConfig, project: &str) -> Result<Held, CardError> {
    let key = baked
        .system
        .updater_pubkey
        .as_deref()
        .ok_or_else(|| CardError::Invalid("the launcher has no update key".into()))?;
    verify(&signed.card, &signed.signature, key)
        .map_err(|e| CardError::Invalid(format!("signature: {e}")))?;
    Ok(Held {
        card: GameCard::parse(&signed.card, baked, project)?,
        sha256: sha256(signed.card.as_bytes()),
    })
}

/// A project id as a folder name and a path segment.
fn is_project(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 64
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl PrivateGames {
    /// The cards kept from the last run.
    pub fn load(built_in: &BakedConfig, data_dir: &Path) -> PrivateGames {
        let dir = data_dir.join(DIR);
        let mut held = BTreeMap::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Some(project) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let read = std::fs::read(entry.path().join(CARD_FILE))
                .map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<SignedCard>(&b).map_err(|e| e.to_string()))
                .and_then(|c| read(&c, built_in, &project).map_err(|e| e.to_string()));
            match read {
                Ok(h) => {
                    held.insert(project, h);
                }
                Err(e) => log(&format!("the kept card of {project:?}: {e}")),
            }
        }
        PrivateGames {
            dir,
            kept_path: data_dir.join(KEPT_FILE),
            state: Mutex::new(State {
                held,
                ..State::default()
            }),
            kept: Mutex::default(),
            downloads: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn why_missing(&self, project: &str) -> Missing {
        if self.state().newer.contains(project) {
            Missing::Newer
        } else {
            Missing::Other
        }
    }

    /// Checks a card from the server and keeps it. `Ok(false)`: the one held stays.
    fn accept(
        &self,
        built_in: &BakedConfig,
        project: &str,
        signed: &SignedCard,
    ) -> Result<bool, String> {
        let next = match read(signed, built_in, project) {
            Ok(h) => h,
            Err(e) => {
                if matches!(e, CardError::Newer(_)) {
                    self.state().newer.insert(project.into());
                }
                return Err(e.to_string());
            }
        };
        let mut state = self.state();
        state.newer.remove(project);
        if let Some(old) = state.held.get(project) {
            if next.card.older_than(&old.card) || next.sha256 == old.sha256 {
                return Ok(false);
            }
        }
        let dir = self.dir.join(project);
        let json = serde_json::to_vec(signed).map_err(|e| e.to_string())?;
        if let Err(e) = access::write_atomic(&dir.join(CARD_FILE), &json) {
            log(&format!("keeping the card of {project:?}: {e}")); // shown in this run all the same
        }
        // Pictures the new card no longer names.
        for old in std::fs::read_dir(dir.join(CARD_PICTURES))
            .into_iter()
            .flatten()
            .flatten()
        {
            let named = old
                .file_name()
                .to_str()
                .is_some_and(|n| next.card.pictures.contains(n));
            if !named {
                let _ = std::fs::remove_file(old.path());
            }
        }
        state.held.insert(project.into(), next);
        Ok(true)
    }

    /// Forgets the card and pictures of `project`.
    fn forget(&self, state: &mut State, project: &str) {
        state.held.remove(project);
        if !is_project(project) {
            return;
        }
        if let Err(e) = std::fs::remove_dir_all(self.dir.join(project)) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log(&format!("deleting the card of {project:?}: {e}"));
            }
        }
    }

    // --- Kept files -------------------------------------------------------------------------------------------------

    fn read_kept(&self) -> BTreeMap<String, KeptGame> {
        std::fs::read(&self.kept_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn change_kept(&self, change: impl FnOnce(&mut BTreeMap<String, KeptGame>)) {
        let _g = lock(&self.kept);
        let before = self.read_kept();
        let mut kept = before.clone();
        change(&mut kept);
        if kept == before {
            return;
        }
        let json = serde_json::to_vec_pretty(&kept).expect("kept games serialise");
        if let Err(e) = access::write_atomic(&self.kept_path, &json) {
            log(&format!("saving which games left files: {e}"));
        }
    }
}

/// Folders of the ended games that still have files, by game id. A game that is in the launcher again (it became public,
/// say) and a folder one of the launcher's games uses are forgotten: those files are that game's now. The caller holds
/// [`crate::channels::Channels::serial`].
fn left_over<R: Runtime>(app: &AppHandle<R>) -> BTreeMap<String, KeptGame> {
    let core = app.state::<Core>();
    let baked = core.baked();
    let ids: Vec<&str> = baked.system.games.iter().map(|g| g.id.as_str()).collect();
    let used: BTreeSet<PathBuf> = ids
        .iter()
        .flat_map(|id| install_dirs(app, &core, id))
        .collect();
    core.private.change_kept(|kept| {
        kept.retain(|id, k| {
            k.dirs.retain(|d| has_install(d) && !used.contains(d));
            !k.dirs.is_empty() && !ids.contains(&id.as_str())
        })
    });
    let _g = lock(&core.private.kept);
    core.private.read_kept()
}

/// The folders of game `id`, which is in the launcher: the default channel's, then its other channels'.
fn install_dirs<R: Runtime>(app: &AppHandle<R>, core: &Core, id: &str) -> Vec<PathBuf> {
    let ludix = app.ludix();
    let channels: Vec<String> = core
        .prefs()
        .channel_dirs
        .get(id)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    std::iter::once(None)
        .chain(channels.iter().map(|c| Some(c.as_str())))
        .filter_map(|c| ludix.channel_install_dir(id, c).ok().flatten())
        .map(|d| dunce::simplified(&d).to_path_buf())
        .collect()
}

/// `kept_files`: the ended games with files on this computer.
pub(crate) fn kept_files<R: Runtime>(app: &AppHandle<R>) -> Vec<KeptFiles> {
    let core = app.state::<Core>();
    let _serial = core.channels.serial();
    left_over(app)
        .into_iter()
        .map(|(game, k)| KeptFiles {
            game,
            name: k.name,
            installed_bytes: k
                .dirs
                .iter()
                .map(|d| crate::channels::installed_bytes(d).1)
                .sum(),
        })
        .collect()
}

/// An install, or what a stopped download left.
fn has_install(dir: &Path) -> bool {
    dir.join(tauri_plugin_ludix::ludix_core::state::STATE_DIR)
        .is_dir()
}

/// `remove_kept_files`: the files the ended `game` left, as "Remove" for a channel does (never the player's own).
pub(crate) fn remove_kept_files<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
) -> Result<ClearedChannelDto, Error> {
    let core = app.state::<Core>();
    // No game joins or leaves between the check and the end: the files could be a returning game's.
    let _serial = core.channels.serial();
    let kept = left_over(app).remove(game);
    let mut left_files = 0;
    for dir in kept.iter().flat_map(|k| &k.dirs) {
        left_files += app
            .ludix()
            .remove_folder(game, dir)
            .map_err(|e| crate::channels::ours("remove_kept_files", e))?
            .left_files;
    }
    core.private.change_kept(|k| {
        k.remove(game);
    });
    Ok(ClearedChannelDto { left_files })
}

// ---------------------------------------------------------------------------------------------
// The list of games
// ---------------------------------------------------------------------------------------------

/// What [`sync`] did.
#[derive(Default)]
pub(crate) struct Synced {
    /// Games that left the list.
    pub ended: Vec<Notice>,
    /// Ids of games that left the list or got a newer card: what is known about their channels is out of date.
    pub reset: Vec<String>,
}

/// Brings the list of games in line with the access this computer has: adds, updates and removes the games of cards.
/// The launcher shows the new list ([`listed`]) only from [`publish`] on: each game needs its access first. With
/// `access` `None` every held card counts (the start, before the access is looked at).
pub(crate) fn sync<R: Runtime>(
    app: &AppHandle<R>,
    access: Option<(&[StoredCredential], &BTreeMap<String, KnownAccess>)>,
) -> Synced {
    let core = app.state::<Core>();
    let games = &core.private;
    let ludix = app.ludix();
    let mut out = Synced::default();
    let mut state = games.state();
    // The start makes two lists before the first is shown: the names are in the newer one.
    let last = state.next.clone().unwrap_or_else(|| core.baked());
    let built_in = |p: &str| core.built_in.system.games.iter().any(|g| g.project == p);

    // The projects to list, in order, and those the studio took out of the launcher.
    let mut wanted: Vec<String> = Vec::new();
    let mut removed: BTreeSet<String> = BTreeSet::new();
    match access {
        None => wanted.extend(state.held.keys().cloned()),
        Some((creds, known)) => {
            for c in creds {
                // An invite nothing is known about yet keeps its game: the next answer tells.
                let gone = known
                    .get(&c.invite_id)
                    .is_some_and(|k| k.project == c.project && k.game_removed());
                if gone {
                    removed.insert(c.project.clone());
                } else if !wanted.contains(&c.project) {
                    wanted.push(c.project.clone());
                }
            }
        }
    }
    wanted.retain(|p| !built_in(p) && state.held.contains_key(p));

    // Gone from the list.
    let before = std::mem::take(&mut state.shown);
    let mut old: Vec<Shown> = Vec::new();
    for s in before {
        let (project, id) = (s.card.game.project.clone(), s.card.game.id.clone());
        if wanted.contains(&project) {
            old.push(s);
            continue;
        }
        let name = crate::channels::game_name(&last, &id);
        let installed_bytes = keep_files(app, &core, &id, &name);
        ludix.remove_private_game(&id);
        out.ended.push(Notice::GameEnded(GameEnded {
            name,
            game: id.clone(),
            installed_bytes,
            removed: removed.contains(&project),
        }));
        out.reset.push(id);
    }
    let stale: Vec<String> = state
        .held
        .keys()
        .filter(|p| !wanted.contains(p))
        .cloned()
        .collect();
    for p in stale {
        games.forget(&mut state, &p);
    }

    // The list again, from the built-in games. A card is taken over only once the plugin has its game.
    let mut baked = core.built_in.clone();
    let mut changed = !out.ended.is_empty();
    let mut shown: Vec<Shown> = Vec::new();
    for p in &wanted {
        let held = &state.held[p];
        let prev = old.iter().find(|s| s.card.game.project == *p);
        let address = |name: &str| picture_address(p, name);
        if let Some(prev) = prev.filter(|s| s.sha256 == held.sha256) {
            if baked
                .with_card(&prev.card, Family::current(), &address)
                .is_ok()
            {
                shown.push(prev.clone());
                continue;
            }
        }
        let id = &held.card.game.id;
        if let Some(prev) = prev.filter(|s| s.card.game.id != *id) {
            ludix.remove_private_game(&prev.card.game.id);
            out.reset.push(prev.card.game.id.clone());
        }
        let mut next = baked.clone();
        let added = next
            .with_card(&held.card, Family::current(), &address)
            .map_err(|e| Error::invalid(e.to_string()))
            .and_then(|()| {
                let g = next.system.games.last().expect("just added");
                let saved = core.prefs().install_dirs.get(id).cloned();
                ludix.add_private_game(crate::game_config(&next, g), saved.as_deref())
            });
        match added {
            Ok(folder_used) => {
                if !folder_used {
                    log(&format!(
                        "game {id:?}: its saved install folder can't be used"
                    ));
                }
                crate::prefs::recheck_choices(&mut core.prefs(), id, next.launch_options_for(id));
                out.reset.push(id.clone());
                changed = true;
                baked = next;
                shown.push(Shown {
                    card: held.card.clone(),
                    sha256: held.sha256.clone(),
                });
            }
            // In use: the game goes on with the card it has, and the newer one is taken the next time.
            Err(e) => {
                let in_use = matches!(e.kind, ErrorKind::Busy | ErrorKind::GameRunning);
                match prev.filter(|s| in_use && s.card.game.id == *id) {
                    Some(prev)
                        if baked
                            .with_card(&prev.card, Family::current(), &address)
                            .is_ok() =>
                    {
                        shown.push(prev.clone());
                    }
                    _ => {
                        log(&format!("game {id:?} isn't shown: {e}"));
                        if prev.is_some() {
                            ludix.remove_private_game(id);
                            out.reset.push(id.clone());
                            changed = true;
                        }
                    }
                }
            }
        }
    }
    state.shown = shown;
    if changed {
        state.next = Some(Arc::new(baked));
    }
    out
}

/// The list [`publish`] will show; the one shown now when nothing changed.
pub(crate) fn listed(core: &Core) -> Arc<BakedConfig> {
    let next = core.private.state().next.clone();
    next.unwrap_or_else(|| core.baked())
}

/// Shows the list [`sync`] made and tells the page, if it changed. A page may check a game as soon as it sees it, so
/// this comes after the game got its access.
pub(crate) fn publish<R: Runtime>(app: &AppHandle<R>) {
    let core = app.state::<Core>();
    let (next, back) = {
        let mut state = core.private.state();
        let Some(next) = state.next.take() else {
            return;
        };
        let back: Vec<String> = state.shown.iter().map(|s| s.card.game.id.clone()).collect();
        (next, back)
    };
    core.set_baked(next);
    // Files kept from an earlier invite are the game's again.
    core.private
        .change_kept(|kept| kept.retain(|id, _| !back.contains(id)));
    let _ = app.emit(GAMES_CHANGED_EVENT, ());
}

/// Remembers which folders the leaving game `id` has files in, and returns their size. Its folder is saved as the
/// player's, so a new invite finds the files even if the studio changes the default folder.
fn keep_files<R: Runtime>(app: &AppHandle<R>, core: &Core, id: &str, name: &str) -> u64 {
    let main = app.ludix().channel_install_dir(id, None).ok().flatten();
    let mut dirs = install_dirs(app, core, id);
    dirs.retain(|d| has_install(d));
    if dirs.is_empty() {
        return 0;
    }
    if let Some(main) = main.filter(|d| has_install(d)) {
        let mut prefs = core.prefs();
        if !prefs.install_dirs.contains_key(id) {
            prefs
                .install_dirs
                .insert(id.into(), dunce::simplified(&main).to_string_lossy().into());
            if let Err(e) = crate::prefs::save(&core.prefs_path, &prefs) {
                log(&format!("saving the folder of game {id:?}: {e}"));
            }
        }
    }
    let bytes = dirs
        .iter()
        .map(|d| crate::channels::installed_bytes(d).1)
        .sum();
    core.private.change_kept(|kept| {
        let name = name.to_string();
        kept.insert(id.into(), KeptGame { name, dirs });
    });
    bytes
}

/// A credential for `project`, as the server takes it.
pub(crate) fn credential(core: &Core, project: &str) -> Option<DeviceCredential> {
    let c = core
        .channels
        .credentials()
        .into_iter()
        .find(|c| c.project == project)?;
    match access::device_hash(project) {
        Ok(device) => Some(DeviceCredential {
            credential: c.credential,
            device,
        }),
        Err(e) => {
            log(&format!("device id: {e}"));
            None
        }
    }
}

/// Gets each card the last `/access` or `/redeem` answers name and this computer doesn't have. The caller then applies
/// the access ([`crate::channels::apply`]).
pub(crate) async fn fetch_cards<R: Runtime>(app: &AppHandle<R>) {
    let core = app.state::<Core>();
    let Some(client) = core
        .channels
        .client
        .clone()
        .filter(|c| c.shows_private_games())
    else {
        return;
    };
    let known = core.channels.store.known();
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    for c in core.channels.credentials() {
        let card = known
            .get(&c.invite_id)
            .filter(|k| k.project == c.project)
            .and_then(|k| k.game.as_ref()?.card.as_ref());
        let built_in = core
            .built_in
            .system
            .games
            .iter()
            .any(|g| g.project == c.project);
        if let Some(card) = card.filter(|_| !built_in && is_project(&c.project)) {
            wanted.insert(c.project, card.sha256.clone());
        }
    }
    for (project, sha) in wanted {
        let have = core
            .private
            .state()
            .held
            .get(&project)
            .is_some_and(|h| h.sha256 == sha);
        if have {
            continue;
        }
        let Some(cred) = credential(&core, &project) else {
            continue;
        };
        let got = match client.card(&cred, &project).await {
            Ok(signed) => core.private.accept(&core.built_in, &project, &signed),
            Err(e) => Err(e.to_string()),
        };
        match got {
            Ok(true) => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { fetch_pictures(&app, &project).await });
            }
            Ok(false) => {}
            Err(e) => log(&format!("the card of {project:?}: {e}")),
        }
    }
}

/// Every picture of the card, so the game also looks right offline.
async fn fetch_pictures<R: Runtime>(app: &AppHandle<R>, project: &str) {
    let names = match app.state::<Core>().private.state().held.get(project) {
        Some(h) => h.card.pictures.clone(),
        None => return,
    };
    for name in names {
        if let Err(e) = picture(app, project, &name).await {
            log(&format!("a picture of {project:?}: {e}"));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Files of a private game
// ---------------------------------------------------------------------------------------------

/// The project of `game` when its files (news, notes, status) are only for invited players.
pub(crate) fn private_project(core: &Core, game: &str) -> Option<String> {
    let baked = core.baked();
    let g = baked.system.games.iter().find(|g| g.id == game)?;
    let creds = core.channels.credentials();
    let known = core.channels.store.known();
    let said: Vec<&KnownAccess> = creds
        .iter()
        .filter(|c| c.project == g.project)
        .filter_map(|c| known.get(&c.invite_id).filter(|k| k.project == g.project))
        .collect();
    let private = said.iter().any(|k| k.private_game())
        // Its access is just ending: never asked for on the public address.
        || (baked.cards.contains_key(game) && said.is_empty());
    private.then(|| g.project.clone())
}

/// Reads `file` of private game `project`. Not there, no access (any more) and a stopped game are `NotConfigured`: the
/// page shows nothing for it.
pub(crate) async fn read_file(
    core: &Core,
    project: &str,
    file: &str,
    max: usize,
    what: &str,
) -> Result<Vec<u8>, Error> {
    let none = || {
        Error::new(
            ErrorKind::NotConfigured,
            format!("this game has no {what} published"),
        )
    };
    let client = core.channels.client.as_ref().ok_or_else(none)?;
    let cred = credential(core, project).ok_or_else(none)?;
    client
        .game_file(&cred, project, file, max)
        .await
        .map_err(|e| match e {
            PlayError::Denied { .. }
            | PlayError::Refused {
                status: 403 | 404, ..
            } => none(),
            e => {
                log(&format!("{what}: {e}"));
                Error::new(ErrorKind::Network, OUR_FAULT)
            }
        })
}

/// The file of picture `name`, downloaded when this computer doesn't have it yet.
async fn picture<R: Runtime>(
    app: &AppHandle<R>,
    project: &str,
    name: &str,
) -> Result<PathBuf, String> {
    let core = app.state::<Core>();
    let games = &core.private;
    let of_card = match games.state().held.get(project) {
        Some(h) => h.card.pictures.contains(name),
        None => return Err("not a game of this launcher".into()),
    };
    let folder = if of_card {
        CARD_PICTURES
    } else {
        CONTENT_PICTURES
    };
    let path = games.dir.join(project).join(folder).join(name);
    let turn = lock(&games.downloads)
        .entry(path.clone())
        .or_default()
        .clone();
    let _turn = turn.lock().await;
    if path.is_file() {
        return Ok(path);
    }
    let client = core.channels.client.as_ref().ok_or("no server")?;
    let cred = credential(&core, project).ok_or("no access")?;
    let bytes = client
        .picture(&cred, project, name, of_card)
        .await
        .map_err(|e| e.to_string())?;
    if name.split('.').next() != Some(sha256(&bytes).as_str()) {
        return Err(format!("{name}: the download isn't that picture"));
    }
    // Under the lock [`PrivateGames::forget`] runs in, so nothing is left behind when the access ends meanwhile.
    let state = games.state();
    if !state.held.contains_key(project) {
        return Err("the access has ended".into());
    }
    access::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    drop(state);
    Ok(path)
}

fn content_type(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    })
}

/// What [`respond`] answers.
pub type Answer = Response<Cow<'static, [u8]>>;

fn empty(status: StatusCode) -> Answer {
    let mut r = Response::new(Cow::Borrowed(&[][..]));
    *r.status_mut() = status;
    r
}

/// `bytes=<from>-[<to>]` of a file of `len` bytes, at most [`MAX_PART`] of it; `None` for any other range.
fn part(range: &str, len: u64) -> Option<(u64, u64)> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let from: u64 = from.parse().ok()?;
    let to: u64 = if to.is_empty() {
        u64::MAX
    } else {
        to.parse().ok()?
    };
    let to = to
        .min(len.checked_sub(1)?)
        .min(from.saturating_add(MAX_PART - 1));
    (from <= to).then_some((from, to))
}

fn serve(path: &Path, kind: &'static str, range: Option<&str>) -> std::io::Result<Answer> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut answer = Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ACCEPT_RANGES, "bytes");
    let mut body = Vec::new();
    match range.map(|r| part(r, len)) {
        None => {
            file.read_to_end(&mut body)?;
        }
        Some(None) => {
            let mut r = empty(StatusCode::RANGE_NOT_SATISFIABLE);
            if let Ok(v) = format!("bytes */{len}").parse() {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(r);
        }
        Some(Some((from, to))) => {
            file.seek(SeekFrom::Start(from))?;
            file.take(to - from + 1).read_to_end(&mut body)?;
            answer = answer
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {from}-{to}/{len}"));
        }
    }
    answer.body(body.into()).map_err(std::io::Error::other)
}

/// Answers the page's request for a picture ([`picture_address`]): only pictures of the private games this computer has.
pub async fn respond<R: Runtime>(app: AppHandle<R>, request: Request<Vec<u8>>) -> Answer {
    let path = request.uri().path().to_string();
    let Some((project, name)) = path.trim_start_matches('/').split_once('/') else {
        return empty(StatusCode::NOT_FOUND);
    };
    let kind = content_type(name).filter(|_| is_project(project) && is_picture_name(name));
    let Some(kind) = kind.filter(|_| app.try_state::<Core>().is_some()) else {
        return empty(StatusCode::NOT_FOUND);
    };
    let file = match picture(&app, project, name).await {
        Ok(p) => p,
        Err(e) => {
            log(&format!("a picture of {project:?}: {e}"));
            return empty(StatusCode::NOT_FOUND);
        }
    };
    let range = request
        .headers()
        .get(header::RANGE)
        .and_then(|r| r.to_str().ok())
        .map(str::to_string);
    tauri::async_runtime::spawn_blocking(move || serve(&file, kind, range.as_deref()))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()))
        .unwrap_or_else(|e| {
            log(&format!("reading a picture: {e}"));
            empty(StatusCode::NOT_FOUND)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_in_markdown_get_a_local_address() {
        let pic = format!("{}.png", "a1".repeat(32));
        let url = picture_address("prj_v", &pic);
        assert_eq!(
            local_pictures(
                &format!("![x]({pic})\n[r]: {pic}\n`{pic}` https://x.y/{pic}"),
                "prj_v"
            ),
            format!("![x]({url})\n[r]: {url}\n`{pic}` https://x.y/{pic}")
        );
    }

    #[test]
    fn parts_of_a_video() {
        assert_eq!(part("bytes=0-", 100), Some((0, 99)));
        assert_eq!(part("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(part("bytes=0-", MAX_PART * 3), Some((0, MAX_PART - 1)));
        for bad in [
            "bytes=100-",
            "bytes=-5",
            "bytes=9-3",
            "items=0-1",
            "bytes=a-b",
        ] {
            assert_eq!(part(bad, 100), None, "{bad}");
        }
        assert_eq!(part("bytes=0-", 0), None);
    }
}
