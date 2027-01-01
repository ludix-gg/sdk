//! `ldx upgrade`: replaces this ldx with the newest release for its platform, from the CDN it was built for.
//!
//! 1. The release list (`<cdn>/ldx/latest.json`) and its minisign signature (`latest.json.minisig`) are fetched. The
//!    signature must verify with a key built into this ldx before any field of the list is read, and its trusted
//!    comment must name the version the list names. No signature, a bad one or a mismatch: nothing happens.
//! 2. The entry for this binary's platform gives the versioned archive (never the moving `latest/` copy), its size and
//!    its sha256. The archive is downloaded, checked, and only the ldx binary is taken out of it.
//! 3. The new binary is written next to this one and must print the expected `--version` line before it replaces
//!    this one: an atomic rename on Linux (the file mode kept, a symlink followed to its file); on Windows, where a
//!    running exe can't be overwritten, this one is renamed aside first (and renamed back if the swap fails), and the
//!    old copy is deleted by a later run.
//!
//! Any failure before the swap leaves the working ldx as it was. Only release builds (`scripts/ldx-dist.sh`) upgrade
//! themselves: a per-commit build or a build from source refuses, and nothing calls this on its own.

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::endpoints;
use crate::out::Out;
use crate::ui::render::size;

/// Where the release list lives on the CDN; its signature is the same URL plus [`SIGNATURE_SUFFIX`].
pub const MANIFEST_PATH: &str = "/ldx/latest.json";
pub const SIGNATURE_SUFFIX: &str = ".minisig";

/// The minisign public keys that sign production release lists: the primary signs every release; the backup, kept
/// offline, signs a release that brings a new primary if the primary is ever lost or exposed. A key here is trusted
/// by every ldx built from this source, so changing the list is a release decision. Empty: this build can't upgrade
/// itself (it says so and changes nothing).
pub const PRODUCTION_KEYS: &[&str] = &[
    "RWTSqidSXFLYHQt8CDyUQP8s+J/053fugkvWTcTtTeToIkbuOvykeIDD", // primary (the release workflow's LDX_UPGRADE_KEY)
    "RWTwkGoAaSQMlea6l2KCcVx7P7/Y5Dejk3h4z4vwcoN541gEYMAO3NEc", // backup, kept offline
];
/// The same for the dev environment's builds, with their own key (LDX_UPGRADE_KEY_DEV).
pub const DEV_KEYS: &[&str] = &["RWSCwrqrcC2agrmp9pKzKLi4cm437jJr+RqJHVwdgkj0N5vUIoWQWJ9k"];

/// The steps `ldx upgrade` shows.
pub const STEPS: [&str; 3] = ["Check for updates", "Download", "Install"];

const MAX_MANIFEST: usize = 256 * 1024;
const MAX_SIGNATURE: usize = 4 * 1024;
const MAX_ARCHIVE: u64 = 200 * 1024 * 1024;

/// What one upgrade runs with. [`Options::for_this_build`] is all `ldx upgrade` ever uses; tests build their own
/// against a local server.
#[derive(Debug, Clone)]
pub struct Options {
    pub manifest_url: String,
    pub current_version: String,
    /// `production` or `dev`: the list must be for the same environment.
    pub environment: String,
    /// `std::env::consts::OS` / `ARCH` of this binary.
    pub os: String,
    pub arch: String,
    /// minisign public keys (base64), any of which may sign the list.
    pub keys: Vec<String>,
    /// The file to replace (this ldx, symlinks resolved).
    pub exe: PathBuf,
    /// [`endpoints::DIST_KIND`]: only `release` upgrades.
    pub dist_kind: String,
    /// What the new binary must print for `--version`, given its version.
    pub version_line: fn(&str) -> String,
    /// Move this ldx aside before the new one takes its place (Windows, where a running exe can't be replaced);
    /// otherwise one atomic rename. Set from the platform; tests run both ways.
    pub move_aside: bool,
    /// Tests: the swap fails (after this ldx was moved aside, with [`Options::move_aside`]), to check it is put back.
    #[doc(hidden)]
    pub fail_swap: bool,
}

/// The file a running ldx at `exe` is: a symlink (`/usr/local/bin/ldx -> /opt/ldx/ldx`) is followed on Unix, so
/// the file it points to is replaced and the link keeps working.
pub fn resolve_exe(exe: PathBuf) -> PathBuf {
    if cfg!(unix) {
        std::fs::canonicalize(&exe).unwrap_or(exe)
    } else {
        exe
    }
}

fn this_build_version_line(version: &str) -> String {
    format!("ldx {}", endpoints::version_text(version))
}

impl Options {
    pub fn for_this_build() -> Result<Options> {
        let exe = resolve_exe(std::env::current_exe().context("cannot find this ldx's own file")?);
        let production = endpoints::is_production();
        Ok(Options {
            manifest_url: format!(
                "{}{MANIFEST_PATH}",
                endpoints::CDN_URL.trim_end_matches('/')
            ),
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            environment: if production { "production" } else { "dev" }.to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            keys: if production {
                PRODUCTION_KEYS
            } else {
                DEV_KEYS
            }
            .iter()
            .map(|k| k.to_string())
            .collect(),
            exe,
            dist_kind: endpoints::DIST_KIND.to_string(),
            version_line: this_build_version_line,
            move_aside: cfg!(windows),
            fail_swap: false,
        })
    }
}

/// How an upgrade ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Already the newest version.
    Current {
        version: String,
    },
    /// This ldx is newer than the newest release (nothing is downgraded).
    Ahead {
        here: String,
        newest: String,
    },
    /// The newest release has no file for Mac: it can come out before its Mac build is ready. A version between this one
    /// and the newest may have one; the list names only the newest.
    NotForMacYet {
        here: String,
        newest: String,
    },
    Upgraded {
        from: String,
        to: String,
    },
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    environment: String,
    files: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize)]
struct Entry {
    os: String,
    arch: String,
    #[serde(default)]
    target: String,
    url: String,
    sha256: String,
    size: u64,
}

/// Runs an upgrade with `opts`, reporting its steps to `out`.
pub async fn upgrade(opts: &Options, out: &dyn Out) -> Result<Outcome> {
    refuse_unless_release(&opts.dist_kind)?;
    if opts.keys.is_empty() {
        bail!(
            "this ldx can't upgrade itself (it has no key to check a release with); download the new version from \
             the Ludix website"
        );
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .build()
        .context("initialise HTTP client")?;

    out.step(STEPS[0]);
    let manifest_bytes = get(&client, &opts.manifest_url, MAX_MANIFEST)
        .await
        .context("could not read the list of ldx releases")?
        .ok_or_else(|| anyhow!("there is no list of ldx releases at {}", opts.manifest_url))?;
    let sig_url = format!("{}{SIGNATURE_SUFFIX}", opts.manifest_url);
    let sig = get(&client, &sig_url, MAX_SIGNATURE)
        .await
        .context("could not read the signature of the list of ldx releases")?
        .ok_or_else(|| anyhow!("the list of ldx releases is not signed; not upgrading"))?;
    let signed_version = verify(&opts.keys, &manifest_bytes, &sig)?;
    // Only now, with the signature checked, is anything in the list read.
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .context("the list of ldx releases can't be read")?;
    if manifest.version != signed_version {
        bail!(
            "the list of ldx releases names {} but its signature is for {signed_version}; not upgrading",
            manifest.version
        );
    }
    if manifest.environment != opts.environment {
        bail!(
            "the list of ldx releases is for the {} environment, this ldx for {}; not upgrading",
            manifest.environment,
            opts.environment
        );
    }
    let newest = parse_version(&manifest.version)?;
    let here = parse_version(&opts.current_version)?;
    if newest == here {
        out.done(Some(&format!(
            "{} is the newest version",
            opts.current_version
        )));
        return Ok(Outcome::Current {
            version: opts.current_version.clone(),
        });
    }
    if newest < here {
        out.done(Some(&format!(
            "{} is newer than the newest release",
            opts.current_version
        )));
        return Ok(Outcome::Ahead {
            here: opts.current_version.clone(),
            newest: manifest.version,
        });
    }
    let entry = (manifest.files.iter()).find(|e| e.os == opts.os && e.arch == opts.arch);
    let Some(entry) = entry.cloned() else {
        if opts.os == "macos" {
            out.done(Some(&format!(
                "{} isn't available for Mac yet",
                manifest.version
            )));
            return Ok(Outcome::NotForMacYet {
                here: opts.current_version.clone(),
                newest: manifest.version,
            });
        }
        bail!(
            "ldx {} has no download for this computer ({} {}); see the Ludix website for what is supported",
            manifest.version,
            opts.os,
            opts.arch
        );
    };
    same_host(&opts.manifest_url, &entry.url)?;
    out.done(Some(&format!(
        "{} → {}",
        opts.current_version, manifest.version
    )));

    // Before downloading: can the new file go next to this one?
    let dir = opts
        .exe
        .parent()
        .ok_or_else(|| anyhow!("cannot tell which folder {} is in", opts.exe.display()))?
        .to_path_buf();
    check_writable(&dir)?;

    out.step(STEPS[1]);
    out.totals(&size(entry.size));
    if entry.size > MAX_ARCHIVE {
        bail!(
            "the download is larger than ldx can be ({} bytes); not upgrading",
            entry.size
        );
    }
    let archive = get(&client, &entry.url, entry.size as usize + 1)
        .await
        .context("could not download the new ldx")?
        .ok_or_else(|| anyhow!("the new ldx is missing from {}", entry.url))?;
    if archive.len() as u64 != entry.size {
        bail!(
            "the download is {} bytes, the release list says {}; it was damaged on the way, not upgrading",
            archive.len(),
            entry.size
        );
    }
    let sha = hex::encode(Sha256::digest(&archive));
    if !sha.eq_ignore_ascii_case(entry.sha256.trim()) {
        bail!("the download doesn't match the release list's checksum; it was damaged on the way, not upgrading");
    }
    let binary = extract(&archive, &entry)?;
    out.done(Some(&size(entry.size)));

    out.step(STEPS[2]);
    let new_file = dir.join(format!(
        ".ldx-new-{}{}",
        std::process::id(),
        exe_suffix(&opts.exe)
    ));
    let installed = (|| -> Result<()> {
        write_executable(&new_file, &binary, &opts.exe)?;
        check_version(
            &new_file,
            &(opts.version_line)(base_version(&manifest.version)),
        )?;
        swap(&new_file, &opts.exe, opts.move_aside, opts.fail_swap)
    })();
    if let Err(e) = installed {
        let _ = std::fs::remove_file(&new_file);
        return Err(e);
    }
    out.done(Some(&format!("ldx {}", manifest.version)));
    Ok(Outcome::Upgraded {
        from: opts.current_version.clone(),
        to: manifest.version,
    })
}

fn refuse_unless_release(kind: &str) -> Result<()> {
    match kind {
        "release" => Ok(()),
        "commit" => bail!(
            "this ldx is a per-commit build (ldx/commit/<sha>), kept on purpose at one version by whatever installed \
             it (a build service or CI); it doesn't replace itself. Install a release of ldx to use upgrade"
        ),
        _ => bail!(
            "this ldx was built from source, not installed from a release; update it the way you built it, or \
             install a release of ldx to use upgrade"
        ),
    }
}

/// Body of `url`, at most `max` bytes; `None` on 404.
async fn get(client: &reqwest::Client, url: &str, max: usize) -> Result<Option<Vec<u8>>> {
    let mut resp = client.get(url).send().await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        bail!("HTTP {} from {url}", resp.status().as_u16());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > max {
            bail!("{url} is larger than expected");
        }
    }
    Ok(Some(body))
}

/// Checks `sig` (a minisign signature box) over `data` with any of `keys`; the version its trusted comment names.
/// The comment is `ldx <version> ...` (`examples/upgrade_key.rs sign` writes it).
pub fn verify(keys: &[String], data: &[u8], sig: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(sig)
        .map_err(|_| anyhow!("the release list's signature can't be read"))?;
    let sig = minisign_verify::Signature::decode(text)
        .map_err(|_| anyhow!("the release list's signature can't be read"))?;
    let ok = keys.iter().any(|k| {
        minisign_verify::PublicKey::from_base64(k)
            .is_ok_and(|pk| pk.verify(data, &sig, false).is_ok())
    });
    if !ok {
        bail!(
            "the release list's signature doesn't match this ldx's keys; not upgrading (if a release just went out, \
             try again in a few minutes)"
        );
    }
    let mut words = sig.trusted_comment().split_whitespace();
    match (words.next(), words.next()) {
        (Some("ldx"), Some(v)) => Ok(v.to_string()),
        _ => bail!("the release list's signature doesn't name an ldx version; not upgrading"),
    }
}

/// A dev build of an untagged commit is published as `<version>-<commit>` but built as `<version>` (the suffix is only
/// in the folder name): versions compare by the release number alone, as `scripts/ldx-publish.sh` does, and the new
/// binary prints the release number.
fn base_version(v: &str) -> &str {
    v.trim().split('-').next().unwrap_or_default()
}

fn parse_version(v: &str) -> Result<semver::Version> {
    semver::Version::parse(base_version(v)).with_context(|| format!("{v:?} is not a version"))
}

/// The archive must come from where the list came from.
fn same_host(manifest: &str, file: &str) -> Result<()> {
    let (m, f) = (url::Url::parse(manifest)?, url::Url::parse(file)?);
    if m.scheme() != f.scheme()
        || m.host_str() != f.host_str()
        || m.port_or_known_default() != f.port_or_known_default()
    {
        bail!("the release list points somewhere else for the download ({file}); not upgrading");
    }
    Ok(())
}

fn exe_suffix(exe: &Path) -> &'static str {
    if exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        ".exe"
    } else {
        ""
    }
}

/// Whether a new file can be created in `dir`; a clear message if not.
fn check_writable(dir: &Path) -> Result<()> {
    let probe = dir.join(format!(".ldx-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => bail!(
            "ldx can't write to {} (permission denied), so it can't replace itself there. Run the upgrade as a user \
             who may change that folder (for example from an administrator terminal, or with sudo), or download the \
             new version from the Ludix website",
            dir.display()
        ),
        Err(e) => Err(e).with_context(|| format!("cannot write to {}", dir.display())),
    }
}

/// The ldx binary inside a release archive (`ldx.exe` in a .zip, `ldx` in a .tar.gz, at the top), nothing else.
fn extract(archive: &[u8], entry: &Entry) -> Result<Vec<u8>> {
    let zip = entry.url.ends_with(".zip");
    let name = if entry.os == "windows" {
        "ldx.exe"
    } else {
        "ldx"
    };
    let found = if zip {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(archive))
            .context("the download is not a valid zip file")?;
        let mut file = z
            .by_name(name)
            .map_err(|_| anyhow!("the download has no {name} in it ({})", entry.target))?;
        let mut out = Vec::new();
        file.read_to_end(&mut out)?;
        out
    } else {
        let gz = flate2::read::GzDecoder::new(archive);
        let mut tar = tar::Archive::new(gz);
        let mut found = None;
        for e in tar
            .entries()
            .context("the download is not a valid archive")?
        {
            let mut e = e.context("the download is not a valid archive")?;
            let path = e.path()?.into_owned();
            let top = path.components().count() == 1
                || path
                    .strip_prefix("./")
                    .is_ok_and(|p| p.components().count() == 1);
            if top
                && path.file_name().is_some_and(|n| n == name)
                && e.header().entry_type().is_file()
            {
                let mut out = Vec::new();
                e.read_to_end(&mut out)?;
                found = Some(out);
                break;
            }
        }
        found.ok_or_else(|| anyhow!("the download has no {name} in it ({})", entry.target))?
    };
    if found.is_empty() {
        bail!("the {name} in the download is empty");
    }
    Ok(found)
}

/// Writes `data` to `path` as a new file, executable like `like` (its mode on Unix).
fn write_executable(path: &Path, data: &[u8], like: &Path) -> Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(like)
            .map(|m| m.permissions().mode() & 0o7777)
            .unwrap_or(0o755)
            | 0o100;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = like;
    Ok(())
}

/// Runs `file --version`; it must print `want`.
fn check_version(file: &Path, want: &str) -> Result<()> {
    let out = std::process::Command::new(file)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| "the new ldx doesn't start on this computer; not upgrading".to_string())?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || said != want {
        bail!("the new ldx says {said:?} instead of {want:?}; not upgrading");
    }
    Ok(())
}

/// The name this ldx is moved to while a new one takes its place (Windows).
fn aside_name(exe: &Path) -> PathBuf {
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ldx".into());
    exe.with_file_name(format!(
        "{stem}.old-{}{}",
        std::process::id(),
        exe_suffix(exe)
    ))
}

/// Puts `new` in `exe`'s place.
fn swap(new: &Path, exe: &Path, move_aside: bool, fail: bool) -> Result<()> {
    if move_aside {
        // A running exe can be renamed but not overwritten or deleted: move it aside, then move the new one in.
        let aside = aside_name(exe);
        std::fs::rename(exe, &aside)
            .with_context(|| format!("cannot move {} aside", exe.display()))?;
        let moved = if fail {
            Err(std::io::Error::other("simulated failure"))
        } else {
            std::fs::rename(new, exe)
        };
        if let Err(e) = moved {
            std::fs::rename(&aside, exe).with_context(|| {
                format!(
                    "the upgrade failed ({e}) and the old ldx could not be put back: it is at {}; rename it to {}",
                    aside.display(),
                    exe.display()
                )
            })?;
            return Err(anyhow!(e).context(format!(
                "cannot put the new ldx at {}; the old one is back",
                exe.display()
            )));
        }
        // The old file is still running (this process); a later run deletes it.
        Ok(())
    } else {
        if fail {
            bail!(
                "cannot put the new ldx at {}: simulated failure; the old one is unchanged",
                exe.display()
            );
        }
        // One rename: the path always holds a whole ldx, the old or the new.
        std::fs::rename(new, exe)
            .with_context(|| format!("cannot put the new ldx at {}", exe.display()))
    }
}

/// Deletes the copies an earlier upgrade moved aside next to `exe` (`<name>.old-<pid>.exe`). Best effort; Windows
/// only leaves them. A copy still running (another ldx) can't be deleted yet and stays for a later run.
pub fn clean_old_copies(exe: &Path) {
    let (Some(dir), Some(stem)) = (
        exe.parent(),
        exe.file_stem().map(|s| s.to_string_lossy().into_owned()),
    ) else {
        return;
    };
    // Only a Windows exe is moved aside; nothing else is cleaned.
    let suffix = exe_suffix(exe);
    if suffix.is_empty() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if is_old_copy(&name, &stem, suffix) && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Whether `name` is exactly a name [`aside_name`] gives: `<stem>.old-<digits><suffix>` (the suffix `.exe` in any
/// case). Runs on every start, so nothing else in the folder ever matches.
pub fn is_old_copy(name: &str, stem: &str, suffix: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(stem)
        .and_then(|r| r.strip_prefix(".old-"))
    else {
        return false;
    };
    let digits = match rest.len().checked_sub(suffix.len()) {
        Some(n) if rest.is_char_boundary(n) && rest[n..].eq_ignore_ascii_case(suffix) => &rest[..n],
        _ => return false,
    };
    !digits.is_empty() && digits.len() <= 10 && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    /// A release build can upgrade itself: both environments have keys, each a valid minisign public key, and no key
    /// is shared between them (a dev key must never sign for production).
    #[test]
    fn release_builds_have_keys() {
        assert!(!PRODUCTION_KEYS.is_empty() && !DEV_KEYS.is_empty());
        for k in PRODUCTION_KEYS.iter().chain(DEV_KEYS) {
            assert!(minisign_verify::PublicKey::from_base64(k).is_ok(), "{k}");
        }
        assert!(PRODUCTION_KEYS.iter().all(|k| !DEV_KEYS.contains(k)));
        assert!(
            DEV_KEYS.len() == 1 && PRODUCTION_KEYS.len() == 2,
            "primary and backup; one dev key"
        );
    }

    use super::*;

    #[test]
    fn only_exact_old_copy_names_are_cleaned() {
        for yes in [
            "ldx.old-1234.exe",
            "ldx.old-1.EXE",
            "ldx.old-4294967295.exe",
        ] {
            assert!(is_old_copy(yes, "ldx", ".exe"), "{yes}");
        }
        for no in [
            "ldx.exe",
            "ldx.old-.exe",
            "ldx.old-12a.exe",
            "ldx.old-12.exe.bak",
            "ldx.old-12.txt",
            "ldx.old-12",
            "ldx.old-12345678901.exe",
            "ldx.old-backup.exe",
            "my-ldx.old-12.exe",
            "ldx.old-12 .exe",
            "ldx.old-12/x.exe",
        ] {
            assert!(!is_old_copy(no, "ldx", ".exe"), "{no}");
        }
        assert!(is_old_copy("ldx.old-77", "ldx", ""));
        assert!(!is_old_copy("ldx.old-77.exe", "ldx", ""));
    }

    #[test]
    fn only_release_builds_upgrade() {
        assert!(refuse_unless_release("release").is_ok());
        let commit = refuse_unless_release("commit").unwrap_err().to_string();
        assert!(commit.contains("per-commit build"), "{commit}");
        let source = refuse_unless_release("source").unwrap_err().to_string();
        assert!(source.contains("built from source"), "{source}");
    }

    #[test]
    fn the_download_comes_from_the_lists_host() {
        assert!(same_host(
            "https://cdn.ludix.gg/ldx/latest.json",
            "https://cdn.ludix.gg/ldx/0.8.0/ldx.zip"
        )
        .is_ok());
        assert!(same_host(
            "https://cdn.ludix.gg/ldx/latest.json",
            "https://evil.example/ldx.zip"
        )
        .is_err());
        assert!(same_host(
            "https://cdn.ludix.gg/ldx/latest.json",
            "http://cdn.ludix.gg/ldx.zip"
        )
        .is_err());
        assert!(same_host(
            "http://127.0.0.1:9/ldx/latest.json",
            "http://127.0.0.1:10/ldx.zip"
        )
        .is_err());
    }

    #[test]
    fn versions_compare_as_versions() {
        assert!(parse_version("0.10.0").unwrap() > parse_version("0.9.9").unwrap());
        assert_eq!(
            parse_version("0.8.0").unwrap(),
            parse_version("0.8.0-abc1234").unwrap()
        );
        assert_eq!(base_version("0.8.0-abc1234"), "0.8.0");
        assert!(parse_version("nope").is_err());
    }

    #[test]
    fn the_aside_name_keeps_the_folder() {
        let a = aside_name(Path::new("/x/ldx.exe"));
        assert_eq!(a.parent(), Some(Path::new("/x")));
        let n = a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(n.starts_with("ldx.old-") && n.ends_with(".exe"), "{n}");
    }
}
