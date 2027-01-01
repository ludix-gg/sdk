//! Private channels (spec §8.3–§8.8, §9): invite unlock, which channels this computer may get, the
//! selected channel per game, channel folders, removal and desktop shortcuts.
//!
//! Only a launcher whose baked config has `system.api` has private channels. Without it every
//! command here answers "nothing unlocked" (or `NotConfigured`), no argument or URI is read, and the
//! launcher starts exactly as before (ruling R5).
//!
//! **Access.** Each redeemed invite stores one credential ([`AccessStore`]). The channels a game has
//! are its default channel plus every channel any of its credentials opens, merged. `/access` is
//! called on start, by the `access_status` command and before each update or check of a
//! private channel (the channel's fetcher asks before it reads the channel pointer). A credential
//! the server refuses is removed, the game goes back to live if that channel was selected, and
//! `ludix://access-ended` is sent; the files stay until the player removes them (§8.6). When the
//! server can't be reached (network error, 5xx) the last known access is used.
//!
//! **Remotes.** An unlocked channel gets a [`PlayFetcher`] remote (the API, with the credential and
//! the device hash) through `Ludix::set_remote`, and a folder through `Ludix::set_channel_dir`: the
//! player's `channelDirs` entry, else `<live folder> (<Label>)` (remembered in `channelDirs`, so a
//! renamed label never moves an install). An unlocked channel the studio made public again
//! (`private: false` in `/access` or `/redeem`; a missing flag means private) gets a remote on the
//! public CDN instead, the plugin's own CDN fetcher with no credential, still behind the same
//! `/access` check; a change either way swaps the remote at the next [`apply`], and an operation
//! already running keeps its remote. A channel whose access ended keeps a remote that refuses
//! every request, so its files are never read from the public CDN path and Play isn't offered.
//!
//! **Events** (Tauri events; payloads camelCase): [`UNLOCKED_EVENT`], [`UNLOCK_FAILED_EVENT`],
//! [`ACCESS_ENDED_EVENT`] and [`CHANNEL_LOCKED_EVENT`]. Until the page first calls
//! `take_channel_notices` they are kept for it instead (a cold-start unlock happens before the page
//! listens); after that they are only emitted. [`CHANNEL_SELECTED_EVENT`] is only emitted, once the
//! page is ready (before that, the page's first `access_status` has the selection).
//!
//! **Errors.** Technical failures of the channel commands (`Invalid`, `Io`, `NotConfigured` from
//! the plugin, the core, prefs or the shortcut code) are logged and reach the player as the
//! our-fault text; spec texts, `Busy`, `GameRunning` and `AccessEnded` keep theirs.

use crate::access::{
    self, AccessResult, AccessStore, ChannelAccess, ChannelHint, DeviceCredential, KnownAccess,
    PlayClient, PlayError, StoreError, StoredCredential, OUR_FAULT,
};
use crate::spec::{BakedConfig, SystemGame};
use crate::Core;
use bytes::Bytes;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_ludix::events::{CheckResultDto, NoBuildDto};
use tauri_plugin_ludix::ludix_core::fetch::Fetcher;
use tauri_plugin_ludix::ludix_core::play::PlayFetcher;
use tauri_plugin_ludix::ludix_core::sign::PublicKey;
use tauri_plugin_ludix::ludix_core::state::LocalState;
use tauri_plugin_ludix::ludix_core::sync::Remote;
use tauri_plugin_ludix::ludix_core::CoreError;
use tauri_plugin_ludix::LudixExt;
use url::Url;

/// `{game, channel, label}`: an invite was redeemed and `channel` is now selected.
pub const UNLOCKED_EVENT: &str = "ludix://unlocked";
/// `{message}`: an unlock URI failed; `message` is the player text (rulings R7/R12).
pub const UNLOCK_FAILED_EVENT: &str = "ludix://unlock-failed";
/// `{game, channel, label, installedBytes}`: the server no longer lets this computer get the
/// channel; the game is back on live. `installedBytes` is 0 when nothing is installed.
pub const ACCESS_ENDED_EVENT: &str = "ludix://access-ended";
/// `{game, channel, message}`: `--channel` named a channel that isn't unlocked; the game opened
/// on live. `message` is "Beta isn't unlocked on this computer. Use the invite link from your email."
pub const CHANNEL_LOCKED_EVENT: &str = "ludix://channel-locked";
/// `{game, channel}`: the launcher selected `channel` itself (`--channel` from a desktop shortcut or
/// a second start while it runs); the page reads the channels again.
pub const CHANNEL_SELECTED_EVENT: &str = "ludix://channel-selected";
/// `{game, name, channel}`: an invite brought a private game into the launcher; it is selected.
pub const GAME_ADDED_EVENT: &str = "ludix://game-added";
/// `{game, name, installedBytes, removed}`: a private game left the launcher.
pub const GAME_ENDED_EVENT: &str = "ludix://game-ended";

/// "This invite link isn't valid. ..." (§6 `not_found`): a URI of this launcher's scheme that
/// isn't a valid unlock link.
const INVALID_LINK: &str = "This invite link isn't valid. Check that you copied the whole link.";
/// The invite's game needs a newer launcher than this one.
const UPDATE_TO_PLAY: &str = "Update the launcher to play this game.";
/// The invite's game was taken out of this launcher.
const NOT_IN_LAUNCHER: &str =
    "This game isn't in this launcher right now. Ask whoever invited you.";

// ---------------------------------------------------------------------------------------------
// Payloads
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unlocked {
    pub game: String,
    pub channel: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockFailed {
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessEnded {
    pub game: String,
    pub channel: String,
    pub label: String,
    /// Size of the channel's installed files (its `state.json`), 0 when not installed.
    pub installed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelLocked {
    pub game: String,
    pub channel: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSelected {
    pub game: String,
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameAdded {
    pub game: String,
    pub name: String,
    /// The selected channel, when it isn't the game's default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameEnded {
    pub game: String,
    pub name: String,
    /// Size of its installed files, 0 when not installed. They stay until the player removes them
    /// (`remove_kept_files`).
    pub installed_bytes: u64,
    /// The studio took the game out of the launcher; the invite still works. Else the access ended.
    pub removed: bool,
}

/// An event kept for the page (`take_channel_notices`): the event's payload plus `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Notice {
    Unlocked(Unlocked),
    UnlockFailed(UnlockFailed),
    AccessEnded(AccessEnded),
    ChannelLocked(ChannelLocked),
    GameAdded(GameAdded),
    GameEnded(GameEnded),
}

/// One game's channels, as `access_status` returns them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameAccess {
    pub game: String,
    /// The selected channel (the default one unless the player picked an unlocked one).
    pub selected: String,
    /// The server couldn't be reached: the channels are the last known ones.
    pub offline: bool,
    /// The default channel first, then the others by name.
    pub channels: Vec<ChannelInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub name: String,
    /// The name players see: the server's label, else the name with a capital first letter.
    pub label: String,
    /// The game's default (live) channel.
    pub default: bool,
    /// This computer may get it. A channel whose access ended is listed (`false`) while its
    /// files are still installed, so they can be removed.
    pub unlocked: bool,
    pub installed: bool,
}

/// `channel_install_info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallInfo {
    /// The channel's folder; `null` when the player has to choose one (`needsChoice`).
    pub dir: Option<String>,
    /// Live's folder is a drive root (or the label can't name a folder): ask for a folder
    /// ("Change folder", then `set_channel_dir`).
    pub needs_choice: bool,
    pub installed: bool,
    pub installed_bytes: u64,
    /// What the next update downloads (the whole release before the first install); `null`
    /// when it can't be told now (offline, busy, no access).
    pub needed_bytes: Option<u64>,
    /// The channel has no build this computer can run; left out when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_build: Option<NoBuildDto>,
    /// Free space on the folder's drive; `null` when unknown.
    pub free_bytes: Option<u64>,
    /// `"D:"`; `null` when the folder isn't on a drive letter.
    pub drive: Option<String>,
}

/// `set_channel_dir`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDir {
    pub dir: String,
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

type Key = (String, String);

/// The private-channel part of the core's state.
pub(crate) struct Channels {
    pub store: AccessStore,
    /// `None` without `system.api`: no private channels.
    pub client: Option<PlayClient>,
    api: Option<Url>,
    scheme: String,
    inner: Mutex<Inner>,
    /// Serialises [`apply`].
    apply_lock: Mutex<()>,
    /// Set when [`start`]'s background work has finished (see [`startup_finished`]).
    started: std::sync::atomic::AtomicBool,
    /// Asks the player before an invite link is redeemed; `None`: a native dialog.
    confirm: Option<InviteConfirm>,
    /// An invite question is open: further links are ignored until it is answered (a page can open the link again
    /// and again).
    asking: std::sync::atomic::AtomicBool,
    /// The language the page shows (`set_ui_language`), for the invite question; empty: the player's stored choice,
    /// else English.
    pub(crate) ui_language: Mutex<String>,
}

/// One language's invite question: whole sentences with and without a channel (no spliced phrases, which read wrong
/// in Hebrew and Portuguese). Wording from the templates owner, in the kit's terms.
struct InviteText {
    title_channel: &'static str,
    title_private: &'static str,
    message_channel: &'static str,
    message_private: &'static str,
    /// An invite to a game this launcher doesn't know: `{game}` is the launcher's own name here, and the text says so
    /// little because a link must not be able to put words of its own in the question.
    title_game: &'static str,
    message_game: &'static str,
    open: &'static str,
    join: &'static str,
    cancel: &'static str,
    /// A right-to-left language. The native dialog (Windows' TaskDialog, through the dialog plugin) is always laid out
    /// left to right, so each line is a right-to-left embedding (U+202B … U+202C), which puts the words in order and
    /// keeps the "?" and "." at the sentence's end; `{game}` and `{channel}` are embedded in their own direction
    /// (U+202A or U+202B … U+202C), so a name's own punctuation stays with it. Embeddings, not isolates (U+2066 …
    /// U+2069): the dialog draws text with GDI, which shows isolates as boxes and ignores them.
    isolate: bool,
}

const INVITE_EN: InviteText = InviteText {
    title_channel: "Join the {channel} channel of {game}?",
    title_private: "Join a private channel of {game}?",
    message_channel: "An invite link asks to add the {channel} channel of {game} to this launcher. Your computer's name will be shared with the {game} team.\n\nJoin only if you expected this invite.",
    message_private: "An invite link asks to add a private channel of {game} to this launcher. Your computer's name will be shared with the {game} team.\n\nJoin only if you expected this invite.",
    title_game: "Open an invite to a private game in {game}?",
    message_game: "An invite link asks to add a private game to this launcher. Your computer's name will be shared with the team that invited you.\n\nOpen it only if you expected this invite.",
    open: "Open",
    join: "Join",
    cancel: "Cancel",
    isolate: false,
};

/// The text for `language` (a launcher language id: `en`, `he`, `es`, `pt-BR`); English for any other.
fn invite_text(language: &str) -> &'static InviteText {
    INVITE_TEXTS
        .iter()
        .find(|(id, _)| *id == language)
        .map_or(&INVITE_EN, |(_, t)| t)
}

/// The translations ([`INVITE_EN`] for any language not here). Every launcher language (spec/launcher-text.json).
const INVITE_TEXTS: &[(&str, InviteText)] = &[
    ("he", InviteText {
        title_channel: "להצטרף לערוץ {channel} של {game}?",
        title_private: "להצטרף לערוץ פרטי של {game}?",
        message_channel: "קישור הזמנה מבקש להוסיף ללאנצ'ר הזה את הערוץ {channel} של {game}. שם המחשב שלך יישלח לצוות של {game}.\n\nהצטרף רק אם ציפית להזמנה הזו.",
        message_private: "קישור הזמנה מבקש להוסיף ללאנצ'ר הזה ערוץ פרטי של {game}. שם המחשב שלך יישלח לצוות של {game}.\n\nהצטרף רק אם ציפית להזמנה הזו.",
        title_game: "לפתוח הזמנה למשחק פרטי ב-{game}?",
        message_game: "קישור הזמנה מבקש להוסיף משחק פרטי ללאנצ'ר הזה. שם המחשב שלך יישלח לצוות שהזמין אותך.\n\nפתח רק אם ציפית להזמנה הזו.",
        open: "פתיחה",
        join: "הצטרפות",
        cancel: "ביטול",
        isolate: true,
    }),
    ("es", InviteText {
        title_channel: "¿Unirte al canal {channel} de {game}?",
        title_private: "¿Unirte a un canal privado de {game}?",
        message_channel: "Un enlace de invitación quiere añadir el canal {channel} de {game} a este launcher. El nombre de tu ordenador se compartirá con el equipo de {game}.\n\nÚnete solo si esperabas esta invitación.",
        message_private: "Un enlace de invitación quiere añadir un canal privado de {game} a este launcher. El nombre de tu ordenador se compartirá con el equipo de {game}.\n\nÚnete solo si esperabas esta invitación.",
        title_game: "¿Abrir una invitación a un juego privado en {game}?",
        message_game: "Un enlace de invitación quiere añadir un juego privado a este launcher. El nombre de tu ordenador se compartirá con el equipo que te invitó.\n\nÁbrela solo si esperabas esta invitación.",
        open: "Abrir",
        join: "Unirse",
        cancel: "Cancelar",
        isolate: false,
    }),
    ("pt-BR", InviteText {
        title_channel: "Entrar no canal {channel} de {game}?",
        title_private: "Entrar em um canal privado de {game}?",
        message_channel: "Um link de convite quer adicionar o canal {channel} de {game} a este launcher. O nome do seu computador será compartilhado com a equipe de {game}.\n\nEntre só se você esperava este convite.",
        message_private: "Um link de convite quer adicionar um canal privado de {game} a este launcher. O nome do seu computador será compartilhado com a equipe de {game}.\n\nEntre só se você esperava este convite.",
        title_game: "Abrir um convite para um jogo privado em {game}?",
        message_game: "Um link de convite quer adicionar um jogo privado a este launcher. O nome do seu computador será compartilhado com a equipe que convidou você.\n\nAbra só se você esperava este convite.",
        open: "Abrir",
        join: "Entrar",
        cancel: "Cancelar",
        isolate: false,
    }),
];

/// `text` with each line a right-to-left embedding when `rtl` (a line break ends an embedding, so each line gets
/// its own; empty lines stay empty).
fn rtl_lines(rtl: bool, text: String) -> String {
    if !rtl {
        return text;
    }
    text.split('\n')
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("\u{202B}{l}\u{202C}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Fills `{game}` and `{channel}` in one pass, so a name that itself holds a placeholder stays as it is.
fn fill_invite(template: &str, game: &str, channel: &str) -> String {
    let mut out = String::with_capacity(template.len() + game.len() + channel.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(t) = tail.strip_prefix("{game}") {
            out.push_str(game);
            rest = t;
        } else if let Some(t) = tail.strip_prefix("{channel}") {
            out.push_str(channel);
            rest = t;
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The longest channel name shown in the question; a longer one ends in "…", so the title stays one short line.
pub const INVITE_CHANNEL_CHARS: usize = 24;

fn short_channel(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = capitalised(name.trim());
    if name.chars().count() <= INVITE_CHANNEL_CHARS {
        name
    } else {
        let cut: String = name.chars().take(INVITE_CHANNEL_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// What the player is asked before an invite link is redeemed: a link can come from any web page, and redeeming
/// shares the computer's name with the studio and switches the game to the invite's channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteQuestion {
    pub title: String,
    pub message: String,
    /// The buttons' labels.
    pub join: String,
    pub cancel: String,
}

/// Whether the first letter of `s` is Hebrew or Arabic script (what a first-strong isolate would decide).
fn starts_right_to_left(s: &str) -> bool {
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
}

/// The question, in `language`, for an invite link to `channel` (if the link names one) of the game the players know
/// as `game`.
pub fn invite_question(language: &str, game: &str, channel: Option<&str>) -> InviteQuestion {
    let t = invite_text(language);
    let isolated = |s: &str| {
        if t.isolate {
            let open = if starts_right_to_left(s) {
                '\u{202B}'
            } else {
                '\u{202A}'
            };
            format!("{open}{s}\u{202C}")
        } else {
            s.to_string()
        }
    };
    let game = isolated(game);
    let shown = channel.map(|c| isolated(&short_channel(c)));
    let (title, message) = match &shown {
        Some(_) => (t.title_channel, t.message_channel),
        None => (t.title_private, t.message_private),
    };
    let fill = |s: &str| fill_invite(s, &game, shown.as_deref().unwrap_or_default());
    InviteQuestion {
        title: rtl_lines(t.isolate, fill(title)),
        message: rtl_lines(t.isolate, fill(message)),
        join: t.join.to_string(),
        cancel: t.cancel.to_string(),
    }
}

/// The question, in `language`, for an invite link to a game this launcher doesn't know (a private one); `launcher` is
/// the launcher's name.
pub fn private_game_question(language: &str, launcher: &str) -> InviteQuestion {
    let t = invite_text(language);
    let mut q = invite_question(language, launcher, None);
    let shown = |s: &str| {
        if !t.isolate {
            return s.to_string();
        }
        let open = if starts_right_to_left(s) {
            '\u{202B}'
        } else {
            '\u{202A}'
        };
        format!("{open}{s}\u{202C}")
    };
    q.title = rtl_lines(t.isolate, fill_invite(t.title_game, &shown(launcher), ""));
    q.message = rtl_lines(t.isolate, t.message_game.to_string());
    q.join = t.open.to_string();
    q
}

/// Answers an [`InviteQuestion`] (`true`: redeem). Blocks until the player has answered. Set through
/// [`crate::CoreOptions::confirm_invite`]; tests use it in place of the native dialog.
#[derive(Clone)]
pub struct InviteConfirm(pub Arc<dyn Fn(&InviteQuestion) -> bool + Send + Sync>);

impl std::fmt::Debug for InviteConfirm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InviteConfirm")
    }
}

/// Asks the player `q`; `false` if they decline or can't be asked.
async fn ask<R: Runtime>(app: &AppHandle<R>, q: InviteQuestion) -> bool {
    if let Some(c) = app.state::<Core>().channels.confirm.clone() {
        return tauri::async_runtime::spawn_blocking(move || (c.0)(&q))
            .await
            .unwrap_or(false);
    }
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    if app.try_state::<tauri_plugin_dialog::Dialog<R>>().is_none() {
        log("invite link: no dialog plugin to ask the player, so the link is not used");
        return false;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .message(q.message)
            .title(q.title)
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancelCustom(q.join, q.cancel))
            .blocking_show()
    })
    .await
    .unwrap_or(false)
}

/// A channel's remote: the credential it uses (kept in memory only, to tell when it
/// changes), whether it reads `/play/v1` (private) or the public CDN, and the channel's label.
struct Applied {
    credential: String,
    private: bool,
    label: String,
}

#[derive(Default)]
struct Inner {
    page_ready: bool,
    queue: Vec<Notice>,
    /// Channels given a remote (`PlayFetcher`, or the CDN for a channel made public again).
    remotes: BTreeMap<Key, Applied>,
    /// Channels whose remote now refuses every request (access ended or left).
    closed: BTreeSet<Key>,
    /// Channels whose folder was given to the plugin in this run.
    dirs: BTreeSet<Key>,
}

impl Channels {
    pub fn new(baked: &BakedConfig, data_dir: PathBuf, confirm: Option<InviteConfirm>) -> Channels {
        let api = baked.system.api.clone();
        let own = &baked.system.launcher;
        let client = api.clone().and_then(|a| match PlayClient::new(a) {
            // Without the update key a private game's card can't be checked.
            Ok(c) if baked.system.updater_pubkey.is_some() => {
                Some(c.with_cards(&own.project, &own.channel))
            }
            Ok(c) => Some(c),
            Err(e) => {
                log(&format!("private channels are off: {e}"));
                None
            }
        });
        Channels {
            store: AccessStore::new(data_dir),
            api: client.as_ref().and(api),
            client,
            scheme: crate::uri::uri_scheme(&baked.system.launcher.project),
            inner: Mutex::new(Inner::default()),
            apply_lock: Mutex::new(()),
            started: Default::default(),
            confirm,
            asking: Default::default(),
            ui_language: Mutex::default(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.client.is_some()
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Held while the games and channels follow the access ([`apply`]), and by what must not overlap with that.
    pub(crate) fn serial(&self) -> MutexGuard<'_, ()> {
        self.apply_lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The stored credentials; empty (logged) when `access.bin` can't be read.
    pub(crate) fn credentials(&self) -> Vec<StoredCredential> {
        match self.store.load() {
            Ok(list) => list,
            Err(e) => {
                log(&format!("stored access: {e}"));
                Vec::new()
            }
        }
    }

    /// Notices kept for the page so far; from now on they are only emitted.
    pub fn take_notices(&self) -> Vec<Notice> {
        let mut inner = self.inner();
        inner.page_ready = true;
        std::mem::take(&mut inner.queue)
    }
}

/// The API host a request went to, for log lines (a staging launcher calling production shows at a glance).
fn api_host(baked: &BakedConfig) -> &str {
    baked
        .system
        .api
        .as_ref()
        .and_then(|u| u.host_str())
        .unwrap_or("none")
}

fn log(m: &str) {
    tauri_plugin_ludix::diag::log("channels", m);
}

/// Send `notice` to the page: as its event once the page has asked for notices, else kept.
fn notify<R: Runtime>(app: &AppHandle<R>, notice: Notice) {
    let core = app.state::<Core>();
    {
        let mut inner = core.channels.inner();
        if !inner.page_ready {
            inner.queue.push(notice);
            return;
        }
    }
    let _ = match notice {
        Notice::Unlocked(p) => app.emit(UNLOCKED_EVENT, p),
        Notice::UnlockFailed(p) => app.emit(UNLOCK_FAILED_EVENT, p),
        Notice::AccessEnded(p) => app.emit(ACCESS_ENDED_EVENT, p),
        Notice::ChannelLocked(p) => app.emit(CHANNEL_LOCKED_EVENT, p),
        Notice::GameAdded(p) => app.emit(GAME_ADDED_EVENT, p),
        Notice::GameEnded(p) => app.emit(GAME_ENDED_EVENT, p),
    };
}

/// `ludix://channel-selected`, only once the page is ready: until then its first `access_status`
/// reads the selection anyway.
fn announce_selected<R: Runtime>(app: &AppHandle<R>, game: &str, channel: &str) {
    if !app.state::<Core>().channels.inner().page_ready {
        return;
    }
    let _ = app.emit(
        CHANNEL_SELECTED_EVENT,
        ChannelSelected {
            game: game.into(),
            channel: channel.into(),
        },
    );
}

// ---------------------------------------------------------------------------------------------
// Names and texts
// ---------------------------------------------------------------------------------------------

/// The game's name players see: `values.games.<id>.name`, else `values.serverName`, else the id.
pub fn game_name(baked: &BakedConfig, id: &str) -> String {
    ludix_spec::names::game_display_name(&baked.values, id)
}

/// Who an invite link is from, for the question and the failure texts: the game whose project the link names. Without
/// one, the launcher's only game; else (an unknown game, or several to choose from) the launcher's own name
/// (`values.serverName`, else `product`), never a game that may be the wrong one.
fn invite_game_name(baked: &BakedConfig, project: Option<&str>, product: &str) -> String {
    let game = match (project, baked.system.games.as_slice()) {
        (Some(p), _) => game_of_project(baked, p),
        (None, [only]) => Some(only),
        (None, _) => None,
    };
    match game {
        Some(g) => game_name(baked, &g.id),
        None => launcher_name(baked, product),
    }
}

/// The launcher's own name: `values.serverName`, else `product`.
fn launcher_name(baked: &BakedConfig, product: &str) -> String {
    baked
        .values
        .get("serverName")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(product)
        .to_string()
}

/// `name` with its first letter in upper case (the label when the server's isn't known, R12).
pub fn capitalised(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// §8.5: "Beta isn't unlocked on this computer. Use the invite link from your email."
pub fn locked_text(label: &str) -> String {
    format!("{label} isn't unlocked on this computer. Use the invite link from your email.")
}

/// §8.6: "Your Beta access has ended."
fn ended_text(label: &str) -> String {
    format!("Your {label} access has ended.")
}

fn is_channel_name(c: &str) -> bool {
    tauri_plugin_ludix::registry::is_channel_name(c)
}

fn find_game<'a>(baked: &'a BakedConfig, id: &str) -> Option<&'a SystemGame> {
    baked.system.games.iter().find(|g| g.id == id)
}

/// The game of a server project: what invite links and `/play/v1` name, not the launcher's own game id.
fn game_of_project<'a>(baked: &'a BakedConfig, project: &str) -> Option<&'a SystemGame> {
    baked.system.games.iter().find(|g| g.project == project)
}

// ---------------------------------------------------------------------------------------------
// What is unlocked
// ---------------------------------------------------------------------------------------------

/// A channel some stored credentials open.
#[derive(Debug, Clone)]
struct Opened {
    label: String,
    /// In store order; the first one's credential is used for the channel's remote.
    invites: Vec<String>,
    /// Fetched through `/play/v1`. `false` only when every invite that opens it says the studio
    /// made it public again (fail-closed: any doubt keeps it private).
    private: bool,
    /// The first invite's `launchValues` for the channel.
    launch_values: serde_json::Map<String, serde_json::Value>,
}

/// Game id → channel → who opens it, from the stored credentials and their last known access. The default channel is
/// there only when it isn't simply the public CDN's: for a private game, and for a game of a card (the public CDN once
/// it is public, still behind the access check).
fn unlocked(
    baked: &BakedConfig,
    creds: &[StoredCredential],
    known: &BTreeMap<String, KnownAccess>,
) -> BTreeMap<String, BTreeMap<String, Opened>> {
    let mut out: BTreeMap<String, BTreeMap<String, Opened>> = BTreeMap::new();
    for c in creds {
        let Some(k) = known.get(&c.invite_id).filter(|k| k.project == c.project) else {
            continue;
        };
        let private_game = k.private_game();
        for g in baked.system.games.iter().filter(|g| g.project == k.project) {
            let own_default = private_game || baked.cards.contains_key(&g.id);
            let public_default = ChannelAccess {
                name: g.channel.clone(),
                label: String::new(),
                private: false,
                launch_values: Default::default(),
            };
            let listed = k.channels.iter().any(|ch| ch.name == g.channel);
            let added = (own_default && !private_game && !listed).then_some(&public_default);
            for ch in k.channels.iter().chain(added) {
                let usable = if ch.name == g.channel {
                    own_default
                } else {
                    is_channel_name(&ch.name)
                };
                if !usable {
                    continue;
                }
                let private = ch.private || private_game;
                let label = Some(ch.label.trim())
                    .filter(|l| !l.is_empty())
                    .map_or_else(|| capitalised(&ch.name), str::to_string);
                let o = out
                    .entry(g.id.clone())
                    .or_default()
                    .entry(ch.name.clone())
                    .or_insert_with(|| Opened {
                        label,
                        invites: Vec::new(),
                        private,
                        launch_values: ch.launch_values.clone(),
                    });
                o.invites.push(c.invite_id.clone());
                o.private |= private;
            }
        }
    }
    out
}

/// Whether `channel` of `project` is private by the rule of [`unlocked`]: unless every stored
/// invite that opens it says the studio made it public again.
fn merged_private(
    creds: &[StoredCredential],
    known: &BTreeMap<String, KnownAccess>,
    project: &str,
    channel: &str,
) -> bool {
    creds
        .iter()
        .filter(|c| c.project == project)
        .filter_map(|c| known.get(&c.invite_id).filter(|k| k.project == project))
        .any(|k| k.private_game() || k.channels.iter().any(|ch| ch.name == channel && ch.private))
}

/// The channels this computer may get now (last known access).
fn current<R: Runtime>(app: &AppHandle<R>) -> BTreeMap<String, BTreeMap<String, Opened>> {
    let core = app.state::<Core>();
    let creds = core.channels.credentials();
    unlocked(&core.baked(), &creds, &core.channels.store.known())
}

/// Size of the files a folder's `state.json` lists (0 when nothing is installed).
pub(crate) fn installed_bytes(dir: &Path) -> (bool, u64) {
    match LocalState::load(dir) {
        Ok(s) => (s.release_id.is_some(), s.installed_bytes()),
        Err(_) => (false, 0),
    }
}

fn channel_folder<R: Runtime>(app: &AppHandle<R>, game: &str, channel: &str) -> Option<PathBuf> {
    app.ludix()
        .channel_install_dir(game, Some(channel))
        .ok()
        .flatten()
}

// ---------------------------------------------------------------------------------------------
// Applying access to the plugin
// ---------------------------------------------------------------------------------------------

/// Give the plugin what the current access allows: folders and `PlayFetcher` remotes for unlocked
/// channels, a refusing remote for channels that lost access, and live as the selection where the
/// selected channel is gone. Private games join and leave the list with it, and the page is told last, when every game on
/// the list has its access ([`crate::private_games::publish`]).
/// Returns the games and channels that lost access since the last call (the caller decides whether that
/// is news for the player). Never deletes a game's files. While `access.bin` can't be read for now (another program holds
/// it, say) nothing changes: the access isn't gone.
pub(crate) fn apply<R: Runtime>(app: &AppHandle<R>) -> Vec<Notice> {
    let core = app.state::<Core>();
    let ch = &core.channels;
    let Some(api) = ch.api.clone() else {
        return Vec::new();
    };
    let _serial = ch.serial();
    let creds = match ch.store.load() {
        Ok(list) => list,
        // Set aside: that access really is gone.
        Err(e @ StoreError::Unreadable(_)) => {
            log(&format!("stored access: {e}"));
            Vec::new()
        }
        Err(e @ StoreError::Io(_)) => {
            log(&format!("stored access: {e}; everything stays as it is"));
            close_unopened(app);
            crate::private_games::publish(app);
            return Vec::new();
        }
    };
    let known = ch.store.known();
    let synced = crate::private_games::sync(app, Some((&creds, &known)));
    let baked = crate::private_games::listed(&core);
    let open = unlocked(&baked, &creds, &known);
    let ludix = app.ludix();
    let mut lost = synced.ended;
    let mut inner = ch.inner();
    for id in &synced.reset {
        inner.remotes.retain(|(g, _), _| g != id);
        inner.closed.retain(|(g, _)| g != id);
        inner.dirs.retain(|(g, _)| g != id);
    }

    // Folders: every channel the player has a folder for, and every unlocked one.
    let saved_dirs = core.prefs().channel_dirs.clone();
    for g in &baked.system.games {
        let mut wanted: BTreeMap<String, String> = saved_dirs
            .get(&g.id)
            .map(|m| m.keys().map(|c| (c.clone(), capitalised(c))).collect())
            .unwrap_or_default();
        let others = open.get(&g.id).into_iter().flatten();
        for (name, o) in others.filter(|(name, _)| **name != g.channel) {
            wanted.insert(name.clone(), o.label.clone());
        }
        for (name, label) in wanted {
            ensure_dir(app, &core, &mut inner, g, &name, &label);
        }
    }

    // Remotes.
    for g in &baked.system.games {
        for (name, o) in open.get(&g.id).into_iter().flatten() {
            let key = (g.id.clone(), name.clone());
            let invite = &o.invites[0];
            let Some(cred) = creds.iter().find(|c| &c.invite_id == invite) else {
                continue;
            };
            // The same credential (a redeem of the same invite replaces it) and the same privacy
            // (the studio can make a channel public again, or private) keep the remote. A new one
            // is only used from the next operation on: one already running keeps its remote.
            if let Some(a) = inner.remotes.get_mut(&key) {
                if a.credential == cred.credential && a.private == o.private {
                    a.label = o.label.clone();
                    continue;
                }
            }
            let remote = channel_remote(app, &api, g, name, cred, o.private);
            if let Err(e) = ludix.set_remote(&g.id, name, remote) {
                // Fail closed: never left on an older remote, or with none.
                log(&format!("game {:?} channel {name:?}: {e}", g.id));
                inner.remotes.remove(&key);
                close(app, &key);
                inner.closed.insert(key);
                continue;
            }
            inner.closed.remove(&key);
            inner.remotes.insert(
                key,
                Applied {
                    credential: cred.credential.clone(),
                    private: o.private,
                    label: o.label.clone(),
                },
            );
        }
    }
    let gone: Vec<Key> = inner
        .remotes
        .keys()
        .filter(|(g, c)| !open.get(g).is_some_and(|m| m.contains_key(c)))
        .cloned()
        .collect();
    for key in gone {
        let label = inner.remotes.remove(&key).expect("listed").label;
        let default = find_game(&baked, &key.0).is_some_and(|g| g.channel == key.1);
        if default && !baked.cards.contains_key(&key.0) {
            // A built-in game: read like any public one again.
            if let Err(e) = ludix.remove_remote(&key.0, &key.1) {
                log(&format!("game {:?}: {e}", key.0));
            }
            continue;
        }
        close(app, &key);
        if default {
            continue;
        }
        inner.closed.insert(key.clone());
        let (game, channel) = key;
        let installed = channel_folder(app, &game, &channel)
            .map(|d| installed_bytes(&d).1)
            .unwrap_or(0);
        lost.push(Notice::AccessEnded(AccessEnded {
            game,
            channel,
            label,
            installed_bytes: installed,
        }));
    }
    // Every other channel this computer knows of (a folder in `channelDirs`, or one closed
    // earlier) refuses everything, on every run: after a restart that follows lost access or an
    // unreadable `access.bin` it has no remote yet. No event: nothing changed for the player.
    let mut known: BTreeSet<Key> = inner.closed.clone();
    for (game, dirs) in &saved_dirs {
        known.extend(dirs.keys().map(|c| (game.clone(), c.clone())));
    }
    for key in known {
        let is_open = open.get(&key.0).is_some_and(|m| m.contains_key(&key.1));
        if !is_open && find_game(&baked, &key.0).is_some_and(|g| g.channel != key.1) {
            close(app, &key);
            inner.closed.insert(key);
        }
    }
    drop(inner);

    // The selection follows access; that of a game that isn't in the launcher now is kept.
    let mut prefs = core.prefs();
    let before = prefs.selected_channels.len();
    prefs.selected_channels.retain(|g, c| {
        find_game(&baked, g).is_none() || open.get(g).is_some_and(|m| m.contains_key(c))
    });
    if prefs.selected_channels.len() != before {
        if let Err(e) = crate::prefs::save(&core.prefs_path, &prefs) {
            log(&format!("saving the selected channels: {e}"));
        }
    }
    drop(prefs);
    crate::private_games::publish(app);
    lost
}

/// Every channel in `channelDirs` that has no remote yet in this run refuses everything until the access is known: a
/// private channel is never asked for on the public CDN.
fn close_unopened<R: Runtime>(app: &AppHandle<R>) {
    let core = app.state::<Core>();
    let baked = crate::private_games::listed(&core);
    let saved_dirs = core.prefs().channel_dirs.clone();
    let mut inner = core.channels.inner();
    for g in &baked.system.games {
        for name in saved_dirs.get(&g.id).into_iter().flat_map(|m| m.keys()) {
            let key = (g.id.clone(), name.clone());
            if *name != g.channel && !inner.remotes.contains_key(&key) {
                close(app, &key);
                inner.closed.insert(key);
            }
        }
    }
}

/// Give the plugin the channel's folder once per run: the saved one, else `<live> (<Label>)`,
/// which is then saved so the channel keeps it.
fn ensure_dir<R: Runtime>(
    app: &AppHandle<R>,
    core: &Core,
    inner: &mut Inner,
    g: &SystemGame,
    name: &str,
    label: &str,
) {
    let key = (g.id.clone(), name.to_string());
    if inner.dirs.contains(&key) {
        return;
    }
    let ludix = app.ludix();
    let saved = core
        .prefs()
        .channel_dirs
        .get(&g.id)
        .and_then(|m| m.get(name))
        .cloned();
    let dir = match &saved {
        Some(d) => d.clone(),
        None => {
            let Ok(Some(live)) = ludix.channel_install_dir(&g.id, None) else {
                return;
            };
            match tauri_plugin_ludix::config::channel_dir(&live, label) {
                Ok(d) => display(&d),
                // The player chooses (channel_install_info says so).
                Err(_) => return,
            }
        }
    };
    let set = ludix.set_channel_dir(&g.id, name, &dir);
    if let (Err(e), Some(_)) = (&set, &saved) {
        // The player's folder can't be used now (e.g. it overlaps live after live moved): never
        // put the channel somewhere else silently; it waits for a new choice (`needsChoice`).
        log(&format!(
            "game {:?} channel {name:?}: saved folder {dir:?} refused ({e}); a folder must be chosen",
            g.id
        ));
        match ludix.require_channel_dir_choice(&g.id, name) {
            Ok(()) => {
                inner.dirs.insert(key);
            }
            Err(e) => log(&format!("game {:?} channel {name:?}: {e}", g.id)),
        }
        return;
    }
    match set {
        Ok(_) => {
            inner.dirs.insert(key);
            if saved.is_none() {
                let mut prefs = core.prefs();
                prefs
                    .channel_dirs
                    .entry(g.id.clone())
                    .or_default()
                    .insert(name.to_string(), dir);
                if let Err(e) = crate::prefs::save(&core.prefs_path, &prefs) {
                    log(&format!("saving the channel folders: {e}"));
                }
            }
        }
        Err(e) => log(&format!(
            "game {:?} channel {name:?}: folder {dir:?}: {e}",
            g.id
        )),
    }
}

/// A path as players and prefs see it (no `\\?\` prefix).
fn display(p: &Path) -> String {
    dunce::simplified(p).to_string_lossy().into_owned()
}

/// Make `key`'s remote refuse every request (access ended or left): its files are never fetched
/// from anywhere else, and the plugin's error says the access ended.
fn close<R: Runtime>(app: &AppHandle<R>, key: &Key) {
    let core = app.state::<Core>();
    let baked = crate::private_games::listed(&core);
    let Some(g) = find_game(&baked, &key.0) else {
        return;
    };
    let Ok(public_key) = PublicKey::from_base64(&g.public_key) else {
        return;
    };
    let remote = Remote::new(
        Arc::new(Refusing::Denied("ended".into())),
        g.project.clone(),
        public_key,
    );
    if let Err(e) = app.ludix().set_remote(&key.0, &key.1, remote) {
        log(&format!("game {:?} channel {:?}: {e}", key.0, key.1));
    }
}

/// The remote of an unlocked `channel`, using `cred`, that checks `/access` before each read of
/// the channel pointer (the start of every update, check and verify) and reports a refused
/// credential back to the launcher. A private channel reads `/play/v1` through a `PlayFetcher`
/// with the credential; one the studio made public again (`private: false`) reads the public CDN
/// through the plugin's own CDN fetcher, as the default channel does, and the CDN never gets the
/// credential (only the `/access` check, on `system.api`, does).
fn channel_remote<R: Runtime>(
    app: &AppHandle<R>,
    api: &Url,
    g: &SystemGame,
    channel: &str,
    cred: &StoredCredential,
    private: bool,
) -> Remote {
    let core = app.state::<Core>();
    let key = PublicKey::from_base64(&g.public_key);
    let fetcher: Arc<dyn Fetcher> = match (access::device_hash(&cred.project), &key) {
        (Ok(device), Ok(_)) => {
            let inner: Arc<dyn Fetcher> = if private {
                Arc::new(
                    PlayFetcher::with_device(api.clone(), cred.credential.clone(), device.clone())
                        .for_channel(g.project.clone(), channel),
                )
            } else {
                app.ludix().cdn_fetcher(&g.project)
            };
            let app = app.clone();
            let refused = (cred.invite_id.clone(), cred.credential.clone());
            Arc::new(Checked {
                inner,
                private,
                client: core.channels.client.clone().expect("enabled"),
                store: core.channels.store.clone(),
                cred: DeviceCredential {
                    credential: cred.credential.clone(),
                    device,
                },
                invite: cred.invite_id.clone(),
                project: g.project.clone(),
                default: channel == g.channel,
                from_card: crate::private_games::listed(&core)
                    .cards
                    .contains_key(&g.id),
                pointer: format!("p/{}/channels/{channel}.json", g.project),
                channel: channel.to_string(),
                on_lost: Arc::new(move |drop_it: bool| {
                    lost_access(&app, drop_it.then_some((&refused.0, &refused.1)))
                }),
            })
        }
        (Err(e), _) => {
            log(&format!("device id: {e}"));
            Arc::new(Refusing::Unavailable)
        }
        (_, Err(e)) => {
            log(&format!("game {:?}: public key: {e}", g.id));
            Arc::new(Refusing::Unavailable)
        }
    };
    // The key was checked when the plugin registered the game.
    let key = key.unwrap_or_else(|_| PublicKey::from_base64(&g.public_key).expect("valid key"));
    Remote::new(fetcher, g.project.clone(), key)
}

/// The server refused `(invite, credential)` (or, with `None`, changed what an invite opens):
/// forget the credential (unless a newer redeem of the invite replaced it), update the plugin and
/// tell the player about each channel that is gone.
fn lost_access<R: Runtime>(app: &AppHandle<R>, refused: Option<(&String, &String)>) {
    let core = app.state::<Core>();
    if let Some((invite, credential)) = refused {
        if let Err(e) = core.channels.store.remove_if(invite, credential) {
            log(&format!("could not remove a refused credential ({e})"));
        }
    }
    for ended in apply(app) {
        notify(app, ended);
    }
}

/// A fetcher that refuses everything: `Denied` for a channel whose access ended, `Unavailable`
/// when the credential can't be used on this computer (no device id).
enum Refusing {
    Denied(String),
    Unavailable,
}

#[async_trait::async_trait]
impl Fetcher for Refusing {
    async fn get(&self, _rel: &str) -> Result<Bytes, CoreError> {
        Err(match self {
            Refusing::Denied(code) => CoreError::AccessDenied(code.clone()),
            // Logged where the remote was made; the player sees the our-fault text.
            Refusing::Unavailable => CoreError::Play {
                status: 500,
                code: "device_id".into(),
                message: OUR_FAULT.into(),
            },
        })
    }
}

/// Called with `true` when the server refused the credential, `false` when what it opens changed
/// (the channel is gone, or was made public or private).
type OnLost = Arc<dyn Fn(bool) + Send + Sync>;

/// The channel's fetcher (a [`PlayFetcher`], or the CDN for a public channel) plus the access check
/// before each pointer read.
struct Checked {
    inner: Arc<dyn Fetcher>,
    /// `inner` reads `/play/v1` (else the public CDN).
    private: bool,
    /// The game's project (what `apply` merges per channel).
    project: String,
    /// The game's default channel.
    default: bool,
    /// The game is in the launcher because of its card.
    from_card: bool,
    client: PlayClient,
    store: AccessStore,
    cred: DeviceCredential,
    invite: String,
    channel: String,
    /// `p/<pid>/channels/<channel>.json`.
    pointer: String,
    on_lost: OnLost,
}

impl Checked {
    fn refused(&self, e: CoreError) -> CoreError {
        if matches!(e, CoreError::AccessDenied(_)) {
            (self.on_lost)(true);
        }
        e
    }

    /// `/access` for this credential. Offline (or any answer that isn't a verdict) goes on with
    /// the last known access: the pointer request is checked by the server anyway.
    async fn check_access(&self) -> Result<(), CoreError> {
        let Ok(mut results) = self.client.access(std::slice::from_ref(&self.cred)).await else {
            return Ok(());
        };
        match results.pop() {
            Some(AccessResult::Granted(k)) => {
                // The default channel of a game that became public needs no invite any more.
                let still = (k.channels.iter().any(|c| c.name == self.channel)
                    || (self.default && !k.private_game()))
                    && !(self.from_card && k.game_removed());
                if let Err(e) = self.store.set_known(&self.invite, k) {
                    log(&format!("saving the known access: {e}"));
                }
                if !still {
                    (self.on_lost)(false);
                    return Err(CoreError::AccessDenied("ended".into()));
                }
                // Compared with what `apply` would now merge over every invite, so a stale other
                // invite never re-applies on each read.
                let merged = merged_private(
                    &self.store.load().unwrap_or_default(),
                    &self.store.known(),
                    &self.project,
                    &self.channel,
                );
                if merged != self.private {
                    // Made public or private since the last refresh: the next operation gets the
                    // other remote; this one keeps its own.
                    (self.on_lost)(false);
                }
                Ok(())
            }
            Some(AccessResult::Denied { code }) => Err(self.refused(CoreError::AccessDenied(code))),
            None => Ok(()),
        }
    }
}

#[async_trait::async_trait]
impl Fetcher for Checked {
    async fn get(&self, rel: &str) -> Result<Bytes, CoreError> {
        if rel.split('?').next() == Some(self.pointer.as_str()) {
            self.check_access().await?;
        }
        self.inner.get(rel).await.map_err(|e| self.refused(e))
    }

    async fn prepare(&self, rels: &[String]) -> Result<(), CoreError> {
        self.inner.prepare(rels).await.map_err(|e| self.refused(e))
    }
}

// ---------------------------------------------------------------------------------------------
// Start, refresh, arguments and URIs
// ---------------------------------------------------------------------------------------------

/// Ask the server what every stored credential opens: record it, drop refused credentials, then
/// [`apply`] and send `ludix://access-ended` for each channel lost. Returns `true` when the server
/// couldn't be reached (the last known access stays in use).
pub(crate) async fn refresh<R: Runtime>(app: &AppHandle<R>) -> bool {
    let core = app.state::<Core>();
    let Some(client) = core.channels.client.clone() else {
        return false;
    };
    let creds = core.channels.credentials();
    let mut offline = false;
    if !creds.is_empty() {
        let devices: Result<Vec<DeviceCredential>, _> = creds
            .iter()
            .map(|c| {
                access::device_hash(&c.project).map(|device| DeviceCredential {
                    credential: c.credential.clone(),
                    device,
                })
            })
            .collect();
        match devices {
            Err(e) => {
                log(&format!("device id: {e}"));
                offline = true;
            }
            Ok(devices) => match client.access(&devices).await {
                Err(e) => {
                    log(&format!(
                        "access check at {}: {e}",
                        api_host(&core.built_in)
                    ));
                    offline = true;
                }
                Ok(results) => {
                    for (c, r) in creds.iter().zip(results) {
                        let done = match r {
                            AccessResult::Granted(k) => {
                                core.channels.store.set_known(&c.invite_id, k)
                            }
                            AccessResult::Denied { .. } => core
                                .channels
                                .store
                                .remove_if(&c.invite_id, &c.credential)
                                .map(|_| ()),
                        };
                        if let Err(e) = done {
                            log(&format!("stored access: {e}"));
                        }
                    }
                }
            },
        }
        if !offline {
            crate::private_games::fetch_cards(app).await;
        }
    }
    for ended in apply(app) {
        notify(app, ended);
    }
    offline
}

/// The arguments [`handle_args`] reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    pub game: Option<String>,
    pub channel: Option<String>,
    /// Arguments that look like a Ludix URI (`ludix-...:`), in order.
    pub uris: Vec<String>,
}

/// Read `--game <id>`, `--channel <name>` (or `--x=value`) and Ludix URIs from `argv` (whose first
/// item is the program and is skipped). Anything else is ignored.
pub fn parse_args(argv: &[String]) -> Args {
    let mut out = Args::default();
    let mut it = argv.iter().skip(1).peekable();
    while let Some(a) = it.next() {
        let mut flag = |name: &str| -> Option<Option<String>> {
            if a == name {
                return Some(it.next_if(|v| !v.starts_with("--")).cloned());
            }
            a.strip_prefix(name)
                .and_then(|r| r.strip_prefix('='))
                .map(|v| Some(v.to_string()))
        };
        if let Some(v) = flag("--channel") {
            out.channel = v.or(out.channel);
        } else if let Some(v) = flag("--game") {
            out.game = v.or(out.game);
        } else if a.len() > 6
            // `get`: byte 6 may fall inside a character (a Hebrew path); never slice there.
            && a.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("ludix-"))
            && a.contains(':')
        {
            out.uris.push(a.clone());
        }
    }
    out
}

/// Act on a launcher start's arguments (`argv` includes the program): `--channel`/`--game` select
/// a channel (a locked one opens live with a notice), and an unlock URI of this launcher's scheme
/// is redeemed in the background. What a second start passes on (single-instance) comes here too.
/// Does nothing without `system.api`, and before the core's setup ran (a second start that
/// arrives that early is ignored).
pub fn handle_args<R: Runtime>(app: &AppHandle<R>, argv: Vec<String>) {
    let Some(core) = app.try_state::<Core>() else {
        log("arguments of a second start arrived before setup; ignored");
        return;
    };
    if !core.channels.enabled() {
        return;
    }
    let args = parse_args(&argv);
    open_channel(app, &args);
    for uri in own_uris(app, &args) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { unlock(&app, &uri).await });
    }
}

/// The URIs of this launcher's scheme.
fn own_uris<R: Runtime>(app: &AppHandle<R>, args: &Args) -> Vec<String> {
    let core = app.state::<Core>();
    let scheme = &core.channels.scheme;
    args.uris
        .iter()
        .filter(|u| {
            u.split(':')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
        })
        .cloned()
        .collect()
}

/// `--channel`/`--game`: select the channel if it is unlocked; otherwise live, with a notice.
fn open_channel<R: Runtime>(app: &AppHandle<R>, args: &Args) {
    let Some(channel) = &args.channel else {
        return;
    };
    let baked = app.state::<Core>().baked();
    let game = match &args.game {
        Some(g) if find_game(&baked, g).is_none() => {
            log(&format!("--game {g:?}: no such game"));
            return;
        }
        Some(g) => g.clone(),
        None => baked.first_game_id().to_string(),
    };
    let default = find_game(&baked, &game)
        .expect("known game")
        .channel
        .clone();
    if *channel == default {
        select(app, &game, None);
        announce_selected(app, &game, channel);
        return;
    }
    if !is_channel_name(channel) {
        log(&format!("--channel {channel:?}: not a channel name"));
        return;
    }
    if current(app)
        .get(&game)
        .is_some_and(|m| m.contains_key(channel))
    {
        select(app, &game, Some(channel));
        announce_selected(app, &game, channel);
        return;
    }
    select(app, &game, None);
    notify(
        app,
        Notice::ChannelLocked(ChannelLocked {
            game,
            channel: channel.clone(),
            message: locked_text(&capitalised(channel)),
        }),
    );
}

/// Save the selected channel of `game` (`None`: the default one).
fn select<R: Runtime>(app: &AppHandle<R>, game: &str, channel: Option<&str>) {
    let core = app.state::<Core>();
    let mut prefs = core.prefs();
    let changed = match channel {
        Some(c) => {
            prefs
                .selected_channels
                .insert(game.into(), c.into())
                .as_deref()
                != Some(c)
        }
        None => prefs.selected_channels.remove(game).is_some(),
    };
    if changed {
        if let Err(e) = crate::prefs::save(&core.prefs_path, &prefs) {
            log(&format!("saving the selected channel: {e}"));
        }
    }
}

/// Redeem an unlock URI (§8.5): redeem with one device hash per game project, store the
/// credential, select the channel, then `ludix://unlocked`; any failure is `ludix://unlock-failed`
/// with the player text.
pub(crate) async fn unlock<R: Runtime>(app: &AppHandle<R>, uri: &str) {
    let core = app.state::<Core>();
    let Some(client) = core.channels.client.clone() else {
        return;
    };
    let failed = |message: String| notify(app, Notice::UnlockFailed(UnlockFailed { message }));
    let u = match crate::uri::parse_unlock(uri, &core.channels.scheme) {
        Ok(u) => u,
        Err(e) => {
            log(&format!("unlock link: {e}"));
            return failed(INVALID_LINK.into());
        }
    };
    let baked = core.baked();
    let shown = invite_game_name(&baked, u.game.as_deref(), &app.package_info().name);
    // A game this launcher doesn't have: a private one, whose name isn't known yet.
    let unknown = u
        .game
        .as_deref()
        .filter(|p| client.shows_private_games() && game_of_project(&baked, p).is_none());
    let hint = u
        .channel
        .as_deref()
        .map_or(ChannelHint::NONE, ChannelHint::name);
    // Before anything leaves the computer: the player agrees to this invite. One question at a time: a link that
    // comes while one is open is ignored.
    use std::sync::atomic::Ordering;
    if core.channels.asking.swap(true, Ordering::SeqCst) {
        log("invite link: ignored, the player is already being asked about one");
        return;
    }
    struct Asked<'a>(&'a std::sync::atomic::AtomicBool);
    impl Drop for Asked<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let asked = Asked(&core.channels.asking);
    let language = {
        let ui = core
            .channels
            .ui_language
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if ui.is_empty() {
            core.prefs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .language
                .clone()
        } else {
            ui
        }
    };
    let question = match unknown {
        Some(_) => private_game_question(&language, &shown),
        None => invite_question(&language, &shown, u.channel.as_deref()),
    };
    let join = ask(app, question).await;
    drop(asked);
    if !join {
        log("invite link: the player declined");
        return;
    }
    let mut projects: Vec<&str> = baked
        .system
        .games
        .iter()
        .map(|g| g.project.as_str())
        .chain(unknown)
        .collect();
    projects.sort();
    projects.dedup();
    let redeemed = async {
        let hashes = access::device_hashes(projects)?;
        client
            .redeem(
                &baked.system.launcher.project,
                &u.ticket,
                &hashes,
                &access::computer_name(),
            )
            .await
    };
    let r = match redeemed.await {
        Ok(r) => r,
        Err(e) => {
            log(&format!("redeem at {}: {e}", api_host(&baked)));
            return failed(e.player_text(&shown, hint));
        }
    };
    let was_listed = game_of_project(&baked, &r.project).is_some();
    if !was_listed && Some(r.project.as_str()) != unknown {
        log(&format!(
            "redeem: project {:?} isn't served here",
            r.project
        ));
        return failed(OUR_FAULT.into());
    }
    match core.channels.store.upsert(r.stored()) {
        Ok(Some(set_aside)) => log(&format!(
            "stored access was unreadable ({}); kept as {}",
            set_aside.reason,
            set_aside.path.display()
        )),
        Ok(None) => {}
        Err(e) => {
            log(&format!("storing the access: {e}"));
            return failed(OUR_FAULT.into());
        }
    }
    if let Err(e) = core.channels.store.set_known(&r.invite_id, r.known()) {
        log(&format!("saving the known access: {e}"));
    }
    crate::private_games::fetch_cards(app).await;
    for ended in apply(app) {
        notify(app, ended);
    }
    let baked = core.baked();
    let Some(game) = game_of_project(&baked, &r.project) else {
        use crate::private_games::Missing;
        log(&format!("redeem: no card for project {:?}", r.project));
        return failed(
            match (core.private.why_missing(&r.project), &r.game) {
                (Missing::Newer, _) | (_, None) => UPDATE_TO_PLAY,
                (_, Some(g)) if g.card.is_none() => NOT_IN_LAUNCHER,
                _ => OUR_FAULT,
            }
            .into(),
        );
    };
    let opened = current(app).remove(&game.id).unwrap_or_default();
    let chosen = u
        .channel
        .as_deref()
        .filter(|c| r.channels.iter().any(|x| x.name == *c))
        .and_then(|c| opened.get_key_value(c))
        .or_else(|| {
            r.channels
                .iter()
                .find_map(|x| opened.get_key_value(x.name.as_str()))
        });
    match chosen {
        Some((name, _)) if *name == game.channel || (!was_listed && opened.contains_key(name)) => {
            let channel = Some(name.clone()).filter(|c| *c != game.channel);
            select(app, &game.id, channel.as_deref());
            notify(
                app,
                Notice::GameAdded(GameAdded {
                    game: game.id.clone(),
                    name: game_name(&baked, &game.id),
                    channel,
                }),
            );
        }
        Some((name, o)) => {
            select(app, &game.id, Some(name));
            notify(
                app,
                Notice::Unlocked(Unlocked {
                    game: game.id.clone(),
                    channel: name.clone(),
                    label: o.label.clone(),
                }),
            );
        }
        // The invite opens nothing this launcher can show.
        None => failed(format!(
            "This invite can't be used right now. Ask the {} team.",
            game_name(&baked, &game.id)
        )),
    }
}

/// Start-up (from the core's setup): apply the last known access, act on `--channel`/`--game`,
/// then in the background check access with the server and redeem any unlock URI. `args` are the
/// start's arguments without the program.
pub(crate) fn start<R: Runtime>(app: &AppHandle<R>, args: Vec<String>) {
    if !app.state::<Core>().channels.enabled() {
        return;
    }
    // Every kept card first, so a game whose access ended meanwhile leaves the way it always does.
    let _ = crate::private_games::sync(app, None);
    for ended in apply(app) {
        notify(app, ended);
    }
    let argv: Vec<String> = std::iter::once(String::new()).chain(args).collect();
    let args = parse_args(&argv);
    open_channel(app, &args);
    let uris = own_uris(app, &args);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        refresh(&app).await;
        for uri in uris {
            unlock(&app, &uri).await;
        }
        app.state::<Core>()
            .channels
            .started
            .store(true, std::sync::atomic::Ordering::SeqCst);
    });
}

/// Whether the start-up work [`start`] runs in the background (the access check and any unlock
/// URI) has finished; `true` when private channels are off or the core isn't set up. For tests,
/// which must not change stored access while that check can still record the server's answer.
#[doc(hidden)]
pub fn startup_finished<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Core>().is_none_or(|core| {
        !core.channels.enabled()
            || core
                .channels
                .started
                .load(std::sync::atomic::Ordering::SeqCst)
    })
}

/// The main window to the front (a second start of the launcher).
pub fn bring_to_front<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

// ---------------------------------------------------------------------------------------------
// Commands (the logic; `commands.rs` holds the IPC wrappers)
// ---------------------------------------------------------------------------------------------

use tauri_plugin_ludix::error::{Error, ErrorKind};

/// A channel command on a launcher without `system.api`: the detail is logged, the player sees the
/// our-fault text.
fn not_available() -> Error {
    log("this launcher has no private channels (no system.api)");
    Error::new(ErrorKind::NotConfigured, OUR_FAULT)
}

/// A channel command's technical failure as the player sees it: `Invalid`, `Io` and
/// `NotConfigured` are logged (`what` says where) and shown as the our-fault text; every other kind
/// (`Busy`, `GameRunning`, `AccessEnded`, ...) is kept. Only for errors of the plugin, the core,
/// prefs and the system, never for the spec texts made here.
pub(crate) fn ours(what: &str, e: Error) -> Error {
    match e.kind {
        ErrorKind::Invalid | ErrorKind::Io | ErrorKind::NotConfigured => {
            log(&format!("{what}: {e}"));
            Error::new(e.kind, OUR_FAULT)
        }
        _ => e,
    }
}

/// A desktop shortcut that couldn't be made (raw COM or io text): logged, the our-fault text.
fn shortcut_failure(e: std::io::Error) -> Error {
    let kind = if e.kind() == std::io::ErrorKind::Unsupported {
        ErrorKind::NotConfigured
    } else {
        ErrorKind::Io
    };
    ours("desktop shortcut", Error::new(kind, e.to_string()))
}

/// The game, or `NotConfigured` with the our-fault text (an id the page shouldn't have).
fn game_of(core: &Core, game: &str) -> Result<SystemGame, Error> {
    find_game(&core.baked(), game)
        .cloned()
        .ok_or_else(|| ours("channel command", Error::not_configured(game)))
}

/// `access_status`: every game's channels after a fresh `/access` call.
pub(crate) async fn access_status<R: Runtime>(app: &AppHandle<R>) -> Vec<GameAccess> {
    if !app.state::<Core>().channels.enabled() {
        return Vec::new();
    }
    let offline = refresh(app).await;
    let core = app.state::<Core>();
    let open = current(app);
    let (selected, saved_dirs) = {
        let p = core.prefs();
        (p.selected_channels.clone(), p.channel_dirs.clone())
    };
    let ludix = app.ludix();
    let baked = core.baked();
    baked
        .system
        .games
        .iter()
        .map(|g| {
            let opened = open.get(&g.id).cloned().unwrap_or_default();
            let installed = |c: Option<&str>| {
                ludix
                    .channel_install_dir(&g.id, c)
                    .ok()
                    .flatten()
                    .is_some_and(|d| installed_bytes(&d).0)
            };
            let mut channels = vec![ChannelInfo {
                name: g.channel.clone(),
                label: capitalised(&g.channel),
                default: true,
                unlocked: !baked.cards.contains_key(&g.id) || opened.contains_key(&g.channel),
                installed: installed(None),
            }];
            let mut names: BTreeSet<&String> = opened.keys().collect();
            names.extend(saved_dirs.get(&g.id).into_iter().flat_map(|m| m.keys()));
            names.remove(&g.channel);
            for name in names {
                let o = opened.get(name);
                let is_installed = installed(Some(name));
                if o.is_none() && !is_installed {
                    continue;
                }
                channels.push(ChannelInfo {
                    name: name.clone(),
                    label: o.map_or_else(|| capitalised(name), |o| o.label.clone()),
                    default: false,
                    unlocked: o.is_some(),
                    installed: is_installed,
                });
            }
            GameAccess {
                game: g.id.clone(),
                selected: selected
                    .get(&g.id)
                    .filter(|c| opened.contains_key(*c))
                    .cloned()
                    .unwrap_or_else(|| g.channel.clone()),
                offline,
                channels,
            }
        })
        .collect()
}

/// `set_channel`: select an unlocked channel, or the default one.
pub(crate) fn set_channel<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Result<(), Error> {
    let core = app.state::<Core>();
    let g = game_of(&core, game)?;
    if channel == g.channel {
        select(app, game, None);
        return Ok(());
    }
    if !core.channels.enabled() {
        return Err(not_available());
    }
    if !current(app)
        .get(game)
        .is_some_and(|m| m.contains_key(channel))
    {
        return Err(Error::invalid(locked_text(&capitalised(channel))));
    }
    select(app, game, Some(channel));
    Ok(())
}

/// Where an unlocked channel's served values come from (see `launch_values`).
pub(crate) enum ValuesSource {
    /// A private channel: its last known `/access` answer.
    Private(serde_json::Map<String, serde_json::Value>),
    /// Made public again: the CDN file, like the default channel.
    Public,
}

/// The source of the served values of `channel` (not the default one), `None` while it is not unlocked.
pub(crate) fn values_source<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Option<ValuesSource> {
    let open = current(app);
    let o = open.get(game)?.get(channel)?;
    Some(if o.private {
        ValuesSource::Private(o.launch_values.clone())
    } else {
        ValuesSource::Public
    })
}

/// `play` of a channel other than the default one: only while it is unlocked (§8.6).
pub(crate) fn check_playable<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Result<(), Error> {
    let core = app.state::<Core>();
    if !core.channels.enabled() {
        return Err(not_available());
    }
    if current(app)
        .get(game)
        .is_some_and(|m| m.contains_key(channel))
    {
        return Ok(());
    }
    let label = capitalised(channel);
    let had_it = core
        .channels
        .inner()
        .closed
        .contains(&(game.into(), channel.into()))
        || core
            .prefs()
            .channel_dirs
            .get(game)
            .is_some_and(|m| m.contains_key(channel));
    Err(if had_it {
        Error::new(ErrorKind::AccessEnded, ended_text(&label))
    } else {
        Error::invalid(locked_text(&label))
    })
}

/// `forget_access` ("Leave Beta", ruling R3): every credential that opens the channel leaves its
/// invite (`DELETE /device`) and is removed; other credentials and every file stay.
pub(crate) async fn forget_access<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Result<(), Error> {
    let core = app.state::<Core>();
    let g = game_of(&core, game)?;
    let known = core.channels.store.known();
    leave(app, &g, ChannelHint::name(channel), |c| {
        c.project == g.project
            && known.get(&c.invite_id).is_some_and(|k| {
                k.project == g.project && k.channels.iter().any(|x| x.name == channel)
            })
    })
    .await
}

/// `leave_game` ("Leave Vega Rift"): every invite to the private game is given up. The game leaves the launcher; its
/// files stay (`kept_files`).
pub(crate) async fn leave_game<R: Runtime>(app: &AppHandle<R>, game: &str) -> Result<(), Error> {
    let core = app.state::<Core>();
    let g = game_of(&core, game)?;
    if !core.baked().cards.contains_key(game) {
        log(&format!("leave_game: {game:?} is not a private game"));
        return Err(Error::invalid(OUR_FAULT));
    }
    leave(app, &g, ChannelHint::NONE, |c| c.project == g.project).await
}

/// Gives up each stored invite `which` picks.
async fn leave<R: Runtime>(
    app: &AppHandle<R>,
    g: &SystemGame,
    hint: ChannelHint<'_>,
    which: impl Fn(&StoredCredential) -> bool,
) -> Result<(), Error> {
    let core = app.state::<Core>();
    let Some(client) = core.channels.client.clone() else {
        return Err(not_available());
    };
    let leaving: Vec<StoredCredential> = core
        .channels
        .credentials()
        .into_iter()
        .filter(which)
        .collect();
    let shown = game_name(&core.baked(), &g.id);
    let result = async {
        for c in &leaving {
            let device = access::device_hash(&c.project)?;
            client
                .leave(&DeviceCredential {
                    credential: c.credential.clone(),
                    device,
                })
                .await?;
            if let Err(e) = core.channels.store.remove_invite(&c.invite_id) {
                log(&format!("removing the access: {e}"));
            }
        }
        Ok::<(), PlayError>(())
    }
    .await;
    // What was left so far stays left, even when a later one failed.
    let _ = apply(app);
    result.map_err(|e| {
        log(&format!("leaving {:?}: {e}", g.id));
        Error::new(ErrorKind::Network, e.player_text(&shown, hint))
    })
}

/// `channel_install_info`.
pub(crate) async fn install_info<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Result<InstallInfo, Error> {
    // A locked channel is refused before anything is read about it (R15): the same answer as `play`.
    let is_default = game_of(&app.state::<Core>(), game)?.channel == channel;
    if !is_default {
        check_playable(app, game, channel)?;
    }
    let ludix = app.ludix();
    let dir = ludix
        .channel_install_dir(game, Some(channel))
        .map_err(|e| ours("channel_install_info", e))?;
    let Some(dir) = dir else {
        return Ok(InstallInfo {
            dir: None,
            needs_choice: true,
            installed: false,
            installed_bytes: 0,
            needed_bytes: None,
            no_build: None,
            free_bytes: None,
            drive: None,
        });
    };
    let (installed, bytes) = installed_bytes(&dir);
    let (needed_bytes, no_build) = match ludix.check(game, Some(channel)).await {
        Ok(CheckResultDto::UpdateAvailable { download_bytes, .. }) => (Some(download_bytes), None),
        Ok(CheckResultDto::NoBuild(why)) => (None, Some(why)),
        Ok(_) => (Some(0), None),
        Err(_) => (None, None),
    };
    Ok(InstallInfo {
        dir: Some(display(&dir)),
        needs_choice: false,
        installed,
        installed_bytes: bytes,
        needed_bytes,
        no_build,
        free_bytes: disk::free_bytes(&dir),
        drive: disk::drive(&dir),
    })
}

/// `set_channel_dir`: the player's folder for a channel, remembered in `channelDirs`.
pub(crate) fn set_channel_dir<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
    dir: &str,
) -> Result<ChannelDir, Error> {
    let core = app.state::<Core>();
    // Locks in the order `apply` takes them: channel state, then prefs.
    let mut inner = core.channels.inner();
    let mut prefs = core.prefs();
    let canonical = app
        .ludix()
        .set_channel_dir(game, channel, dir)
        .map_err(|e| ours("set_channel_dir", e))?;
    prefs
        .channel_dirs
        .entry(game.to_string())
        .or_default()
        .insert(channel.to_string(), dir.to_string());
    inner.dirs.insert((game.to_string(), channel.to_string()));
    crate::prefs::save(&core.prefs_path, &prefs)
        .map_err(|e| ours("set_channel_dir: saving prefs", e.into()))?;
    Ok(ChannelDir {
        dir: display(&canonical),
    })
}

/// `remove_channel`: the channel's managed files, `.ludix/` and the folder if it ends up empty
/// (never the default channel, never unmanaged files); its folder is forgotten. An unlocked channel
/// gets its sibling folder again for a later install.
pub(crate) fn remove_channel<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Result<tauri_plugin_ludix::events::ClearedChannelDto, Error> {
    let core = app.state::<Core>();
    let g = game_of(&core, game)?;
    if channel == g.channel {
        log(&format!(
            "game {game:?}: the default channel can't be removed"
        ));
        return Err(Error::invalid(OUR_FAULT));
    }
    let out = app
        .ludix()
        .clear_channel(game, channel)
        .map_err(|e| ours("remove_channel", e))?;
    let key = (game.to_string(), channel.to_string());
    let was_closed = {
        let mut inner = core.channels.inner();
        inner.dirs.remove(&key);
        inner.remotes.remove(&key);
        inner.closed.contains(&key)
    };
    if was_closed {
        // `clear_channel` dropped the refusing remote too.
        close(app, &key);
    }
    {
        let mut prefs = core.prefs();
        let emptied = prefs.channel_dirs.get_mut(game).is_some_and(|m| {
            m.remove(channel);
            m.is_empty()
        });
        if emptied {
            prefs.channel_dirs.remove(game);
        }
        crate::prefs::save(&core.prefs_path, &prefs)
            .map_err(|e| ours("remove_channel: saving prefs", e.into()))?;
    }
    let _ = apply(app);
    Ok(out)
}

/// `create_channel_shortcut`: "<Game> (<Label>).lnk" on the desktop, starting this launcher with
/// `--channel <name>` (plus `--game <id>` when it serves several games). Returns its path.
pub(crate) fn create_shortcut<R: Runtime>(
    app: &AppHandle<R>,
    game: &str,
    channel: &str,
) -> Result<String, Error> {
    let core = app.state::<Core>();
    let g = game_of(&core, game)?;
    if !core.channels.enabled() {
        return Err(not_available());
    }
    let open = current(app);
    let Some(o) = open
        .get(game)
        .and_then(|m| m.get(channel))
        .filter(|_| channel != g.channel)
    else {
        return Err(Error::invalid(locked_text(&capitalised(channel))));
    };
    let several = core.baked().system.games.len() > 1;
    let args = shortcut::arguments(channel, several.then_some(game));
    let made = (|| {
        let exe = std::env::current_exe()?;
        let desktop = shortcut::desktop()?;
        shortcut::create(
            &desktop,
            &game_name(&core.baked(), game),
            &o.label,
            &exe,
            &args,
        )
    })();
    made.map(|p| display(&p)).map_err(shortcut_failure)
}

// ---------------------------------------------------------------------------------------------
// URI scheme registration
// ---------------------------------------------------------------------------------------------

/// Register this launcher's URI scheme for the current user, pointing at the running exe (spec
/// §8.4: at each start, to fix a broken or moved install). Only with `system.api`; failures are
/// logged, never fatal. A no-op off Windows.
pub fn register_scheme_at_start(baked: &BakedConfig, product: &str) {
    if baked.system.api.is_none() {
        return;
    }
    let scheme = crate::uri::uri_scheme(&baked.system.launcher.project);
    let done = std::env::current_exe().and_then(|exe| scheme::register(&scheme, product, &exe));
    if let Err(e) = done {
        log(&format!("registering the {scheme}: link scheme: {e}"));
    }
}

/// `HKCU\Software\Classes\<scheme>` (what the NSIS installer writes, §8.4).
pub mod scheme {
    use std::path::Path;

    /// The open command written for the scheme.
    pub fn command(exe: &Path) -> String {
        format!("\"{}\" \"%1\"", exe.display())
    }

    #[cfg(windows)]
    pub fn register(scheme: &str, product: &str, exe: &Path) -> std::io::Result<()> {
        let root = format!(r"Software\Classes\{scheme}");
        set(&root, None, &format!("URL:{product}"))?;
        set(&root, Some("URL Protocol"), "")?;
        set(
            &format!(r"{root}\DefaultIcon"),
            None,
            &format!("\"{}\",0", exe.display()),
        )?;
        set(&format!(r"{root}\shell\open\command"), None, &command(exe))
    }

    #[cfg(not(windows))]
    pub fn register(_scheme: &str, _product: &str, _exe: &Path) -> std::io::Result<()> {
        Ok(())
    }

    /// The default value of `HKCU\<key>`, or `None` when it isn't there.
    #[cfg(windows)]
    pub fn read(key: &str) -> Option<String> {
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ,
        };
        let key = wide(key);
        let mut buf = vec![0u16; 2048];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: NUL-terminated key; `buf` holds `len` bytes.
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return None;
        }
        let n = (len as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    /// Delete `HKCU\<key>` and everything under it.
    #[cfg(windows)]
    pub fn delete(key: &str) -> std::io::Result<()> {
        use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
        let key = wide(key);
        // SAFETY: NUL-terminated key.
        let rc = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
        if rc != 0 && rc != 2 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        Ok(())
    }

    #[cfg(windows)]
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    #[cfg(windows)]
    fn set(key: &str, name: Option<&str>, value: &str) -> std::io::Result<()> {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
            REG_OPTION_NON_VOLATILE, REG_SZ,
        };
        let key = wide(key);
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: NUL-terminated key; `h` is written on success and closed below.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut h,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        let name = name.map(wide);
        let data = wide(value);
        // SAFETY: `h` is open; `data` is `data.len() * 2` bytes including the NUL.
        let rc = unsafe {
            let rc = RegSetValueExW(
                h,
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            );
            RegCloseKey(h);
            rc
        };
        if rc != 0 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Disk
// ---------------------------------------------------------------------------------------------

mod disk {
    use std::path::{Component, Path, Prefix};

    /// `"D:"` for a folder on drive D.
    pub fn drive(dir: &Path) -> Option<String> {
        match dir.components().next()? {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    Some(format!("{}:", (d as char).to_ascii_uppercase()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Free bytes for the current user on the volume of `dir` (or its nearest existing parent).
    #[cfg(windows)]
    pub fn free_bytes(dir: &Path) -> Option<u64> {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let existing = dir.ancestors().find(|p| p.is_dir())?;
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = existing.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut free = 0u64;
        // SAFETY: NUL-terminated path; out pointers are valid or null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(free)
    }

    #[cfg(not(windows))]
    pub fn free_bytes(_dir: &Path) -> Option<u64> {
        None
    }
}

// ---------------------------------------------------------------------------------------------
// Shortcuts
// ---------------------------------------------------------------------------------------------

/// Desktop shortcuts (`IShellLinkW` + `IPersistFile`, Windows only).
pub mod shortcut {
    use std::path::{Path, PathBuf};

    /// `<Game> (<Label>).lnk`, with characters Windows doesn't allow in file names (and control
    /// characters) turned into spaces, runs of spaces collapsed and outer spaces and dots trimmed.
    pub fn file_name(game: &str, label: &str) -> String {
        ludix_spec::names::shortcut_file_name(game, label)
    }

    /// The shortcut's arguments: `--channel <name>`, plus `--game <id>` for a launcher of several
    /// games. Names and ids are plain (`[a-z0-9-]`), so nothing needs quoting.
    pub fn arguments(channel: &str, game: Option<&str>) -> String {
        match game {
            Some(g) => format!("--channel {channel} --game {g}"),
            None => format!("--channel {channel}"),
        }
    }

    /// Write (or replace) `dir/<file_name(game, label)>` pointing at `exe` with `args`, starting in
    /// the exe's folder with its icon. Returns the shortcut's path.
    #[cfg(windows)]
    pub fn create(
        dir: &Path,
        game: &str,
        label: &str,
        exe: &Path,
        args: &str,
    ) -> std::io::Result<PathBuf> {
        let path = dir.join(file_name(game, label));
        let (lnk, exe, args) = (path.clone(), exe.to_path_buf(), args.to_string());
        with_com(move || {
            use windows::core::{Interface, HSTRING};
            use windows::Win32::System::Com::{
                CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER,
            };
            use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
            // SAFETY: COM is initialised on this thread (`with_com`); every string is an HSTRING.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(exe.as_os_str()))?;
                link.SetArguments(&HSTRING::from(args.as_str()))?;
                if let Some(parent) = exe.parent() {
                    link.SetWorkingDirectory(&HSTRING::from(parent.as_os_str()))?;
                }
                link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
                let file: IPersistFile = link.cast()?;
                file.Save(&HSTRING::from(lnk.as_os_str()), true)?;
            }
            Ok(())
        })?;
        Ok(path)
    }

    #[cfg(not(windows))]
    pub fn create(
        _dir: &Path,
        _game: &str,
        _label: &str,
        _exe: &Path,
        _args: &str,
    ) -> std::io::Result<PathBuf> {
        Err(unsupported())
    }

    /// A shortcut's target, arguments and working folder.
    #[cfg(windows)]
    pub fn read(lnk: &Path) -> std::io::Result<(PathBuf, String, PathBuf)> {
        let lnk = lnk.to_path_buf();
        with_com(move || {
            use windows::core::{Interface, HSTRING};
            use windows::Win32::System::Com::{
                CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
            };
            use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
            let text = |b: &[u16]| {
                let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                String::from_utf16_lossy(&b[..n])
            };
            // SAFETY: COM is initialised on this thread; the buffers outlive the calls.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let file: IPersistFile = link.cast()?;
                file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ)?;
                let mut buf = vec![0u16; 32_768];
                link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
                let target = PathBuf::from(text(&buf));
                buf.fill(0);
                link.GetArguments(&mut buf)?;
                let args = text(&buf);
                buf.fill(0);
                link.GetWorkingDirectory(&mut buf)?;
                Ok((target, args, PathBuf::from(text(&buf))))
            }
        })
    }

    /// The current user's Desktop folder.
    #[cfg(windows)]
    pub fn desktop() -> std::io::Result<PathBuf> {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
        // SAFETY: the returned string is freed with CoTaskMemFree after it is copied.
        unsafe {
            let p = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
                .map_err(std::io::Error::other)?;
            let s = p.to_string();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(PathBuf::from(s.map_err(std::io::Error::other)?))
        }
    }

    #[cfg(not(windows))]
    pub fn desktop() -> std::io::Result<PathBuf> {
        Err(unsupported())
    }

    #[cfg(not(windows))]
    fn unsupported() -> std::io::Error {
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "desktop shortcuts are only supported on Windows",
        )
    }

    /// Run `f` on a fresh thread with COM initialised (single-threaded apartment), so the caller's
    /// thread state is never touched.
    #[cfg(windows)]
    fn with_com<T: Send + 'static>(
        f: impl FnOnce() -> windows::core::Result<T> + Send + 'static,
    ) -> std::io::Result<T> {
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        std::thread::spawn(move || {
            // SAFETY: paired with CoUninitialize on the same thread.
            let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if init.is_err() {
                return Err(std::io::Error::other(init.message()));
            }
            let out = f().map_err(std::io::Error::other);
            // SAFETY: initialised above.
            unsafe { CoUninitialize() };
            out
        })
        .join()
        .map_err(|_| std::io::Error::other("shortcut thread panicked"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::ChannelAccess;

    fn baked() -> BakedConfig {
        BakedConfig::parse(
            &serde_json::json!({
                "values": { "serverName": "Aurora Online", "games": { "b": { "name": "Vega" } } },
                "system": {
                    "cdn": "https://cdn.ludix.gg",
                    "api": "https://api.ludix.gg",
                    "games": [
                        { "id": "a", "project": "prj_a", "publicKey": "k", "channel": "live", "exe": "a.exe", "installDir": "a" },
                        { "id": "b", "project": "prj_b", "publicKey": "k", "channel": "live", "exe": "b.exe", "installDir": "b" }
                    ],
                    "launcher": { "project": "prj_a", "channel": "live" }
                }
            })
            .to_string(),
        )
        .unwrap()
    }

    fn cred(invite: &str, project: &str) -> StoredCredential {
        StoredCredential {
            invite_id: invite.into(),
            project: project.into(),
            credential: format!("ldd_{invite}"),
        }
    }

    fn known(project: &str, chs: &[(&str, &str)]) -> KnownAccess {
        KnownAccess {
            project: project.into(),
            channels: chs
                .iter()
                .map(|(n, l)| ChannelAccess {
                    name: n.to_string(),
                    label: l.to_string(),
                    private: true,
                    launch_values: Default::default(),
                })
                .collect(),
            access_ends_at: None,
            game: None,
        }
    }

    #[test]
    fn unlocked_merges_credentials_per_game() {
        let b = baked();
        let creds = [
            cred("i1", "prj_a"),
            cred("i2", "prj_a"),
            cred("i3", "prj_b"),
            cred("i4", "prj_a"),
        ];
        let known = BTreeMap::from([
            ("i1".to_string(), known("prj_a", &[("beta", "Beta")])),
            (
                "i2".to_string(),
                known("prj_a", &[("beta", "Other"), ("alpha", " ")]),
            ),
            (
                "i3".to_string(),
                known(
                    "prj_b",
                    &[("beta", "Vega Beta"), ("live", "Live"), ("Bad!", "x")],
                ),
            ),
            // A known entry for another project than the credential's is ignored.
            ("i4".to_string(), known("prj_b", &[("gamma", "G")])),
        ]);
        let u = unlocked(&b, &creds, &known);
        let a = &u["a"];
        assert_eq!(a.keys().collect::<Vec<_>>(), ["alpha", "beta"]);
        assert_eq!(a["beta"].label, "Beta");
        assert_eq!(a["beta"].invites, ["i1", "i2"]);
        assert_eq!(a["alpha"].label, "Alpha");
        assert_eq!(u["b"].keys().collect::<Vec<_>>(), ["beta"]);
    }

    #[test]
    fn launch_values_come_from_the_first_invite() {
        let b = baked();
        let creds = [cred("i1", "prj_a"), cred("i2", "prj_a")];
        let with = |v: serde_json::Value| {
            let mut k = known("prj_a", &[("beta", "Beta")]);
            k.channels[0].launch_values = v.as_object().unwrap().clone();
            k
        };
        let k = BTreeMap::from([
            ("i1".to_string(), with(serde_json::json!({"server": "one"}))),
            ("i2".to_string(), with(serde_json::json!({"server": "two"}))),
        ]);
        assert_eq!(
            unlocked(&b, &creds, &k)["a"]["beta"].launch_values["server"],
            "one"
        );
    }

    #[test]
    fn channel_access_reads_launch_values() {
        let c: ChannelAccess = serde_json::from_value(serde_json::json!(
            {"name": "beta", "label": "Beta", "private": true, "launchValues": {"server": "b"}}
        ))
        .unwrap();
        assert_eq!(c.launch_values["server"], "b");
        // Kept in the known-access cache under the same name; absent (older server or cache) reads as none.
        assert_eq!(
            serde_json::to_value(&c).unwrap()["launchValues"]["server"],
            "b"
        );
        let old: ChannelAccess =
            serde_json::from_value(serde_json::json!({"name": "beta", "label": "Beta"})).unwrap();
        assert!(old.launch_values.is_empty());
        assert!(serde_json::to_value(&old)
            .unwrap()
            .get("launchValues")
            .is_none());
    }

    #[test]
    fn a_channel_is_public_only_when_every_invite_says_so() {
        let b = baked();
        let creds = [cred("i1", "prj_a"), cred("i2", "prj_a")];
        let public = |mut k: KnownAccess, name: &str| {
            k.channels
                .iter_mut()
                .filter(|c| c.name == name)
                .for_each(|c| c.private = false);
            k
        };
        let k = BTreeMap::from([
            (
                "i1".to_string(),
                public(
                    known("prj_a", &[("beta", "Beta"), ("alpha", "Alpha")]),
                    "beta",
                ),
            ),
            (
                "i2".to_string(),
                public(known("prj_a", &[("beta", "Beta"), ("rc", "RC")]), "beta"),
            ),
        ]);
        let u = unlocked(&b, &creds, &k);
        assert!(!u["a"]["beta"].private);
        assert!(u["a"]["alpha"].private);
        assert!(u["a"]["rc"].private);
        // One invite still says private (an older cache): private.
        let mut mixed = k.clone();
        mixed.insert("i2".into(), known("prj_a", &[("beta", "Beta")]));
        assert!(unlocked(&b, &creds, &mixed)["a"]["beta"].private);
        // The check before a read merges the same way.
        assert!(!merged_private(&creds, &k, "prj_a", "beta"));
        assert!(merged_private(&creds, &k, "prj_a", "alpha"));
        assert!(merged_private(&creds, &mixed, "prj_a", "beta"));
    }

    #[test]
    fn an_invite_without_a_known_game_names_the_launcher() {
        let baked = |games: &[&str], values: serde_json::Value| {
            let games: Vec<_> = games
                .iter()
                .map(|id| {
                    serde_json::json!({
                        "id": id, "project": format!("prj_{id}"), "publicKey": "k", "channel": "live",
                        "exe": "g.exe", "installDir": id
                    })
                })
                .collect();
            BakedConfig::parse(
                &serde_json::json!({ "values": values, "system": {
                    "cdn": "https://cdn.invalid", "games": games,
                    "launcher": { "project": "prj_l", "channel": "live" }
                } })
                .to_string(),
            )
            .unwrap()
        };
        let names = serde_json::json!({ "a": { "name": "Aurora" }, "b": { "name": "Vega" } });
        let two = baked(
            &["a", "b"],
            serde_json::json!({ "serverName": "Northgate", "games": names }),
        );
        assert_eq!(invite_game_name(&two, Some("prj_b"), "App"), "Vega");
        assert_eq!(invite_game_name(&two, Some("b"), "App"), "Northgate");
        assert_eq!(invite_game_name(&two, None, "App"), "Northgate");
        let unnamed = baked(&["a", "b"], serde_json::json!({ "games": names }));
        assert_eq!(invite_game_name(&unnamed, None, "App"), "App");
        // One game: a link that names none can only be for it.
        let one = baked(&["a"], serde_json::json!({ "games": names }));
        assert_eq!(invite_game_name(&one, None, "App"), "Aurora");
        assert_eq!(invite_game_name(&one, Some("prj_b"), "App"), "App");
    }

    #[test]
    fn game_names_come_from_values() {
        let b = baked();
        assert_eq!(game_name(&b, "a"), "Aurora Online");
        assert_eq!(game_name(&b, "b"), "Vega");
    }

    #[test]
    fn notices_serialise_with_their_type() {
        let n = Notice::AccessEnded(AccessEnded {
            game: "a".into(),
            channel: "beta".into(),
            label: "Beta".into(),
            installed_bytes: 7,
        });
        assert_eq!(
            serde_json::to_value(n).unwrap(),
            serde_json::json!({"type": "access-ended", "game": "a", "channel": "beta", "label": "Beta", "installedBytes": 7})
        );
        let n = Notice::UnlockFailed(UnlockFailed {
            message: "m".into(),
        });
        assert_eq!(
            serde_json::to_value(n).unwrap(),
            serde_json::json!({"type": "unlock-failed", "message": "m"})
        );
    }

    #[test]
    fn drive_letter_of_a_folder() {
        if cfg!(windows) {
            assert_eq!(disk::drive(Path::new(r"d:\Games\A")).as_deref(), Some("D:"));
            assert_eq!(
                disk::drive(Path::new(r"\\?\C:\Games")).as_deref(),
                Some("C:")
            );
            assert_eq!(disk::drive(Path::new(r"\\server\share\x")), None);
        } else {
            assert_eq!(disk::drive(Path::new("/games")), None);
        }
    }

    #[cfg(windows)]
    #[test]
    fn free_space_of_a_missing_folder_is_its_drives() {
        let t = tempfile::tempdir().unwrap();
        let missing = t.path().join("not").join("yet");
        assert!(disk::free_bytes(&missing).unwrap() > 0);
    }

    #[test]
    fn a_computer_without_a_device_id_shows_the_our_fault_text() {
        let e = tauri::async_runtime::block_on(Refusing::Unavailable.get("p/x/channels/beta.json"))
            .unwrap_err();
        let shown = Error::from(e);
        assert_eq!(shown.message, OUR_FAULT);
        assert!(!shown.message.contains("identified"));
    }

    #[test]
    fn a_failed_shortcut_shows_the_our_fault_text() {
        // Raw COM / io text never reaches the player.
        let com = std::io::Error::other("Class not registered (0x80040154)");
        let e = shortcut_failure(com);
        assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Io, OUR_FAULT));
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(shortcut_failure(denied).message, OUR_FAULT);
        let off = std::io::Error::new(std::io::ErrorKind::Unsupported, "only on Windows");
        let e = shortcut_failure(off);
        assert_eq!(
            (e.kind, e.message.as_str()),
            (ErrorKind::NotConfigured, OUR_FAULT)
        );
    }

    #[test]
    fn plain_errors_keep_busy_and_spec_texts() {
        let busy = Error::new(ErrorKind::Busy, "game main/beta: busy");
        assert_eq!(ours("x", busy.clone()), busy);
        let running = Error::new(ErrorKind::GameRunning, "running");
        assert_eq!(ours("x", running.clone()), running);
        for kind in [ErrorKind::Invalid, ErrorKind::Io, ErrorKind::NotConfigured] {
            let e = ours("x", Error::new(kind, "game \"main\": the folder overlaps"));
            assert_eq!((e.kind, e.message.as_str()), (kind, OUR_FAULT));
        }
    }

    #[cfg(windows)]
    #[test]
    fn scheme_registration_points_at_the_exe() {
        let scheme = format!("ludix-test-{}", std::process::id());
        let key = format!(r"Software\Classes\{scheme}");
        /// Deletes the test key even when an assertion fails.
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = scheme::delete(&self.0);
            }
        }
        let cleanup = Cleanup(key.clone());
        // Only written to the registry, never run or created on disk.
        let exe = Path::new(r"C:\Games\Aurora Launcher\Aurora.exe");
        scheme::register(&scheme, "Aurora", exe).unwrap();
        let cmd = scheme::read(&format!(r"{key}\shell\open\command"));
        let name = scheme::read(&key);
        drop(cleanup);
        assert_eq!(
            cmd.as_deref(),
            Some(r#""C:\Games\Aurora Launcher\Aurora.exe" "%1""#)
        );
        assert_eq!(name.as_deref(), Some("URL:Aurora"));
        assert_eq!(scheme::read(&key), None);
    }
}
