//! Tauri updater signatures, made here instead of by `tauri build` so the build never needs the key in its env.
//!
//! A Tauri key file is base64 of a minisign secret-key box; a `.pub` file (and `plugins.updater.pubkey`) is base64
//! of a minisign public-key box; a `.sig` is base64 of a minisign signature box. The trusted comment is the one
//! Tauri's signer writes: `timestamp:<secs>\tfile:<name>`.

use super::BuildError;
use base64::Engine;
use minisign::{PublicKey, PublicKeyBox, SecretKey, SecretKeyBox};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The env var Tauri reads a key's password from; unset means the empty password.
pub const PASSWORD_ENV: &str = "TAURI_SIGNING_PRIVATE_KEY_PASSWORD";

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

fn bad_key() -> BuildError {
    BuildError::failed("cannot read the updater key: wrong password or invalid key")
}

/// A Tauri secret key (the file's text), decrypted with `password` (`None`: the empty password). Never prompts.
pub fn read_tauri_key(text: &str, password: Option<&str>) -> Result<SecretKey, BuildError> {
    let decoded = B64.decode(text.trim()).map_err(|_| bad_key())?;
    let boxed = String::from_utf8(decoded).map_err(|_| bad_key())?;
    let password = password.unwrap_or("").to_string();
    match SecretKeyBox::from_string(&boxed).and_then(|b| b.into_secret_key(Some(password))) {
        Ok(sk) => Ok(sk),
        // A key made without encryption (`minisign -W`) has no password to check.
        Err(_) => SecretKeyBox::from_string(&boxed)
            .and_then(|b| b.into_unencrypted_secret_key())
            .map_err(|_| bad_key()),
    }
}

/// The key at `path`, with the password from [`PASSWORD_ENV`].
pub fn read_tauri_key_file(path: &Path) -> Result<SecretKey, BuildError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| BuildError::failed(format!("cannot read {}: {e}", path.display())))?;
    read_tauri_key(&text, std::env::var(PASSWORD_ENV).ok().as_deref())
}

/// The public half of `sk`.
pub fn public_key_of(sk: &SecretKey) -> Result<PublicKey, BuildError> {
    PublicKey::from_secret_key(sk)
        .map_err(|e| BuildError::failed(format!("the updater key has no public key: {e}")))
}

/// Whether `text` (a Tauri public key: a `.pub` file or `updaterPubkey`) is `pk`. Compared by key, not by text,
/// so the box's comment does not matter.
pub fn same_public_key(pk: &PublicKey, text: &str) -> bool {
    let Ok(decoded) = B64.decode(text.trim()) else {
        return false;
    };
    let Ok(boxed) = String::from_utf8(decoded) else {
        return false;
    };
    PublicKeyBox::from_string(&boxed)
        .and_then(PublicKeyBox::into_public_key)
        .is_ok_and(|other| other.to_bytes() == pk.to_bytes())
}

/// The `.sig` text for the file at `path`, signed with `sk`.
pub fn sign_file(path: &Path, sk: &SecretKey) -> Result<String, BuildError> {
    let file = std::fs::File::open(path)
        .map_err(|e| BuildError::failed(format!("cannot read {}: {e}", path.display())))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let trusted = format!("timestamp:{secs}\tfile:{name}");
    let sig = minisign::sign(
        None,
        sk,
        std::io::BufReader::new(file),
        Some(&trusted),
        Some("signature from tauri secret key"),
    )
    .map_err(|e| BuildError::failed(format!("cannot sign {}: {e}", path.display())))?;
    Ok(B64.encode(sig.into_string()))
}
