//! Invite access on this computer: the stored device credentials, the device identity and the
//! server's `/play/v1` launcher routes (spec §5.6, §8.5).
//!
//! - [`AccessStore`]: `access.bin`, a list of `{invite_id, project, credential}` (one credential per
//!   invite), encrypted with DPAPI for the current user on Windows and a file only the user can read
//!   on Mac and Linux, plus the last known access per invite (`access-known.json`, channel names only) so access works offline.
//! - [`device_hash`]: SHA-256 hex of the computer's id followed by the project id; [`computer_name`].
//! - [`PlayClient`]: `redeem`, `access` (batches of 20) and `leave` (`DELETE /device`). Credentials
//!   go only to the API base, which must be https unless it is loopback; redirects are not followed.
//!   [`PlayError::player_text`] is what the player sees (ruling R7).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

/// The DPAPI-encrypted credential list, in the folder given to [`AccessStore::new`].
pub const ACCESS_FILE: &str = "access.bin";
/// The last known access per invite (plain JSON: channel names, no secrets).
pub const KNOWN_FILE: &str = "access-known.json";
/// The server takes at most this many credentials per `/access` call.
pub const ACCESS_BATCH: usize = 20;
/// Our-fault text: network errors, 5xx, unexpected answers.
pub const OUR_FAULT: &str = "Something went wrong on our side. Try again.";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(20);
/// Largest response body read.
const MAX_BODY: usize = 256 * 1024;

// ---------------------------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------------------------

/// One redeemed invite's device credential.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCredential {
    pub invite_id: String,
    /// The game project the invite opens channels of.
    pub project: String,
    /// `ldd_...`; never logged.
    pub credential: String,
}

impl std::fmt::Debug for StoredCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredCredential")
            .field("invite_id", &self.invite_id)
            .field("project", &self.project)
            .field("credential", &"<redacted>")
            .finish()
    }
}

/// A channel an invite opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelAccess {
    pub name: String,
    pub label: String,
    /// The channel is private: fetched through `/play/v1` with the credential. `false` when the
    /// studio made it public again: fetched from the public CDN, like the default channel.
    /// Missing (an older server, or a cache written before the field) means private, so nothing
    /// changes and access stays fail-closed.
    #[serde(default = "private_by_default")]
    pub private: bool,
    /// The channel's served values for `{channel.<key>}` (unchecked; `settings::channel_values` checks them).
    /// Missing (an older server, or a cache written before the field): none, so the defaults are used.
    #[serde(
        default,
        rename = "launchValues",
        skip_serializing_if = "serde_json::Map::is_empty"
    )]
    pub launch_values: serde_json::Map<String, serde_json::Value>,
}

fn private_by_default() -> bool {
    true
}

/// What an invite opened when the server last answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownAccess {
    pub project: String,
    pub channels: Vec<ChannelAccess>,
    /// ISO 8601, or `None` when access does not end.
    #[serde(default)]
    pub access_ends_at: Option<String>,
    /// What the server said about the game itself; `None` for a public game (and from an older server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<KnownGame>,
}

/// A private game, or one that became public and that this launcher still gets as a card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownGame {
    /// Read only through `/play/v1`. Missing means private.
    #[serde(default = "private_by_default")]
    pub private: bool,
    /// The card of the launcher's current release; `None` when that release doesn't have the game.
    #[serde(default)]
    pub card: Option<CardRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRef {
    pub version: String,
    /// Of the card's text.
    pub sha256: String,
}

impl KnownAccess {
    /// The whole game is private: no channel of it is on the public CDN.
    pub fn private_game(&self) -> bool {
        self.game.as_ref().is_some_and(|g| g.private)
    }

    /// The launcher's current release has no such game any more (the studio took it out).
    pub fn game_removed(&self) -> bool {
        self.game
            .as_ref()
            .is_some_and(|g| g.private && g.card.is_none())
    }
}

/// An `access.bin` that did not decrypt or parse (another user's or computer's file, or a damaged
/// one), moved aside to `access.bin.bad` (`access.bin.bad.<unix ms>` when that is taken) so it is
/// kept for a look and never overwritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetAside {
    /// Where the file is now.
    pub path: PathBuf,
    /// Why it was unreadable (for logs).
    pub reason: String,
}

/// Why the store could not be read or written.
#[derive(Debug)]
pub enum StoreError {
    /// `access.bin` was unreadable and has been moved aside; the store is empty from now on.
    Unreadable(SetAside),
    Io(std::io::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Unreadable(s) => write!(
                f,
                "{ACCESS_FILE} can't be read ({}); moved to {}",
                s.reason,
                s.path.display()
            ),
            StoreError::Io(e) => write!(f, "{ACCESS_FILE}: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

/// The name an unreadable `access.bin` is moved to.
pub const SET_ASIDE_FILE: &str = "access.bin.bad";

/// Serialises every store read-modify-write in this process, so concurrent callers (async
/// commands, start-up checks) never lose an update. Process-wide rather than per value, so two
/// `AccessStore`s on the same folder are covered too; store operations are short file writes.
static STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn store_lock() -> std::sync::MutexGuard<'static, ()> {
    // A panic while holding the lock leaves the files consistent (atomic writes), so go on.
    STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// `access.bin` and `access-known.json` in one folder (the launcher's app-data folder).
#[derive(Debug, Clone)]
pub struct AccessStore {
    dir: PathBuf,
}

impl AccessStore {
    pub fn new(dir: impl Into<PathBuf>) -> AccessStore {
        AccessStore { dir: dir.into() }
    }

    fn access_path(&self) -> PathBuf {
        self.dir.join(ACCESS_FILE)
    }

    fn known_path(&self) -> PathBuf {
        self.dir.join(KNOWN_FILE)
    }

    /// Every stored credential; empty when there is no file yet. An unreadable file is moved to
    /// [`SET_ASIDE_FILE`] and reported as [`StoreError::Unreadable`]; the next call finds no file.
    pub fn load(&self) -> Result<Vec<StoredCredential>, StoreError> {
        let _g = store_lock();
        self.load_locked()
    }

    /// Adds the credential of a new invite, or replaces the credential of the same invite. Other
    /// invites' credentials are kept. If `access.bin` was unreadable, it is moved aside first, the
    /// credential is saved in a new file, and `Ok(Some(..))` says what was set aside (log it).
    pub fn upsert(&self, entry: StoredCredential) -> Result<Option<SetAside>, StoreError> {
        let _g = store_lock();
        let (mut list, set_aside) = match self.load_locked() {
            Ok(list) => (list, None),
            Err(StoreError::Unreadable(s)) => (Vec::new(), Some(s)),
            Err(e) => return Err(e),
        };
        match list.iter_mut().find(|c| c.invite_id == entry.invite_id) {
            Some(c) => *c = entry,
            None => list.push(entry),
        }
        self.save(&list)?;
        Ok(set_aside)
    }

    /// Removes an invite's credential and its last known access. `false` when it was not stored.
    /// An unreadable `access.bin` is moved aside and reported as [`StoreError::Unreadable`] (the
    /// known access is still removed).
    pub fn remove_invite(&self, invite_id: &str) -> Result<bool, StoreError> {
        let _g = store_lock();
        let mut known = self.known_locked();
        if known.remove(invite_id).is_some() {
            self.save_known(&known)?;
        }
        let mut list = self.load_locked()?;
        let before = list.len();
        list.retain(|c| c.invite_id != invite_id);
        let removed = list.len() != before;
        if removed {
            self.save(&list)?;
        }
        Ok(removed)
    }

    /// Removes `invite_id` (and its last known access) only while `credential` is its stored
    /// credential, read and removed under one lock: a newer redeem of the same invite (a new
    /// credential) is kept. `true` when it was removed.
    pub fn remove_if(&self, invite_id: &str, credential: &str) -> Result<bool, StoreError> {
        let _g = store_lock();
        let mut list = self.load_locked()?;
        let before = list.len();
        list.retain(|c| !(c.invite_id == invite_id && c.credential == credential));
        if list.len() == before {
            return Ok(false);
        }
        let mut known = self.known_locked();
        if known.remove(invite_id).is_some() {
            self.save_known(&known)?;
        }
        self.save(&list)?;
        Ok(true)
    }

    /// The last known access per invite id; empty when missing or unreadable.
    pub fn known(&self) -> BTreeMap<String, KnownAccess> {
        let _g = store_lock();
        self.known_locked()
    }

    /// Records what an invite opened, after a successful redeem or `/access` answer.
    pub fn set_known(&self, invite_id: &str, access: KnownAccess) -> Result<(), StoreError> {
        let _g = store_lock();
        let mut known = self.known_locked();
        known.insert(invite_id.to_string(), access);
        self.save_known(&known)
    }

    fn load_locked(&self) -> Result<Vec<StoredCredential>, StoreError> {
        let path = self.access_path();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let parsed = protect::unprotect(&bytes)
            .and_then(|plain| serde_json::from_slice(&plain).map_err(|e| format!("parse: {e}")));
        match parsed {
            Ok(list) => Ok(list),
            Err(reason) => {
                let bad = self.set_aside_path();
                std::fs::rename(&path, &bad)?;
                Err(StoreError::Unreadable(SetAside { path: bad, reason }))
            }
        }
    }

    /// [`SET_ASIDE_FILE`], or when that is taken (an earlier unreadable file),
    /// `access.bin.bad.<unix ms>` (plus `-<n>` if needed): a file set aside is never overwritten.
    fn set_aside_path(&self) -> PathBuf {
        let first = self.dir.join(SET_ASIDE_FILE);
        if !first.exists() {
            return first;
        }
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let stamped = self.dir.join(format!("{SET_ASIDE_FILE}.{ms}"));
        if !stamped.exists() {
            return stamped;
        }
        (1u32..)
            .map(|n| self.dir.join(format!("{SET_ASIDE_FILE}.{ms}-{n}")))
            .find(|p| !p.exists())
            .expect("a free name")
    }

    fn known_locked(&self) -> BTreeMap<String, KnownAccess> {
        std::fs::read(self.known_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, list: &[StoredCredential]) -> Result<(), StoreError> {
        let json = serde_json::to_vec(list).expect("credentials serialise");
        let blob = protect::protect(&json).map_err(|m| StoreError::Io(std::io::Error::other(m)))?;
        write_atomic(&self.access_path(), &blob)
    }

    fn save_known(&self, known: &BTreeMap<String, KnownAccess>) -> Result<(), StoreError> {
        let json = serde_json::to_vec_pretty(known).expect("known access serialises");
        write_atomic(&self.known_path(), &json)
    }
}

/// Writes `path` through a temp file next to it, flushed to disk, and a rename. On Mac and Linux only the user can read
/// it.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    // One left by a crash may be readable by others.
    let _ = std::fs::remove_file(&tmp);
    let written = open.open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    written
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.into()
        })
}

#[cfg(windows)]
mod protect {
    //! DPAPI (`CryptProtectData`, current user): only this Windows user on this computer can decrypt.
    use windows_sys::Win32::Foundation::{LocalFree, HLOCAL};
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    /// Extra entropy, so another app's DPAPI call on the same blob doesn't decrypt it by accident.
    const ENTROPY: &[u8] = b"ludix-launcher access.bin v1";

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    /// Copies DPAPI's output and frees it.
    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: DPAPI returned `cbData` bytes at `pbData`, allocated with LocalAlloc.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: freed once, as DPAPI documents.
        unsafe { LocalFree(out.pbData as HLOCAL) };
        v
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(plain);
        let entropy = blob(ENTROPY);
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: input and entropy point at live buffers; DPAPI only reads them and fills `out`.
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!("encrypt: {}", std::io::Error::last_os_error()));
        }
        Ok(take(out))
    }

    pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(sealed);
        let entropy = blob(ENTROPY);
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: as in `protect`.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!("decrypt: {}", std::io::Error::last_os_error()));
        }
        Ok(take(out))
    }
}

#[cfg(not(windows))]
mod protect {
    //! Mac and Linux: as is, in a file only the user can read (`write_atomic`).
    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        Ok(plain.to_vec())
    }

    pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>, String> {
        Ok(sealed.to_vec())
    }
}

// ---------------------------------------------------------------------------------------------
// Device identity
// ---------------------------------------------------------------------------------------------

/// The computer's id could not be read, so this computer has no stable identity. Redeem and
/// access fail with the our-fault text (`PlayError::from`): any stand-in would look like a new
/// computer to the server and use up an invite slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIdError(pub String);

impl std::fmt::Display for DeviceIdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "can't read this computer's id: {}", self.0)
    }
}

impl std::error::Error for DeviceIdError {}

impl From<DeviceIdError> for PlayError {
    fn from(e: DeviceIdError) -> Self {
        PlayError::Unavailable(e.to_string())
    }
}

/// This computer's hash for a game project: SHA-256 hex (lower case) of its id followed by
/// the project id. The raw machine id never leaves the computer, and the hash differs per project.
pub fn device_hash(project: &str) -> Result<String, DeviceIdError> {
    device_hash_with(machine_id(), project)
}

fn device_hash_with(
    machine: Result<String, DeviceIdError>,
    project: &str,
) -> Result<String, DeviceIdError> {
    use sha2::{Digest, Sha256};
    let machine = machine?;
    let mut h = Sha256::new();
    h.update(machine.as_bytes());
    h.update(project.as_bytes());
    Ok(hex::encode(h.finalize()))
}

/// [`device_hash`] for each project, as `/redeem`'s `device.hashes`.
pub fn device_hashes<'a>(
    projects: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, String>, DeviceIdError> {
    let machine = machine_id()?;
    projects
        .into_iter()
        .map(|p| Ok((p.to_string(), device_hash_with(Ok(machine.clone()), p)?)))
        .collect()
}

/// `HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid` (64-bit view). No fallback (ruling R13b).
#[cfg(windows)]
fn machine_id() -> Result<String, DeviceIdError> {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
    };
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(r"SOFTWARE\Microsoft\Cryptography");
    let name = wide("MachineGuid");
    let mut buf = [0u16; 128];
    let mut len = std::mem::size_of_val(&buf) as u32;
    // SAFETY: NUL-terminated key and value names; `buf` holds `len` bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(DeviceIdError(format!("MachineGuid: registry error {rc}")));
    }
    let chars = (len as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    let s = s.trim_end_matches('\0').trim();
    if s.is_empty() {
        return Err(DeviceIdError("MachineGuid is empty".into()));
    }
    Ok(s.to_string())
}

/// The hardware UUID, as System Information shows it.
#[cfg(target_os = "macos")]
fn machine_id() -> Result<String, DeviceIdError> {
    let mut id = [0u8; 16];
    let wait = libc::timespec {
        tv_sec: 5,
        tv_nsec: 0,
    };
    // SAFETY: `id` holds the 16 bytes it writes.
    let rc = unsafe { libc::gethostuuid(id.as_mut_ptr(), &wait) };
    if rc != 0 {
        let e = std::io::Error::last_os_error();
        return Err(DeviceIdError(format!("hardware UUID: {e}")));
    }
    if id == [0; 16] {
        return Err(DeviceIdError("hardware UUID is empty".into()));
    }
    Ok(hex::encode_upper(id))
}

/// The id made when the system was installed.
#[cfg(all(unix, not(target_os = "macos")))]
fn machine_id() -> Result<String, DeviceIdError> {
    ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .iter()
        .find_map(|p| {
            let s = std::fs::read_to_string(p).ok()?;
            let s = s.trim();
            // `uninitialized`: an image that hasn't finished its first start.
            (s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_string())
        })
        .ok_or_else(|| DeviceIdError("no machine-id".into()))
}

/// The Windows computer name (DNS host name), sent with `/redeem` so the studio can tell computers apart.
#[cfg(windows)]
pub fn computer_name() -> String {
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNameDnsHostname, GetComputerNameExW,
    };
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` UTF-16 units; on success `len` is the name's length without the NUL.
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut len) };
    let name = if ok != 0 {
        String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())])
    } else {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    };
    non_empty_name(name)
}

/// The host name; a Mac's without its `.local`.
#[cfg(unix)]
pub fn computer_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: one byte less than `buf` holds, so it always ends in a NUL.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
    let name = match std::ffi::CStr::from_bytes_until_nul(&buf) {
        Ok(name) if rc == 0 => name.to_string_lossy(),
        _ => Default::default(),
    };
    non_empty_name(name.strip_suffix(".local").unwrap_or(&name).into())
}

fn non_empty_name(name: String) -> String {
    let name = name.trim();
    if name.is_empty() {
        "Computer".into()
    } else {
        name.chars().take(64).collect()
    }
}

// ---------------------------------------------------------------------------------------------
// /play/v1 client
// ---------------------------------------------------------------------------------------------

/// Longest `device.name` `/redeem` takes (longer is a 422 `invalid_request`; the server doesn't trim).
pub const MAX_DEVICE_NAME: usize = 255;

/// The computer name as `/redeem` takes it: trimmed, and cut on a character boundary to at most
/// [`MAX_DEVICE_NAME`] characters, counted both as Unicode characters and as UTF-16 units (so a
/// server that counts either way accepts it).
fn device_name(name: &str) -> String {
    let mut units = 0;
    name.trim()
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_DEVICE_NAME
        })
        .collect()
}

/// A credential with the device hash of its project, as `/access` and `DELETE /device` take it.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct DeviceCredential {
    pub credential: String,
    pub device: String,
}

impl DeviceCredential {
    /// `req` with this credential.
    fn on(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        req.bearer_auth(&self.credential)
            .header("X-Ludix-Device", &self.device)
    }
}

impl std::fmt::Debug for DeviceCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCredential")
            .field("credential", &"<redacted>")
            .field("device", &self.device)
            .finish()
    }
}

/// A successful `/redeem`.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Redeemed {
    pub credential: String,
    pub invite_id: String,
    pub project: String,
    pub channels: Vec<ChannelAccess>,
    #[serde(default)]
    pub access_ends_at: Option<String>,
    #[serde(default)]
    pub game: Option<KnownGame>,
}

impl std::fmt::Debug for Redeemed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redeemed")
            .field("credential", &"<redacted>")
            .field("invite_id", &self.invite_id)
            .field("project", &self.project)
            .field("channels", &self.channels)
            .field("access_ends_at", &self.access_ends_at)
            .field("game", &self.game)
            .finish()
    }
}

impl Redeemed {
    /// What [`AccessStore::upsert`] keeps.
    pub fn stored(&self) -> StoredCredential {
        StoredCredential {
            invite_id: self.invite_id.clone(),
            project: self.project.clone(),
            credential: self.credential.clone(),
        }
    }

    /// What [`AccessStore::set_known`] keeps.
    pub fn known(&self) -> KnownAccess {
        KnownAccess {
            project: self.project.clone(),
            channels: self.channels.clone(),
            access_ends_at: self.access_ends_at.clone(),
            game: self.game.clone(),
        }
    }
}

/// One credential's `/access` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessResult {
    Granted(KnownAccess),
    /// `revoked`, `ended`, `removed` or `invalid`: the credential no longer opens anything.
    Denied {
        code: String,
    },
}

/// A `/play/v1` call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayError {
    /// 401 on a credentialed route (`revoked`, `ended`, `removed`, `invalid`).
    Denied {
        code: String,
        message: Option<String>,
    },
    /// Any other 4xx (redeem codes, `rate_limited`, ...). `kind` is `personal`/`shared` for `used_up`.
    Refused {
        status: u16,
        code: Option<String>,
        kind: Option<String>,
        message: Option<String>,
    },
    /// Unreachable, timed out, 5xx or an unexpected answer. The text is for logs only.
    Unavailable(String),
    /// The API base is not https (outside loopback).
    BadApi(String),
}

impl std::fmt::Display for PlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayError::Denied { code, .. } => write!(f, "access denied ({code})"),
            PlayError::Refused { status, code, .. } => {
                write!(
                    f,
                    "refused: HTTP {status} ({})",
                    code.as_deref().unwrap_or("no code")
                )
            }
            PlayError::Unavailable(m) => write!(f, "play API unavailable: {m}"),
            PlayError::BadApi(m) => write!(f, "bad API base: {m}"),
        }
    }
}

impl std::error::Error for PlayError {}

impl PlayError {
    /// What the player sees (ruling R7): the server's `message` when present and non-empty (except
    /// for `invalid_request`, a request of ours the server couldn't take: always the our-fault text),
    /// otherwise the spec's text for the code (§6, §8.5, §8.6, §16.2). `game` is the game's display
    /// name; `channel` names the channel for the texts that need it (`access_ended`, lost access).
    /// With no channel at all, those use §16.2's "can't be used right now" text (ruling R12).
    pub fn player_text(&self, game: &str, channel: ChannelHint<'_>) -> String {
        let unavailable = || format!("This invite can't be used right now. Ask the {game} team.");
        // A request the server couldn't take is ours to fix, whatever its message says.
        if matches!(self, PlayError::Refused { code: Some(c), .. } if c == "invalid_request") {
            return OUR_FAULT.into();
        }
        let server = match self {
            PlayError::Denied { message, .. } | PlayError::Refused { message, .. } => {
                message.as_deref().map(str::trim).filter(|m| !m.is_empty())
            }
            _ => None,
        };
        if let Some(m) = server {
            return m.to_string();
        }
        match self {
            PlayError::Denied { .. } => match channel.label_text() {
                Some(l) => format!("Your {l} access has ended."),
                None => unavailable(),
            },
            PlayError::Refused {
                status, code, kind, ..
            } => match (code.as_deref(), kind.as_deref()) {
                (Some("ticket_invalid"), _) => {
                    "This invite link was already used. Press the button on the invite page again.".into()
                }
                (Some("revoked"), _) => format!(
                    "This invite was cancelled. Ask the {game} team if you think this is a mistake."
                ),
                (Some("link_expired"), _) => {
                    format!("This invite link has expired. Ask the {game} team to send it again.")
                }
                (Some("access_ended"), _) => match channel.label_text() {
                    Some(l) => format!("The {game} {l} has ended for this invite."),
                    None => unavailable(),
                },
                (Some("used_up"), Some("personal")) => {
                    "This invite is already used on 3 computers. Ask the team to remove one, or for a new invite.".into()
                }
                (Some("used_up"), _) => {
                    format!("This link has been used up. Ask the {game} team for a new one.")
                }
                (Some("not_found"), _) => {
                    "This invite link isn't valid. Check that you copied the whole link.".into()
                }
                (Some("unavailable"), _) => unavailable(),
                (Some("rate_limited"), _) => RATE_LIMITED.into(),
                _ if *status == 429 => RATE_LIMITED.into(),
                _ => OUR_FAULT.into(),
            },
            PlayError::Unavailable(_) | PlayError::BadApi(_) => OUR_FAULT.into(),
        }
    }
}

const RATE_LIMITED: &str = "Too many tries. Wait a few minutes and try again.";

/// The channel a failure is about, for the player texts that name it (ruling R12): its label when
/// known (from the last known access), else its name (from the URI or `--channel`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelHint<'a> {
    pub label: Option<&'a str>,
    pub name: Option<&'a str>,
}

impl<'a> ChannelHint<'a> {
    /// No channel known.
    pub const NONE: ChannelHint<'static> = ChannelHint {
        label: None,
        name: None,
    };

    pub fn label(label: &'a str) -> Self {
        ChannelHint {
            label: Some(label),
            name: None,
        }
    }

    pub fn name(name: &'a str) -> Self {
        ChannelHint {
            label: None,
            name: Some(name),
        }
    }

    /// The label, else the name with its first letter capitalised; `None` when neither is set.
    fn label_text(&self) -> Option<String> {
        let blank = |s: &&str| !s.trim().is_empty();
        if let Some(l) = self.label.filter(blank) {
            return Some(l.trim().to_string());
        }
        let name = self.name.filter(blank)?.trim();
        let mut chars = name.chars();
        let first = chars.next()?;
        Some(first.to_uppercase().chain(chars).collect())
    }
}

/// The server's launcher routes under `{api}/play/v1/`.
#[derive(Debug, Clone)]
pub struct PlayClient {
    api: Url,
    http: reqwest::Client,
    /// This launcher's project and channel, when it can show private games ([`PlayClient::with_cards`]).
    cards: Option<(String, String)>,
}

/// What this launcher tells the server it can do.
const PRIVATE_GAMES: &str = "privateGames";
/// Largest card read.
const MAX_CARD: usize = 4 * 1024 * 1024;
/// Largest picture or video read (the server takes videos up to 50 MB).
const MAX_PICTURE: usize = 64 * 1024 * 1024;

/// `GET /p/<project>/card`: the exact text that was signed, and its signature (a Tauri `.sig`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedCard {
    pub card: String,
    pub signature: String,
}

#[derive(Deserialize)]
struct Links {
    urls: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct RedeemBody<'a> {
    launcher: &'a str,
    ticket: &'a str,
    device: RedeemDevice<'a>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    features: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launcher_channel: Option<&'a str>,
}

#[derive(Serialize)]
struct RedeemDevice<'a> {
    hashes: &'a BTreeMap<String, String>,
    name: &'a str,
}

#[derive(Deserialize)]
struct AccessBody {
    results: Vec<RawAccess>,
}

#[derive(Deserialize)]
struct RawAccess {
    ok: bool,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    channels: Option<Vec<ChannelAccess>>,
    #[serde(default)]
    access_ends_at: Option<String>,
    #[serde(default)]
    game: Option<KnownGame>,
    #[serde(default)]
    code: Option<String>,
}

impl PlayClient {
    /// A client for the baked `system.api`. Refuses a base that is not https (http only on loopback),
    /// so a credential is never sent in clear.
    pub fn new(api: Url) -> Result<PlayClient, PlayError> {
        if let Some(m) = ludix_spec::baked::api_url_issue(&api) {
            return Err(PlayError::BadApi(format!("{api} {m}")));
        }
        let mut api = api;
        api.set_query(None);
        api.set_fragment(None);
        if !api.path().ends_with('/') {
            let p = format!("{}/", api.path());
            api.set_path(&p);
        }
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            // Credential headers must never follow a redirect to another host.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| PlayError::Unavailable(format!("client: {e}")))?;
        Ok(PlayClient {
            api,
            http,
            cards: None,
        })
    }

    /// This launcher (`project` on `channel`) can show private games: the server then lets it use their invites and
    /// says which card each game has.
    pub fn with_cards(mut self, project: &str, channel: &str) -> PlayClient {
        self.cards = Some((project.into(), channel.into()));
        self
    }

    pub fn shows_private_games(&self) -> bool {
        self.cards.is_some()
    }

    fn game_url(&self, project: &str, file: &str) -> Result<Url, PlayError> {
        self.url(&format!("p/{project}/{file}"))
    }

    /// The card of private game `project` in this launcher's current release.
    pub async fn card(
        &self,
        credential: &DeviceCredential,
        project: &str,
    ) -> Result<SignedCard, PlayError> {
        let (launcher, channel) = self
            .cards
            .as_ref()
            .ok_or_else(|| PlayError::Unavailable("this launcher takes no cards".into()))?;
        let mut url = self.game_url(project, "card")?;
        url.query_pairs_mut()
            .append_pair("launcher", launcher)
            .append_pair("channel", channel);
        let bytes = self
            .send_within(credential.on(self.http.get(url)), "card", MAX_CARD)
            .await?;
        parse(&bytes, "card")
    }

    /// A private game's file as a public game has it on the CDN (`news.json`, `notes/live.json`, ...).
    pub async fn game_file(
        &self,
        credential: &DeviceCredential,
        project: &str,
        file: &str,
        max: usize,
    ) -> Result<Vec<u8>, PlayError> {
        let req = self.http.get(self.game_url(project, file)?);
        self.send_within(credential.on(req), file, max).await
    }

    /// The bytes of picture `name` of a private game: one its card names (`of_card`), else one of its news, welcome
    /// message or release notes. The caller checks the hash.
    pub async fn picture(
        &self,
        credential: &DeviceCredential,
        project: &str,
        name: &str,
        of_card: bool,
    ) -> Result<Vec<u8>, PlayError> {
        let (route, body) = match (&self.cards, of_card) {
            (Some((launcher, channel)), true) => (
                "card/pictures",
                serde_json::json!({ "launcher": launcher, "channel": channel, "files": [name] }),
            ),
            _ => ("media/urls", serde_json::json!({ "files": [name] })),
        };
        let req = self
            .http
            .post(self.game_url(project, route)?)
            .body(to_json(&body));
        let bytes = self.send(credential.on(req), route).await?;
        let links: Links = parse(&bytes, route)?;
        let url = links
            .urls
            .get(name)
            .and_then(|u| Url::parse(u).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .ok_or_else(|| PlayError::Unavailable(format!("{route}: no link")))?;
        // No credential: the link may be on any host. Errors never carry it (it is one itself).
        let failed =
            |e: reqwest::Error| PlayError::Unavailable(format!("picture: {}", e.without_url()));
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(TIMEOUT)
            .build()
            .map_err(failed)?;
        let mut res = http
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(failed)?;
        let mut out = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(failed)? {
            if out.len() + chunk.len() > MAX_PICTURE {
                return Err(PlayError::Unavailable("picture: too large".into()));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    fn url(&self, route: &str) -> Result<Url, PlayError> {
        self.api
            .join(&format!("play/v1/{route}"))
            .map_err(|e| PlayError::Unavailable(format!("url for {route}: {e}")))
    }

    /// `POST /redeem`: uses the ticket once. Not retried: a ticket is single use.
    pub async fn redeem(
        &self,
        launcher: &str,
        ticket: &str,
        hashes: &BTreeMap<String, String>,
        computer_name: &str,
    ) -> Result<Redeemed, PlayError> {
        let name = device_name(computer_name);
        let body = RedeemBody {
            launcher,
            ticket,
            device: RedeemDevice {
                hashes,
                name: &name,
            },
            features: self.cards.iter().map(|_| PRIVATE_GAMES).collect(),
            launcher_channel: self.cards.as_ref().map(|(_, c)| c.as_str()),
        };
        let req = self.http.post(self.url("redeem")?).body(to_json(&body));
        let bytes = self.send(req, "redeem").await?;
        parse(&bytes, "redeem")
    }

    /// `POST /access` for each credential, in batches of [`ACCESS_BATCH`]; the results are in the
    /// order of `credentials`.
    pub async fn access(
        &self,
        credentials: &[DeviceCredential],
    ) -> Result<Vec<AccessResult>, PlayError> {
        let mut out = Vec::with_capacity(credentials.len());
        for batch in credentials.chunks(ACCESS_BATCH) {
            let mut body = serde_json::json!({ "credentials": batch });
            if let Some((project, channel)) = &self.cards {
                body["launcher"] = serde_json::json!({ "project": project, "channel": channel });
            }
            let req = self.http.post(self.url("access")?).body(to_json(&body));
            let bytes = self.send(req, "access").await?;
            let answer: AccessBody = parse(&bytes, "access")?;
            if answer.results.len() != batch.len() {
                return Err(PlayError::Unavailable(format!(
                    "access: {} results for {} credentials",
                    answer.results.len(),
                    batch.len()
                )));
            }
            for r in answer.results {
                out.push(match r {
                    RawAccess {
                        ok: true,
                        project: Some(project),
                        channels: Some(channels),
                        access_ends_at,
                        game,
                        ..
                    } => AccessResult::Granted(KnownAccess {
                        project,
                        channels,
                        access_ends_at,
                        game,
                    }),
                    RawAccess {
                        ok: false,
                        code: Some(code),
                        ..
                    } => AccessResult::Denied { code },
                    _ => return Err(PlayError::Unavailable("access: malformed result".into())),
                });
            }
        }
        Ok(out)
    }

    /// `DELETE /device`: this computer leaves the invite. A 401 (already removed, revoked, ...) counts
    /// as done: the credential opens nothing either way.
    pub async fn leave(&self, credential: &DeviceCredential) -> Result<(), PlayError> {
        let req = credential.on(self.http.delete(self.url("device")?));
        match self.send(req, "device").await {
            Ok(_) | Err(PlayError::Denied { .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Sends a JSON request and returns the success body; maps failures to [`PlayError`].
    async fn send(&self, req: reqwest::RequestBuilder, what: &str) -> Result<Vec<u8>, PlayError> {
        self.send_within(req, what, MAX_BODY).await
    }

    /// [`send`](Self::send) reading at most `max` bytes.
    async fn send_within(
        &self,
        req: reqwest::RequestBuilder,
        what: &str,
        max: usize,
    ) -> Result<Vec<u8>, PlayError> {
        let net = |e: reqwest::Error| PlayError::Unavailable(format!("{what}: {e}"));
        let mut res = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(net)?;
        let status = res.status();
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(net)? {
            if body.len() + chunk.len() > max {
                return Err(PlayError::Unavailable(format!(
                    "{what}: response too large"
                )));
            }
            body.extend_from_slice(&chunk);
        }
        if status.is_success() {
            return Ok(body);
        }
        let json: Option<serde_json::Value> = serde_json::from_slice(&body).ok();
        let field = |k: &str| {
            json.as_ref()
                .and_then(|v| v.get(k))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(PlayError::Denied {
                code: field("code").unwrap_or_else(|| "invalid".into()),
                message: field("message"),
            });
        }
        if status.is_client_error() {
            return Err(PlayError::Refused {
                status: status.as_u16(),
                code: field("code"),
                kind: field("kind"),
                message: field("message"),
            });
        }
        Err(PlayError::Unavailable(format!("{what}: HTTP {status}")))
    }
}

fn to_json(v: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(v).expect("request serialises")
}

fn parse<T: for<'de> Deserialize<'de>>(bytes: &[u8], what: &str) -> Result<T, PlayError> {
    serde_json::from_slice(bytes)
        .map_err(|e| PlayError::Unavailable(format!("{what}: unexpected answer: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_machine_id_fails_with_our_fault_text() {
        let err =
            device_hash_with(Err(DeviceIdError("registry error 2".into())), "prj").unwrap_err();
        let play: PlayError = err.into();
        assert_eq!(play.player_text("G", ChannelHint::label("Beta")), OUR_FAULT);
        // With an id, the hash is SHA-256 of id + project.
        assert_eq!(
            device_hash_with(Ok("abc".into()), "prj").unwrap(),
            hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"abcprj"))
        );
    }

    #[test]
    fn channel_hint_prefers_the_label_then_the_capitalised_name() {
        assert_eq!(
            ChannelHint::label("Beta Test").label_text().as_deref(),
            Some("Beta Test")
        );
        assert_eq!(
            ChannelHint::name("beta").label_text().as_deref(),
            Some("Beta")
        );
        let both = ChannelHint {
            label: Some("Closed Beta"),
            name: Some("beta"),
        };
        assert_eq!(both.label_text().as_deref(), Some("Closed Beta"));
        let blank_label = ChannelHint {
            label: Some(" "),
            name: Some("alpha"),
        };
        assert_eq!(blank_label.label_text().as_deref(), Some("Alpha"));
        assert_eq!(ChannelHint::NONE.label_text(), None);
        assert_eq!(ChannelHint::name("").label_text(), None);
    }
}
