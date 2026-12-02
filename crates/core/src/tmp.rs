//! Temp-file naming: `<name>.part-<8 random hex>` next to the target.

use std::path::{Path, PathBuf};

/// True for names produced by [`part_path`]: `<name>.part-<8 lowercase hex>`.
pub(crate) fn is_part_name(name: &str) -> bool {
    match name.rsplit_once(".part-") {
        Some((stem, suffix)) => {
            !stem.is_empty()
                && suffix.len() == 8
                && suffix
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        }
        None => false,
    }
}

/// Returns the sibling temp path for `target`, e.g. `state.json.part-1a2b3c4d`.
pub(crate) fn part_path(target: &Path) -> PathBuf {
    let mut buf = [0u8; 4];
    getrandom::fill(&mut buf).expect("OS random source unavailable");
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".part-{}", hex::encode(buf)));
    target.with_file_name(name)
}
