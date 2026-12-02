//! Ed25519 signature verification. Keys and signatures are standard base64.

use crate::CoreError;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};

#[derive(Debug, Clone)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
    pub fn from_base64(s: &str) -> Result<PublicKey, CoreError> {
        let raw = STANDARD
            .decode(s.trim())
            .map_err(|e| CoreError::Invalid(format!("public key base64: {e}")))?;
        let arr: [u8; 32] = raw
            .try_into()
            .map_err(|_| CoreError::Invalid("public key must be 32 bytes".into()))?;
        VerifyingKey::from_bytes(&arr)
            .map(PublicKey)
            .map_err(|e| CoreError::Invalid(format!("public key: {e}")))
    }
}

pub fn verify(key: &PublicKey, data: &[u8], sig_b64: &str) -> Result<(), CoreError> {
    let raw = STANDARD
        .decode(sig_b64.trim())
        .map_err(|_| CoreError::BadSignature)?;
    let arr: [u8; 64] = raw.try_into().map_err(|_| CoreError::BadSignature)?;
    key.0
        .verify_strict(data, &Signature::from_bytes(&arr))
        .map_err(|_| CoreError::BadSignature)
}

#[cfg(feature = "testkit")]
pub struct SigningKey(ed25519_dalek::SigningKey);

#[cfg(feature = "testkit")]
impl SigningKey {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        SigningKey(ed25519_dalek::SigningKey::from_bytes(&seed))
    }

    pub fn sign(&self, data: &[u8]) -> String {
        use ed25519_dalek::Signer;
        STANDARD.encode(self.0.sign(data).to_bytes())
    }

    pub fn public_b64(&self) -> String {
        STANDARD.encode(self.0.verifying_key().to_bytes())
    }
}
