//! Protocol model: channel pointer (spec 5.2) and release manifest (spec 5.3).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::links::{validate_links, LinkEntry};
use crate::paths::{name_key, validate_file_path, validate_remove_path};
use crate::system::{WINDOWS, WINDOWS_X86};
use crate::CoreError;

/// Format of the channel pointer and the release manifest that this build reads (and the only one it accepts).
/// Unknown fields are ignored, so an additive change keeps this number; a change older clients would misread bumps
/// it, and they then stop with `CoreError::UnsupportedSchema` before writing anything.
pub const SCHEMA: u64 = 1;
/// Format of a pointer whose channel never had a Windows build. Only `systems` counts in it. Clients that don't know
/// `systems` refuse it, instead of taking another system's files for Windows ones.
pub const SYSTEMS_SCHEMA: u64 = 2;

/// What a channel serves to one system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemEntry {
    pub release_id: String,
    pub version: String,
    pub manifest_sha256: String,
}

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
    /// What each system gets. When present it is complete, and the fields above only repeat the Windows entry for
    /// older clients. Left out when the channel has only Windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub systems: Option<BTreeMap<String, SystemEntry>>,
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
    /// The file needs run permission (Mac and Linux).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exec: bool,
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
    /// The system this list is for; left out for Windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkEntry>,
}

impl Pointer {
    pub fn parse(bytes: &[u8]) -> Result<Pointer, CoreError> {
        let p: Pointer = serde_json::from_slice(bytes)?;
        match p.schema {
            SCHEMA => Ok(p),
            SYSTEMS_SCHEMA if p.systems.is_some() => Ok(p),
            SYSTEMS_SCHEMA => Err(CoreError::Invalid(
                "a format 2 pointer names no systems".into(),
            )),
            other => Err(CoreError::UnsupportedSchema(other)),
        }
    }

    /// What the channel serves to each system.
    pub fn entries(&self) -> BTreeMap<String, SystemEntry> {
        self.systems.clone().unwrap_or_else(|| {
            let windows = SystemEntry {
                release_id: self.release_id.clone(),
                version: self.version.clone(),
                manifest_sha256: self.manifest_sha256.clone(),
            };
            BTreeMap::from([(WINDOWS.to_string(), windows)])
        })
    }
}

impl Manifest {
    /// The paths of every file and link.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let files = self.files.iter().map(|f| f.path.as_str());
        files.chain(self.links.iter().map(|l| l.path.as_str()))
    }

    pub fn parse(bytes: &[u8]) -> Result<Manifest, CoreError> {
        let m: Manifest = serde_json::from_slice(bytes)?;
        if m.schema != SCHEMA {
            return Err(CoreError::UnsupportedSchema(m.schema));
        }
        let windows = matches!(m.system.as_deref(), None | Some(WINDOWS | WINDOWS_X86));
        if windows && (!m.links.is_empty() || m.files.iter().any(|f| f.exec)) {
            return Err(CoreError::Invalid(
                "a Windows build has no links or run permissions".into(),
            ));
        }
        let key = |p: &str| name_key(m.system.as_deref(), p);
        let mut seen = HashSet::new();
        for path in m.names() {
            validate_file_path(path)?;
            if !seen.insert(key(path)) {
                return Err(CoreError::Invalid(format!(
                    "duplicate path (case-insensitive): {path}"
                )));
            }
        }
        validate_links(m.files.iter().map(|f| f.path.as_str()), &m.links, key)?;
        for r in &m.remove {
            validate_remove_path(r)?;
            let key = key(r);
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
