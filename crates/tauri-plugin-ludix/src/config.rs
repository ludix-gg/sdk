//! Plugin configuration (`plugins.ludix` in tauri.conf.json) and pure path resolution.

use crate::error::Error;
use ludix_core::system::Family;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use url::Url;

fn default_channel() -> String {
    "live".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub cdn: Url,
    #[serde(default)]
    pub launcher: Option<LauncherConfig>,
    #[serde(default)]
    pub games: Vec<GameConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherConfig {
    pub project: String,
    #[serde(default = "default_channel")]
    pub channel: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConfig {
    pub id: String,
    pub project: String,
    /// Base64 ed25519 public key of the project.
    pub public_key: String,
    #[serde(default = "default_channel")]
    pub channel: String,
    /// Relative (to the launcher's folder, see [`BaseDirs::exe_dir`]), absolute, or `{appData}`/`{localData}` prefixed.
    pub install_dir: String,
    #[serde(default)]
    pub launch: Option<LaunchSpec>,
    /// Left out, the best build for this computer is installed. `"windows"` installs the Windows build on every
    /// system: for a studio that ships its Linux files in that list, or runs the game through Wine.
    #[serde(default)]
    pub system: Option<String>,
}

impl GameConfig {
    /// The config with `launch.systems` applied for a computer of `family`.
    pub fn on(mut self, family: Option<Family>) -> GameConfig {
        let Some(launch) = &mut self.launch else {
            return self;
        };
        let mut systems = std::mem::take(&mut launch.systems);
        let Some(own) = family.and_then(|f| systems.remove(&f)) else {
            return self;
        };
        if let Some(exe) = own.exe {
            launch.exe = exe;
        }
        if let Some(args) = own.args {
            launch.args = args;
        }
        if own.cwd.is_some() {
            launch.cwd = own.cwd;
        }
        if let Some(dir) = own.install_dir {
            self.install_dir = dir;
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchSpec {
    /// Path of the game executable, or on a Mac of its `.app`; must resolve inside the install dir.
    pub exe: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub allow_extra_args: bool,
    #[serde(default)]
    pub cwd: Option<String>,
    /// What differs per system (`windows`, `macos`, `linux`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub systems: BTreeMap<Family, SystemLaunch>,
}

/// Start settings for one system. What is left out comes from [`LaunchSpec`] and [`GameConfig`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SystemLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_dir: Option<String>,
}

/// Base folders used to resolve `installDir`. Kept separate from Tauri so resolution is a pure function.
#[derive(Debug, Clone)]
pub struct BaseDirs {
    /// Where relative folders start: the launcher's folder, or one in `local_data` when games can't be kept there
    /// ([`relative_root`]).
    pub exe_dir: PathBuf,
    pub app_data: PathBuf,
    pub local_data: PathBuf,
}

/// Where relative install folders of the launcher at `exe` start. Next to it, except inside a Mac app (signed, and
/// replaced by an update), an AppImage mounted at `appdir` (read-only) or a Linux package's folder: there it is
/// a folder of its own in `local_data`, which also holds the launcher's files. A launcher the player unpacked under
/// `/opt` isn't a package: its folder is `writable`.
pub fn relative_root(
    exe: &Path,
    local_data: &Path,
    appdir: Option<&Path>,
    writable: impl FnOnce(&Path) -> bool,
) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let in_app = dir.ends_with("Contents/MacOS");
    let in_image = appdir.is_some_and(|a| exe.starts_with(a));
    let in_package = cfg!(target_os = "linux")
        && ["/usr", "/opt"].iter().any(|d| exe.starts_with(d))
        && !writable(dir);
    Some(if in_app || in_image || in_package {
        local_data.join("games")
    } else {
        dir.to_path_buf()
    })
}

/// Whether the user may add files to `dir`. Only asked on Linux.
#[cfg(target_os = "linux")]
pub(crate) fn is_writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(dir) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `dir` is a valid C string for the whole call.
    unsafe { libc::access(dir.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn is_writable(_dir: &Path) -> bool {
    true
}

/// Resolve a configured `installDir` to an absolute (not yet canonical) path.
pub fn resolve_install_dir(raw: &str, base: &BaseDirs) -> Result<PathBuf, Error> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(Error::invalid("installDir is empty"));
    }
    if let Some(rest) = raw.strip_prefix('{') {
        let (name, tail) = rest
            .split_once('}')
            .ok_or_else(|| Error::invalid(format!("installDir {raw:?}: unterminated '{{'")))?;
        let root = match name {
            "appData" => &base.app_data,
            "localData" => &base.local_data,
            other => {
                return Err(Error::invalid(format!(
                    "installDir: unknown prefix {{{other}}} (use {{appData}} or {{localData}})"
                )))
            }
        };
        let tail = tail.trim_start_matches(['/', '\\']);
        return Ok(if tail.is_empty() {
            root.clone()
        } else {
            root.join(tail)
        });
    }
    let p = Path::new(raw);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.exe_dir.join(p)
    })
}

/// The folder of a non-default channel cannot be derived from the live folder: the player has to
/// choose one (`set_channel_dir`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeedsChoice;

impl std::fmt::Display for NeedsChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("choose a folder for this channel")
    }
}

impl std::error::Error for NeedsChoice {}

/// Default folder of a non-default channel: the sibling `<parent of live>/<live name> (<label>)`,
/// e.g. `C:\G\Aurora Online` + `Beta` → `C:\G\Aurora Online (Beta)` (spec §9). Sibling folders
/// never nest with live or with each other.
///
/// `NeedsChoice` when `live` has no parent or no file name (a drive root such as `C:\` or `D:\`),
/// or when `label` cannot be part of a folder name (empty, a path separator, `:`, `..`, or a
/// character Windows refuses in names).
pub fn channel_dir(live: &Path, label: &str) -> Result<PathBuf, NeedsChoice> {
    let label = label.trim();
    let bad_char = |c: char| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
    };
    if label.is_empty() || label.chars().any(bad_char) || label.trim_end_matches('.').is_empty() {
        return Err(NeedsChoice);
    }
    let (Some(parent), Some(name)) = (live.parent(), live.file_name()) else {
        return Err(NeedsChoice);
    };
    let mut sibling = name.to_os_string();
    sibling.push(format!(" ({label})"));
    Ok(parent.join(sibling))
}

/// Canonicalise `p` even if its tail does not exist yet: canonicalise the longest existing
/// ancestor (resolving symlinks and junctions) and append the rest, applying `..` lexically.
/// Fails closed on dangling links.
pub fn canonical_lenient(p: &Path) -> std::io::Result<PathBuf> {
    use std::path::Component;
    let abs = std::path::absolute(p)?;
    let mut canon = PathBuf::new();
    let mut in_tail = false;
    let mut root_done = false;
    for comp in abs.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir => canon.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if in_tail {
                    // A `..` after a non-existent component cannot be resolved against the real
                    // filesystem (the skipped part might not exist, but what follows could pass
                    // through a link). Fail closed instead of guessing, whatever `absolute` did.
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "'..' after a non-existent path component",
                    ));
                }
                canon.pop();
            }
            Component::Normal(name) => {
                if canon.as_os_str().is_empty() {
                    canon.push(name);
                    continue;
                }
                if !in_tail {
                    if !root_done {
                        // Canonicalise the bare root once so every result carries the same prefix form.
                        root_done = true;
                        if let Ok(c) = std::fs::canonicalize(&canon) {
                            canon = c;
                        }
                    }
                    let cand = canon.join(name);
                    if std::fs::symlink_metadata(&cand).is_ok() {
                        canon = std::fs::canonicalize(&cand)?;
                        continue;
                    }
                    in_tail = true;
                }
                canon.push(name);
            }
        }
    }
    Ok(canon)
}

/// Path comparison key: case-insensitive on Windows.
pub fn cmp_key(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p.to_path_buf()
    }
}

/// True if `inner` equals or is inside `outer` (both canonical).
pub fn is_within(inner: &Path, outer: &Path) -> bool {
    cmp_key(inner).starts_with(cmp_key(outer))
}

/// Resolve `exe` (relative to `install_dir`, or absolute) and require that, after
/// canonicalisation (symlinks/junctions followed), it lies inside `install_dir`.
pub fn resolve_inside(install_dir: &Path, exe: &str) -> Result<PathBuf, Error> {
    if exe.trim().is_empty() {
        return Err(Error::invalid("path is empty"));
    }
    // canonical_lenient fails closed with InvalidInput on a path it refuses to resolve (e.g. `..` after a
    // missing folder, which Unix's `absolute` leaves in place); that is a bad config, not an I/O failure.
    let canon_or_invalid = |p: &Path| {
        canonical_lenient(p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidInput {
                Error::invalid(format!("{exe:?}: {e}"))
            } else {
                Error::from(e)
            }
        })
    };
    let root = canon_or_invalid(install_dir)?;
    let p = Path::new(exe);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    };
    let canon = canon_or_invalid(&full)?;
    if !is_within(&canon, &root) {
        return Err(Error::invalid(format!(
            "{exe:?} resolves outside the install dir"
        )));
    }
    Ok(canon)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> BaseDirs {
        BaseDirs {
            exe_dir: PathBuf::from(if cfg!(windows) {
                r"C:\launcher"
            } else {
                "/launcher"
            }),
            app_data: PathBuf::from(if cfg!(windows) {
                r"C:\data\roaming\app"
            } else {
                "/data/roaming/app"
            }),
            local_data: PathBuf::from(if cfg!(windows) {
                r"C:\data\local\app"
            } else {
                "/data/local/app"
            }),
        }
    }

    #[test]
    fn parse_defaults_and_camel_case() {
        let c: Config = serde_json::from_value(serde_json::json!({
            "cdn": "https://cdn.ludix.gg",
            "launcher": { "project": "prj_l" },
            "games": [{
                "id": "main", "project": "prj_1", "publicKey": "AAAA", "installDir": ".",
                "launch": { "exe": "main.exe" }
            }]
        }))
        .unwrap();
        assert_eq!(c.cdn.as_str(), "https://cdn.ludix.gg/");
        assert_eq!(c.launcher.as_ref().unwrap().channel, "live");
        let g = &c.games[0];
        assert_eq!(g.channel, "live");
        assert_eq!(g.public_key, "AAAA");
        let l = g.launch.as_ref().unwrap();
        assert!(l.args.is_empty());
        assert!(!l.allow_extra_args);
        assert!(l.cwd.is_none());
    }

    #[test]
    fn a_system_overrides_only_what_it_names() {
        let game: GameConfig = serde_json::from_value(serde_json::json!({
            "id": "a", "project": "p", "publicKey": "k", "installDir": "game",
            "launch": {
                "exe": "Game.exe", "args": ["-online"], "cwd": "bin", "allowExtraArgs": true,
                "systems": {
                    "macos": { "exe": "Game.app", "installDir": "{localData}/game" },
                    "linux": { "exe": "game.x86_64", "args": [], "cwd": "." }
                }
            }
        }))
        .unwrap();
        let on = |f| {
            let g = game.clone().on(f);
            let l = g.launch.unwrap();
            assert!(l.allow_extra_args && l.systems.is_empty() || f.is_none());
            (l.exe, l.args, l.cwd.unwrap(), g.install_dir)
        };
        let is = |exe: &str, args: &[&str], cwd: &str, dir: &str| {
            let args = args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
            (exe.to_string(), args, cwd.to_string(), dir.to_string())
        };
        let own = is("Game.exe", &["-online"], "bin", "game");
        assert_eq!(on(Some(Family::Windows)), own);
        assert_eq!(on(None), own);
        assert_eq!(
            on(Some(Family::Mac)),
            is("Game.app", &["-online"], "bin", "{localData}/game")
        );
        assert_eq!(on(Some(Family::Linux)), is("game.x86_64", &[], ".", "game"));
    }

    #[test]
    fn a_misspelled_system_or_field_is_refused() {
        for systems in [
            serde_json::json!({ "mac": { "exe": "Game.app" } }),
            serde_json::json!({ "linux": { "executable": "game" } }),
        ] {
            let launch = serde_json::json!({ "exe": "g.exe", "systems": systems });
            assert!(
                serde_json::from_value::<LaunchSpec>(launch).is_err(),
                "{systems}"
            );
        }
    }

    #[test]
    fn folders_start_next_to_the_launcher_unless_games_cant_be_kept_there() {
        let data = Path::new("/home/p/.local/share/app");
        let root = |exe: &str, appdir: Option<&str>| {
            relative_root(Path::new(exe), data, appdir.map(Path::new), |_| false).unwrap()
        };
        assert_eq!(
            root("/games/launcher/run", None),
            Path::new("/games/launcher")
        );
        let data = data.join("games");
        assert_eq!(root("/Applications/L.app/Contents/MacOS/L", None), data);
        assert_eq!(root("/tmp/.mount_L/usr/bin/l", Some("/tmp/.mount_L")), data);
        assert_eq!(
            root("/games/launcher/run", Some("/tmp/.mount_L")),
            Path::new("/games/launcher")
        );
        if cfg!(target_os = "linux") {
            assert_eq!(root("/usr/bin/l", None), data);
            assert_eq!(root("/opt/l/l", None), data);
        }
        // Unpacked there by the player, with the game beside it.
        let unpacked = relative_root(Path::new("/opt/l/l"), &data, None, |_| true);
        assert_eq!(unpacked.unwrap(), Path::new("/opt/l"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_folder_of_ones_own_is_writable() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_writable(dir.path()));
        assert!(!is_writable(&dir.path().join("missing")));
    }

    #[test]
    fn parse_minimal_and_explicit_values() {
        let c: Config =
            serde_json::from_value(serde_json::json!({ "cdn": "https://c.example" })).unwrap();
        assert!(c.launcher.is_none() && c.games.is_empty());
        let g: GameConfig = serde_json::from_value(serde_json::json!({
            "id": "a", "project": "p", "publicKey": "k", "channel": "beta", "installDir": "x",
            "launch": { "exe": "a.exe", "args": ["-x"], "allowExtraArgs": true, "cwd": "bin" }
        }))
        .unwrap();
        assert_eq!(g.channel, "beta");
        let l = g.launch.unwrap();
        assert_eq!(
            (l.args, l.allow_extra_args, l.cwd),
            (vec!["-x".to_string()], true, Some("bin".to_string()))
        );
        assert!(serde_json::from_value::<Config>(serde_json::json!({})).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn channel_dir_is_sibling_with_label() {
        assert_eq!(
            channel_dir(Path::new(r"C:\G\Aurora Online"), "Beta").unwrap(),
            PathBuf::from(r"C:\G\Aurora Online (Beta)")
        );
        // Canonical (verbatim) paths keep their prefix.
        assert_eq!(
            channel_dir(Path::new(r"\\?\D:\Games\Aurora"), "Alpha Test").unwrap(),
            PathBuf::from(r"\\?\D:\Games\Aurora (Alpha Test)")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn channel_dir_is_sibling_with_label() {
        assert_eq!(
            channel_dir(Path::new("/G/Aurora Online"), "Beta").unwrap(),
            PathBuf::from("/G/Aurora Online (Beta)")
        );
    }

    #[test]
    fn channel_dir_for_drive_root_needs_choice() {
        let roots: &[&str] = if cfg!(windows) {
            &[r"C:\", r"D:\", r"\\?\C:\", "D:"]
        } else {
            &["/"]
        };
        for r in roots {
            assert_eq!(channel_dir(Path::new(r), "Beta"), Err(NeedsChoice), "{r}");
        }
        // A label that is not a plain folder-name part cannot be used either.
        let live = base().exe_dir.join("Aurora");
        for bad in ["", "  ", "a/b", r"a\b", "..", "a:b"] {
            assert_eq!(channel_dir(&live, bad), Err(NeedsChoice), "{bad:?}");
        }
    }

    #[test]
    fn install_dir_relative_resolves_against_exe_dir() {
        let b = base();
        assert_eq!(
            resolve_install_dir("game", &b).unwrap(),
            b.exe_dir.join("game")
        );
        assert_eq!(resolve_install_dir(".", &b).unwrap(), b.exe_dir);
    }

    #[test]
    fn install_dir_absolute_is_kept() {
        let abs = if cfg!(windows) {
            r"D:\games\x"
        } else {
            "/games/x"
        };
        assert_eq!(
            resolve_install_dir(abs, &base()).unwrap(),
            PathBuf::from(abs)
        );
    }

    #[test]
    fn install_dir_app_dir_prefixes() {
        let b = base();
        assert_eq!(
            resolve_install_dir("{appData}/Foo/game", &b).unwrap(),
            b.app_data.join("Foo").join("game")
        );
        assert_eq!(
            resolve_install_dir("{localData}", &b).unwrap(),
            b.local_data
        );
        assert_eq!(
            resolve_install_dir("{localData}\\g", &b).unwrap(),
            b.local_data.join("g")
        );
        assert!(resolve_install_dir("{nope}/x", &b).is_err());
        assert!(resolve_install_dir("", &b).is_err());
    }

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let install = t.path().join("game");
        std::fs::create_dir_all(install.join("bin")).unwrap();
        std::fs::write(install.join("bin").join("main.exe"), b"x").unwrap();
        let canon = std::fs::canonicalize(&install).unwrap();
        (t, canon)
    }

    #[test]
    fn exe_inside_ok_even_if_missing() {
        let (_t, install) = setup();
        let p = resolve_inside(&install, "bin/main.exe").unwrap();
        assert!(is_within(&p, &install));
        assert!(resolve_inside(&install, "not/yet/there.exe").is_ok());
        assert!(resolve_inside(&install, "bin/../bin/main.exe").is_ok());
    }

    #[test]
    fn exe_dotdot_escape_rejected() {
        let (_t, install) = setup();
        assert!(resolve_inside(&install, "../evil.exe").is_err());
        assert!(resolve_inside(&install, "bin/../../evil.exe").is_err());
        assert!(resolve_inside(&install, "").is_err());
    }

    #[test]
    fn exe_absolute_outside_rejected_inside_ok() {
        let (t, install) = setup();
        let outside = t.path().join("other.exe");
        assert!(resolve_inside(&install, outside.to_str().unwrap()).is_err());
        let inside = install.join("bin").join("main.exe");
        assert!(resolve_inside(&install, inside.to_str().unwrap()).is_ok());
    }

    #[test]
    fn exe_sibling_with_shared_prefix_rejected() {
        let (t, install) = setup();
        let sibling = t.path().join("game-evil");
        std::fs::create_dir_all(&sibling).unwrap();
        assert!(resolve_inside(&install, sibling.join("x.exe").to_str().unwrap()).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn exe_through_junction_outside_rejected() {
        let (t, install) = setup();
        let outside = t.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("evil.exe"), b"x").unwrap();
        let link = install.join("link");
        let status = std::process::Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(status.status.success(), "mklink /J failed: {status:?}");
        let err = resolve_inside(&install, "link/evil.exe").unwrap_err();
        assert_eq!(err.kind, crate::error::ErrorKind::Invalid);
        // A not-yet-existing file below the junction is also outside.
        assert!(resolve_inside(&install, "link/new/evil.exe").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn exe_through_symlink_outside_rejected() {
        let (t, install) = setup();
        let outside = t.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, install.join("link")).unwrap();
        assert!(resolve_inside(&install, "link/evil.exe").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn exe_through_file_symlink_outside_rejected_if_permitted() {
        let (t, install) = setup();
        let target = t.path().join("evil.exe");
        std::fs::write(&target, b"x").unwrap();
        if std::os::windows::fs::symlink_file(&target, install.join("evil.exe")).is_err() {
            eprintln!("skipping: symlink creation not permitted on this machine");
            return;
        }
        assert!(resolve_inside(&install, "evil.exe").is_err());
    }

    #[test]
    fn dotdot_after_nonexistent_component_is_rejected() {
        let (_t, install) = setup();
        // Algorithm-level: never silently accepted whatever std::path::absolute does with `..`.
        let p = install
            .join("nonexistent")
            .join("..")
            .join("bin")
            .join("main.exe");
        if let Ok(c) = canonical_lenient(&p) {
            // Only acceptable if `..` was collapsed and the result is the real, inside path.
            assert!(is_within(&c, &install));
        }
        assert!(resolve_inside(&install, "nonexistent/../../evil.exe").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn dotdot_after_nonexistent_then_symlink_outside_rejected() {
        let (t, install) = setup();
        let outside = t.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, install.join("link")).unwrap();
        assert!(resolve_inside(&install, "nonexistent/../link/evil.exe").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dotdot_after_nonexistent_then_junction_outside_rejected() {
        let (t, install) = setup();
        let outside = t.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let link = install.join("link");
        let out = std::process::Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(resolve_inside(&install, "nonexistent/../link/evil.exe").is_err());
    }
}
