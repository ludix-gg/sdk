//! Stage a template for one customer build.
//!
//! A fresh copy of the template folder, then, inside the copy:
//! - `node scripts/generate.mjs --config <config>`: the template's one writer of the generated files
//!   (`src-tauri/launcher.config.json`, `src/generated/config.ts`, `src/generated/assets/`);
//! - the icon set, from the icon option, in `src-tauri/icons/` (the template's own icons are dropped);
//! - the native splash's picture, `src-tauri/splash.png`, from the baked `splash.image` (see [`super::splash`]);
//! - `src-tauri/ludix.build.json`, the Tauri settings for `tauri build --config`.
//!
//! The copy links the template's `node_modules` (so the pnpm store is shared, nothing is installed) and points
//! relative Cargo path dependencies at their absolute location (the copy lives elsewhere).

use super::icons::make_icons;
use super::overrides::{overrides, write_overrides};
use super::BuildError;
use ludix_spec::template::Resolved;
use regex::Regex;
use serde_json::Value;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// Written in the staged `src-tauri/` and passed to `tauri build --config`.
pub const OVERRIDES_FILE: &str = "ludix.build.json";

/// Never copied, at any depth: dependencies and outputs.
const SKIP_ANYWHERE: [&str; 3] = ["node_modules", "target", ".turbo"];
/// Never copied, at these paths: outputs and what the stage writes itself.
const SKIP_AT: [&str; 6] = [
    "dist",
    ".ludix-build",
    "src/generated",
    "src-tauri/gen",
    "src-tauri/launcher.config.json",
    "src-tauri/ludix.build.json",
];

/// What a build is staged with.
#[derive(Debug, Clone)]
pub struct StageOptions {
    pub version: String,
    /// The minisign public key the launcher verifies its updates with (`None`: it cannot self-update).
    pub updater_pubkey: Option<String>,
    /// Whether the build signs its installer (`ldx launcher sign` afterwards).
    pub sign: bool,
}

fn failed(what: &str, path: &Path, e: impl std::fmt::Display) -> BuildError {
    BuildError::failed(format!("stage: {what} {}: {e}", path.display()))
}

fn is_link(p: &Path) -> bool {
    // A junction counts: std reports name-surrogate reparse points (symlinks and junctions) as symlinks.
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// The file that marks a folder as a stage, so [`remove_stage`] may delete it.
pub const STAGE_MARKER: &str = ".ludix-stage";

/// Delete a staged copy. The `node_modules` link is removed first, never followed.
pub fn remove_stage(stage_dir: &Path) -> io::Result<()> {
    // Only a folder `stage` made (it holds STAGE_MARKER), or an empty one: never a folder someone passed by mistake.
    match std::fs::read_dir(stage_dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(mut entries) => {
            if entries.next().is_some() && !stage_dir.join(STAGE_MARKER).is_file() {
                return Err(io::Error::other(format!(
                    "{} is not a stage (it has no {STAGE_MARKER}), so it is not deleted",
                    stage_dir.display()
                )));
            }
        }
    }
    let nm = stage_dir.join("node_modules");
    if is_link(&nm) {
        // A Unix symlink is a file; a Windows junction (or directory symlink) is removed as a directory.
        std::fs::remove_file(&nm).or_else(|_| std::fs::remove_dir(&nm))?;
    }
    match std::fs::remove_dir_all(stage_dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Copy `src` into `dst`, skipping [`SKIP_ANYWHERE`], [`SKIP_AT`] and `exclude` (the stage itself, when it sits
/// inside the template: a copy that contains its own destination never ends).
fn copy_tree(src: &Path, dst: &Path, rel: &str, exclude: &Path) -> Result<(), BuildError> {
    std::fs::create_dir_all(dst).map_err(|e| failed("cannot create", dst, e))?;
    let entries = std::fs::read_dir(src).map_err(|e| failed("cannot read", src, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| failed("cannot read", src, e))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let path = if rel.is_empty() {
            name.to_string()
        } else {
            format!("{rel}/{name}")
        };
        if SKIP_ANYWHERE.contains(&name.as_ref()) || SKIP_AT.contains(&path.as_str()) {
            continue;
        }
        let from = entry.path();
        if from == exclude {
            continue;
        }
        let to = dst.join(&*name);
        // Follows links, as a copy of the template would.
        if from.is_dir() {
            copy_tree(&from, &to, &path, exclude)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| failed("cannot copy", &from, e))?;
        }
    }
    Ok(())
}

/// `p` with `.` and `..` applied, without touching the disk.
fn normalise(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// An absolute path as Cargo.toml wants it: forward slashes, no `\\?\` prefix.
fn absolute_for_toml(p: &Path) -> String {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| normalise(p));
    let s = p.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).replace('\\', "/")
}

static PATH_DEP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(\bpath\s*=\s*")([^"]+)(")"#).unwrap());

/// Rewrite relative `path = "..."` entries in `cargo_toml` against `original_dir` (where the template lives).
fn absolute_cargo_paths(cargo_toml: &Path, original_dir: &Path) -> Result<(), BuildError> {
    let text =
        std::fs::read_to_string(cargo_toml).map_err(|e| failed("cannot read", cargo_toml, e))?;
    let fixed = PATH_DEP.replace_all(&text, |c: &regex::Captures| {
        let p = Path::new(&c[2]);
        if p.is_absolute() || c[2].starts_with('/') {
            c[0].to_string()
        } else {
            format!(
                "{}{}{}",
                &c[1],
                absolute_for_toml(&original_dir.join(p)),
                &c[3]
            )
        }
    });
    std::fs::write(cargo_toml, fixed.as_bytes()).map_err(|e| failed("cannot write", cargo_toml, e))
}

fn link_node_modules(template_dir: &Path, stage_dir: &Path) -> Result<(), BuildError> {
    let src = template_dir.join("node_modules");
    if !src.is_dir() {
        return Ok(()); // tests and check-only use; the frontend step needs `pnpm install` first
    }
    let src = std::fs::canonicalize(&src).map_err(|e| failed("cannot resolve", &src, e))?;
    let dst = stage_dir.join("node_modules");
    #[cfg(windows)]
    let r = junction::create(&src, &dst);
    #[cfg(not(windows))]
    let r = std::os::unix::fs::symlink(&src, &dst);
    r.map_err(|e| failed("cannot link node_modules to", &src, e))
}

fn generate(stage_dir: &Path, config_path: &Path) -> Result<(), BuildError> {
    let out = Command::new("node")
        .arg("scripts/generate.mjs")
        .arg("--config")
        .arg(config_path)
        .current_dir(stage_dir)
        .output()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                BuildError::failed("node not found on PATH (scripts/generate.mjs needs it)")
            }
            _ => BuildError::failed(format!("scripts/generate.mjs could not start: {e}")),
        })?;
    if !out.status.success() {
        let code = out
            .status
            .code()
            .map_or("signal".to_string(), |c| c.to_string());
        return Err(BuildError::failed(format!(
            "scripts/generate.mjs failed (exit {code}): {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

/// Build `stage_dir` (replacing anything there) from the template in `template_dir` for `resolved`.
pub fn stage(
    resolved: &Resolved,
    template_dir: &Path,
    stage_dir: &Path,
    opts: &StageOptions,
) -> Result<(), BuildError> {
    let template_dir = std::fs::canonicalize(template_dir)
        .map_err(|e| failed("cannot resolve", template_dir, e))?;
    remove_stage(stage_dir).map_err(|e| failed("cannot remove the old stage", stage_dir, e))?;
    std::fs::create_dir_all(stage_dir).map_err(|e| failed("cannot create", stage_dir, e))?;
    let marker = stage_dir.join(STAGE_MARKER);
    std::fs::write(
        &marker,
        "made by ldx launcher build: this folder is deleted and remade on each build
",
    )
    .map_err(|e| failed("cannot write", &marker, e))?;
    let exclude =
        std::fs::canonicalize(stage_dir).map_err(|e| failed("cannot resolve", stage_dir, e))?;
    copy_tree(&template_dir, stage_dir, "", &exclude)?;
    let generated = stage_dir.join("src").join("generated");
    std::fs::create_dir_all(&generated).map_err(|e| failed("cannot create", &generated, e))?;
    let tauri_dir = stage_dir.join("src-tauri");
    absolute_cargo_paths(
        &tauri_dir.join("Cargo.toml"),
        &template_dir.join("src-tauri"),
    )?;
    link_node_modules(&template_dir, stage_dir)?;

    generate(stage_dir, &resolved.config_path)?;

    let icon_key = resolved.template["options"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["type"] == "icon")
        .and_then(|o| o["key"].as_str());
    let icon = icon_key
        .and_then(|k| resolved.image_paths.get(k))
        .ok_or_else(|| {
            BuildError::failed(
                "the template has no icon option value to make the launcher icons from",
            )
        })?;
    let icons = tauri_dir.join("icons");
    match std::fs::remove_dir_all(&icons) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            return Err(failed("cannot remove", &icons, e))
        }
        _ => {}
    }
    make_icons(icon, &icons)?;
    super::splash::write_splash_png(stage_dir)?;

    let conf_path = tauri_dir.join("tauri.conf.json");
    let conf: Value = std::fs::read_to_string(&conf_path)
        .map_err(|e| failed("cannot read", &conf_path, e))
        .and_then(|t| {
            serde_json::from_str(&t).map_err(|e| failed("cannot parse", &conf_path, e))
        })?;
    let o = overrides(
        resolved,
        &conf,
        &opts.version,
        opts.updater_pubkey.as_deref(),
    )?;
    let out = tauri_dir.join(OVERRIDES_FILE);
    write_overrides(&out, o, &conf, &resolved.system).map_err(|e| failed("cannot write", &out, e))
}
