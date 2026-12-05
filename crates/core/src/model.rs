//! Protocol model: channel pointer (spec 5.2) and release manifest (spec 5.3).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::paths::{fold, validate_file_path, validate_remove_path};
use crate::CoreError;

/// Format of the channel pointer and the release manifest that this build reads (and the only one it accepts).
/// Unknown fields are ignored, so an additive change keeps this number; a change older clients would misread bumps
/// it, and they then stop with `CoreError::UnsupportedSchema` before writing anything.
pub const SCHEMA: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointer {
    pub schema: u64,
    pub project_id: String,
    pub channel: String,
    pub seq: u64,
    pub release_id: String,
    pub version: String,
    pub manifest_sha256: String,
    pub published_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    Zstd,
    Identity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    #[default]
    Managed,
    Preserve,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobInfo {
    pub encoding: Encoding,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub blob: BlobInfo,
    #[serde(default)]
    pub policy: Policy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u64,
    pub project_id: String,
    pub release_id: String,
    pub version: String,
    pub created_at: String,
    pub files: Vec<FileEntry>,
    #[serde(default)]
    pub remove: Vec<String>,
}

impl Pointer {
    pub fn parse(bytes: &[u8]) -> Result<Pointer, CoreError> {
        let p: Pointer = serde_json::from_slice(bytes)?;
        if p.schema != SCHEMA {
            return Err(CoreError::UnsupportedSchema(p.schema));
        }
        Ok(p)
    }
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Manifest, CoreError> {
        let m: Manifest = serde_json::from_slice(bytes)?;
        if m.schema != SCHEMA {
            return Err(CoreError::UnsupportedSchema(m.schema));
        }
        let mut seen = HashSet::new();
        for f in &m.files {
            validate_file_path(&f.path)?;
            if !seen.insert(fold(&f.path)) {
                return Err(CoreError::Invalid(format!(
                    "duplicate path (case-insensitive): {}",
                    f.path
                )));
            }
        }
        for r in &m.remove {
            validate_remove_path(r)?;
            let key = fold(r);
            let overlaps = match key.strip_suffix('/') {
                Some(dir) => {
                    let prefix = format!("{dir}/");
                    seen.contains(dir) || seen.iter().any(|p| p.starts_with(&prefix))
                }
                None => seen.contains(&key),
            };
            if overlaps {
                return Err(CoreError::Invalid(format!(
                    "remove entry overlaps a file: {r}"
                )));
            }
        }
        Ok(m)
    }
}
