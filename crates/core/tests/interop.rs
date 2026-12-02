//! Verifies the signed fixture in `spec/vectors/signed`, written by the Ludix server's
//! fixture generator: the client must accept exactly what the server signs.

use std::path::PathBuf;

use ludix_core::hash::sha256_bytes;
use ludix_core::model::{Manifest, Pointer, Policy};
use ludix_core::sign::{verify, PublicKey};

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/vectors/signed")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

#[test]
fn interop_python_fixture_verifies() {
    let key = PublicKey::from_base64(std::str::from_utf8(&fixture("pubkey.b64")).unwrap()).unwrap();
    let pointer = fixture("pointer.json");
    let manifest = fixture("manifest.json");
    verify(
        &key,
        &pointer,
        std::str::from_utf8(&fixture("pointer.json.sig")).unwrap(),
    )
    .unwrap();
    verify(
        &key,
        &manifest,
        std::str::from_utf8(&fixture("manifest.json.sig")).unwrap(),
    )
    .unwrap();

    let p = Pointer::parse(&pointer).unwrap();
    let m = Manifest::parse(&manifest).unwrap();
    assert_eq!(p.manifest_sha256, sha256_bytes(&manifest));
    assert_eq!(p.release_id, m.release_id);
    assert_eq!(p.seq, 7);
    assert_eq!(m.files.len(), 4);
    assert_eq!(m.remove, vec!["Legacy/", "Data/OldPatch.dll"]);
    assert!(m
        .files
        .iter()
        .any(|f| f.path == "Config/settings.ini" && f.policy == Policy::Preserve));
    assert!(m.files.iter().any(|f| f.path == "ünï/日本.txt"));
}
