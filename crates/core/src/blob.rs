//! Blob encoding: zstd level 10 when it is smaller, otherwise identity.

use crate::hash::sha256_bytes;
use crate::model::Encoding;
use crate::CoreError;

pub fn encode(data: &[u8]) -> (Encoding, Vec<u8>) {
    match zstd::encode_all(data, 10) {
        Ok(c) if c.len() < data.len() => (Encoding::Zstd, c),
        _ => (Encoding::Identity, data.to_vec()),
    }
}

/// Like [`encode`] but takes ownership, so identity blobs are not copied.
pub fn encode_owned(data: Vec<u8>) -> (Encoding, Vec<u8>) {
    match zstd::encode_all(&data[..], 10) {
        Ok(c) if c.len() < data.len() => (Encoding::Zstd, c),
        _ => (Encoding::Identity, data),
    }
}

/// Decodes and verifies both size and sha256 of the decoded bytes.
pub fn decode(
    encoding: Encoding,
    stored: &[u8],
    expected_sha: &str,
    expected_size: u64,
) -> Result<Vec<u8>, CoreError> {
    let out = match encoding {
        Encoding::Identity => stored.to_vec(),
        Encoding::Zstd => {
            use std::io::Read;
            let mut buf = Vec::new();
            zstd::Decoder::new(stored)?
                .take(expected_size.saturating_add(1))
                .read_to_end(&mut buf)?;
            if buf.len() as u64 > expected_size {
                return Err(CoreError::Invalid(format!(
                    "decoded output exceeds expected size {expected_size}"
                )));
            }
            buf
        }
    };
    if out.len() as u64 != expected_size {
        return Err(CoreError::Invalid(format!(
            "size mismatch: expected {expected_size}, got {}",
            out.len()
        )));
    }
    let actual = sha256_bytes(&out);
    if actual != expected_sha {
        return Err(CoreError::HashMismatch {
            expected: expected_sha.to_string(),
            actual,
        });
    }
    Ok(out)
}
