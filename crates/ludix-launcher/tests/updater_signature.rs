//! An installer signed by `ldx launcher sign` passes the launcher's self-update check: these are the steps of
//! `verify_signature` in tauri-plugin-updater 2.5 (private there), unchanged, on a fixture `ldx` signed with the
//! test key `crates/cli/tests/fixtures/keys/tauri.key`.

use base64::Engine;
use std::path::Path;

fn base64_to_string(s: &str) -> String {
    let decoded = base64::engine::general_purpose::STANDARD.decode(s).unwrap();
    std::str::from_utf8(&decoded).unwrap().to_string()
}

fn verify_signature(data: &[u8], release_signature: &str, pub_key: &str) -> bool {
    let public_key = minisign_verify::PublicKey::decode(&base64_to_string(pub_key)).unwrap();
    let signature =
        minisign_verify::Signature::decode(&base64_to_string(release_signature)).unwrap();
    public_key.verify(data, &signature, true).is_ok()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ldx-signed")
            .join(name),
    )
    .unwrap()
}

#[test]
fn ldx_signature_passes_the_updater_check() {
    let data = fixture("installer.exe");
    // The manifest carries the .sig text as is, and the launcher bakes the .pub text as is: no trimming.
    let sig = String::from_utf8(fixture("installer.exe.sig")).unwrap();
    let pubkey = String::from_utf8(fixture("updater.pub")).unwrap();
    assert!(verify_signature(&data, &sig, &pubkey));
    let mut tampered = data.clone();
    tampered[0] ^= 1;
    assert!(!verify_signature(&tampered, &sig, &pubkey));
}
