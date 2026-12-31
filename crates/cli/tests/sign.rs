//! `ldx launcher sign`: a `.sig` the Tauri updater accepts, from a key in Tauri's format.
//! The keys in `fixtures/keys/` are test keys made with `tauri signer generate` (`tauri-pw.key`: password `test`).

use assert_cmd::Command;
use base64::Engine;
use std::path::{Path, PathBuf};

mod ldx;
use ldx::ldx;

fn keys() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/keys")
}

fn b64(text: &str) -> String {
    String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .unwrap(),
    )
    .unwrap()
}

/// What tauri-plugin-updater does with a release's signature and the launcher's baked public key.
fn updater_verifies(data: &[u8], sig_file: &Path, pub_file: &Path) -> bool {
    let pk = minisign_verify::PublicKey::decode(&b64(&std::fs::read_to_string(pub_file).unwrap()))
        .unwrap();
    let sig = minisign_verify::Signature::decode(&b64(&std::fs::read_to_string(sig_file).unwrap()))
        .unwrap();
    pk.verify(data, &sig, true).is_ok()
}

fn ldx_without_password() -> Command {
    let mut c = ldx();
    c.env_remove("TAURI_SIGNING_PRIVATE_KEY_PASSWORD");
    c
}

fn file_to_sign(dir: &Path) -> PathBuf {
    let f = dir.join("Mini Server_1.0.0_x64-setup.exe");
    std::fs::write(&f, b"MZ an installer, more or less").unwrap();
    f
}

#[test]
fn signs_with_a_key_without_password() {
    let tmp = tempfile::tempdir().unwrap();
    let f = file_to_sign(tmp.path());
    let o = ldx_without_password()
        .args(["launcher", "sign"])
        .arg(&f)
        .arg("--key")
        .arg(keys().join("tauri.key"))
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let sig = tmp.path().join("Mini Server_1.0.0_x64-setup.exe.sig");
    assert!(updater_verifies(
        &std::fs::read(&f).unwrap(),
        &sig,
        &keys().join("tauri.key.pub")
    ));
    // Signed by this key, over these bytes only.
    assert!(!updater_verifies(
        b"other bytes",
        &sig,
        &keys().join("tauri.key.pub")
    ));
    assert!(!updater_verifies(
        &std::fs::read(&f).unwrap(),
        &sig,
        &keys().join("tauri-pw.key.pub")
    ));
    // The trusted comment names the file, as Tauri's signer writes it.
    let text = b64(&std::fs::read_to_string(&sig).unwrap());
    assert!(
        text.lines()
            .any(|l| l.starts_with("trusted comment: timestamp:")
                && l.ends_with("\tfile:Mini Server_1.0.0_x64-setup.exe")),
        "{text}"
    );
}

#[test]
fn signs_with_a_password_key_and_refuses_a_wrong_password() {
    let tmp = tempfile::tempdir().unwrap();
    let f = file_to_sign(tmp.path());
    let out = tmp.path().join("custom.sig");
    let o = ldx_without_password()
        .args(["launcher", "sign"])
        .arg(&f)
        .arg("--key")
        .arg(keys().join("tauri-pw.key"))
        .arg("--out")
        .arg(&out)
        .env("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "test")
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(updater_verifies(
        &std::fs::read(&f).unwrap(),
        &out,
        &keys().join("tauri-pw.key.pub")
    ));

    for pw in [Some("nope"), None] {
        let mut c = ldx_without_password();
        c.args(["launcher", "sign"])
            .arg(&f)
            .arg("--key")
            .arg(keys().join("tauri-pw.key"));
        if let Some(pw) = pw {
            c.env("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", pw);
        }
        let o = c.output().unwrap();
        assert_eq!(o.status.code(), Some(4), "{pw:?}");
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("wrong password or invalid key"),
            "{pw:?}"
        );
    }
}

#[test]
fn key_from_stdin() {
    let tmp = tempfile::tempdir().unwrap();
    let f = file_to_sign(tmp.path());
    let key = std::fs::read_to_string(keys().join("tauri.key")).unwrap();
    let o = ldx_without_password()
        .args(["launcher", "sign"])
        .arg(&f)
        .arg("--key-stdin")
        .write_stdin(key)
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let sig = tmp.path().join("Mini Server_1.0.0_x64-setup.exe.sig");
    assert!(updater_verifies(
        &std::fs::read(&f).unwrap(),
        &sig,
        &keys().join("tauri.key.pub")
    ));
}

#[test]
fn not_a_key_exits_4() {
    let tmp = tempfile::tempdir().unwrap();
    let f = file_to_sign(tmp.path());
    let o = ldx_without_password()
        .args(["launcher", "sign"])
        .arg(&f)
        .arg("--key-stdin")
        .write_stdin("not a key")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&o.stderr).contains("wrong password or invalid key"));
    let o = ldx_without_password()
        .args(["launcher", "sign"])
        .arg(tmp.path().join("absent.exe"))
        .arg("--key")
        .arg(keys().join("tauri.key"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(4));
}

#[test]
fn library_round_trip() {
    use ludix_cli::build::{public_key_of, read_tauri_key, same_public_key, sign_file};
    let tmp = tempfile::tempdir().unwrap();
    let f = file_to_sign(tmp.path());
    let key = read_tauri_key(
        &std::fs::read_to_string(keys().join("tauri.key")).unwrap(),
        None,
    )
    .unwrap();
    let pub_text = std::fs::read_to_string(keys().join("tauri.key.pub")).unwrap();
    assert!(same_public_key(&public_key_of(&key).unwrap(), &pub_text));
    assert!(!same_public_key(
        &public_key_of(&key).unwrap(),
        &std::fs::read_to_string(keys().join("tauri-pw.key.pub")).unwrap()
    ));
    let sig = tmp.path().join("x.sig");
    std::fs::write(&sig, sign_file(&f, &key).unwrap()).unwrap();
    assert!(updater_verifies(
        &std::fs::read(&f).unwrap(),
        &sig,
        &keys().join("tauri.key.pub")
    ));
}
