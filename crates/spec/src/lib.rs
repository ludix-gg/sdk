//! Ludix launcher rules that need no Tauri: shared by the launcher core (`ludix-launcher`) and `ldx`.
//!
//! - [`baked`]: the baked build config (`launcher.config.json`) and its start-up check.
//! - [`args`]: launch options, their pattern dialect and the game arguments they produce.
//! - [`settings`]: settings targets, fixed game args with `{setting}` placeholders, and their checks.
//! - [`web`]: which URLs a launcher may open.
//! - [`template`]: template and build-config checks (`ldx launcher check`, the console save check).

pub mod args;
pub mod baked;
pub mod names;
pub mod settings;
pub mod template;
pub mod web;

/// The SDK's version (every SDK crate and package shares it). A template's `sdk` range is checked against this,
/// never against ldx's own version (ludix-cli is versioned on its own).
pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");
