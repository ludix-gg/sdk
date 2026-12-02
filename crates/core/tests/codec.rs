#![cfg(feature = "testkit")]

use ludix_core::blob;
use ludix_core::hash::{sha256_bytes, sha256_file};
use ludix_core::model::Encoding;
use ludix_core::sign::{verify, PublicKey, SigningKey};
use ludix_core::CoreError;

#[test]
fn empty_hash() {
    assert_eq!(
        sha256_bytes(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn sha256_file_streams() {
    let dir = std::env::temp_dir().join(format!("ludix-hash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("f.bin");
    let data = vec![7u8; 2_500_000];
    std::fs::write(&p, &data).unwrap();
    let (h, n) = sha256_file(&p).unwrap();
    assert_eq!(n, 2_500_000);
    assert_eq!(h, sha256_bytes(&data));
    std::fs::remove_dir_all(&dir).ok();
}

fn xorshift_bytes(len: usize) -> Vec<u8> {
    let mut s: u64 = 0x9E3779B97F4A7C15;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

#[test]
fn encode_incompressible_is_identity() {
    let data = xorshift_bytes(4096);
    let (enc, out) = blob::encode(&data);
    assert_eq!(enc, Encoding::Identity);
    assert_eq!(out, data);
}

#[test]
fn encode_text_is_zstd_and_roundtrips() {
    let data = "hello ludix ".repeat(1000).into_bytes();
    let (enc, out) = blob::encode(&data);
    assert_eq!(enc, Encoding::Zstd);
    assert!(out.len() < data.len());
    let back = blob::decode(enc, &out, &sha256_bytes(&data), data.len() as u64).unwrap();
    assert_eq!(back, data);
}

#[test]
fn decode_detects_tamper() {
    let data = "hello ludix ".repeat(1000).into_bytes();
    let sha = sha256_bytes(&data);
    let (enc, out) = blob::encode(&data);
    // wrong hash
    let bad = "0".repeat(64);
    assert!(matches!(
        blob::decode(enc, &out, &bad, data.len() as u64),
        Err(CoreError::HashMismatch { .. })
    ));
    // tampered identity bytes
    let mut t = data.clone();
    t[5] ^= 1;
    assert!(matches!(
        blob::decode(Encoding::Identity, &t, &sha, data.len() as u64),
        Err(CoreError::HashMismatch { .. })
    ));
    // wrong size
    assert!(blob::decode(Encoding::Identity, &data, &sha, 3).is_err());
}

#[test]
fn verify_ok_and_tampered() {
    let sk = SigningKey::from_seed([9u8; 32]);
    let pk = PublicKey::from_base64(&sk.public_b64()).unwrap();
    let msg = b"{\"a\":1}".to_vec();
    let sig = sk.sign(&msg);
    verify(&pk, &msg, &sig).unwrap();
    let mut t = msg.clone();
    t[2] ^= 1;
    assert!(matches!(
        verify(&pk, &t, &sig),
        Err(CoreError::BadSignature)
    ));
    assert!(matches!(
        verify(&pk, &msg, "not-base64!!"),
        Err(CoreError::BadSignature)
    ));
    assert!(PublicKey::from_base64("AAAA").is_err());
}

#[test]
fn decode_rejects_oversized_output() {
    let data = vec![0u8; 10 * 1024 * 1024];
    let stored = zstd::encode_all(&data[..], 10).unwrap();
    let r = blob::decode(Encoding::Zstd, &stored, &sha256_bytes(&data), 1024);
    assert!(matches!(r, Err(CoreError::Invalid(_))));
}
