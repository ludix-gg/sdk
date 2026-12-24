//! `ldx launcher build`: checks → stage → the core's config check → frontend → `tauri build` → `--out`.
//!
//! Template project (has `template.json`): the build config is checked against the template, the template is
//! staged in `<DIR>/.ludix-build/stage/<template id>`, and the build runs there. Plain project: its own
//! `src-tauri/launcher.config.json` is checked and the build runs in place, with overrides that need no template.
//!
//! Cargo builds into `$CARGO_TARGET_DIR`, else the target dir cargo reports for the project (a shared one from
//! `.cargo/config.toml`), so a repeat build only recompiles the app crate. Never `cargo clean` a shared dir.

use super::info::{rfc3339, sdk_info, BuildInfo, LauncherInfo};
#[cfg(test)]
use super::interrupt::cleanup_interrupted;
use super::interrupt::StageInUse;
use super::lock::lock_cache;
use super::overrides::{file_name, identifier, plain_overrides, write_overrides};
use super::sign::{public_key_of, read_tauri_key_file, same_public_key, sign_file};
use super::stage::{remove_stage, stage, StageOptions, OVERRIDES_FILE};
use super::{tools, BuildError};
use ludix_spec::baked::BakedConfig;
use ludix_spec::template::{resolve, sdk_in_range, Issue, SdkRangeError, Source};
use minisign::SecretKey;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::{Instant, SystemTime};

/// The Windows target a Linux host cross-compiles to (with `cargo-xwin`).
pub const WINDOWS_TARGET: &str = "x86_64-pc-windows-msvc";
/// Where a build keeps its stage (and, by default, its output), inside the project.
pub const CACHE_DIR: &str = ".ludix-build";

static SEMVER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$")
        .unwrap()
});

/// The `ldx launcher build` arguments.
#[derive(Debug, Clone, Default)]
pub struct BuildArgs {
    /// The launcher project (a template folder, or a plain SDK launcher).
    pub dir: PathBuf,
    /// The build config `{template, values, system}` (template projects only).
    pub config: Option<PathBuf>,
    /// Where the installer and `build.json` go (default `<DIR>/.ludix-build/out`).
    pub out: Option<PathBuf>,
    /// The launcher version (default: `version` in the project's `tauri.conf.json`).
    pub version: Option<String>,
    /// A minisign secret key file: sign the installer for the updater.
    pub updater_key: Option<PathBuf>,
    /// The Rust target (Linux always builds `x86_64-pc-windows-msvc` through cargo-xwin).
    pub target: Option<String>,
    /// Keep the stage after the build (for debugging).
    pub keep_stage: bool,
    /// Stop after the stage and the config check, leaving the stage here.
    pub stage_only: Option<PathBuf>,
}

/// What a build produced.
#[derive(Debug, Clone)]
pub enum Built {
    /// The installer (and `build.json`) in this folder.
    Installer(PathBuf),
    /// `--stage-only`: the stage, ready for a frontend build.
    Staged(PathBuf),
}

fn invalid(source: Source, path: &str, message: impl Into<String>) -> BuildError {
    BuildError::Invalid(vec![Issue::new(source, path, message)])
}

fn read_json(path: &Path) -> Result<Value, BuildError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| BuildError::failed(format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_str(&text)
        .map_err(|e| BuildError::failed(format!("{} is not JSON: {e}", path.display())))
}

/// The target dir cargo reports for the project's `src-tauri` (its `.cargo/config.toml` included).
pub fn cargo_target_dir(project: &Path) -> Result<PathBuf, BuildError> {
    let out = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(project.join("src-tauri").join("Cargo.toml"))
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .map_err(|e| BuildError::failed(format!("cannot run cargo: {e}")))?;
    if !out.status.success() {
        return Err(BuildError::failed(format!(
            "cargo metadata failed for {}: {}",
            project.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let meta: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| BuildError::failed(format!("cargo metadata output is not JSON: {e}")))?;
    meta["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| BuildError::failed("cargo metadata has no target_directory"))
}

/// `$CARGO_TARGET_DIR` when set, else [`cargo_target_dir`]: asked, never assumed.
pub fn target_dir(project: &Path) -> Result<PathBuf, BuildError> {
    match std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
        Some(t) => Ok(PathBuf::from(t)),
        None => cargo_target_dir(project),
    }
}

/// The updater public key: `configured` (`system.updaterPubkey`), else the key's `.pub` file; checked against each
/// other. `source` is the file `system` lives in.
fn updater_pubkey(
    configured: Option<&str>,
    key: Option<&Path>,
    source: Source,
) -> Result<Option<String>, BuildError> {
    let configured = configured.map(str::trim).filter(|c| !c.is_empty());
    let Some(key) = key else {
        return Ok(configured.map(str::to_string));
    };
    let mut pub_name = key.file_name().unwrap_or_default().to_os_string();
    pub_name.push(".pub");
    let pub_path = key.with_file_name(&pub_name);
    let pub_name = pub_name.to_string_lossy().into_owned();
    let from_file = std::fs::read_to_string(&pub_path)
        .ok()
        .map(|s| s.trim().to_string());
    match (configured, from_file) {
        (Some(c), Some(f)) if c != f => Err(invalid(
            source,
            "/system/updaterPubkey",
            format!("does not match the --updater-key's public key ({pub_name})"),
        )),
        (Some(c), _) => Ok(Some(c.to_string())),
        (None, Some(f)) if !f.is_empty() => Ok(Some(f)),
        _ => Err(invalid(
            source,
            "/system/updaterPubkey",
            format!("required with --updater-key (or put {pub_name} next to the key)"),
        )),
    }
}

/// The `--updater-key`, decrypted (exit 4 on a wrong password), and checked against `pubkey`: a launcher built
/// with one key and signed with another could never install an update.
fn updater_signer(
    key: Option<&Path>,
    pubkey: Option<&str>,
    source: Source,
) -> Result<Option<SecretKey>, BuildError> {
    let Some(key) = key else { return Ok(None) };
    let sk = read_tauri_key_file(key)?;
    let pk = public_key_of(&sk)?;
    if !pubkey.is_some_and(|p| same_public_key(&pk, p)) {
        return Err(invalid(
            source,
            "/system/updaterPubkey",
            "does not match the --updater-key",
        ));
    }
    Ok(Some(sk))
}

/// The core's own start-up check of a baked config (in process: the same `BakedConfig` parse the launcher runs).
/// For a template build, the baked `launchOptions` (and `values`, `system`) point back into the build config.
fn core_check(text: &str, template: bool) -> Vec<Issue> {
    let Err(issues) = BakedConfig::check(text) else {
        return Vec::new();
    };
    issues
        .into_iter()
        .map(|i| {
            // One line per problem: regex errors span several lines.
            let message = i.message.split_whitespace().collect::<Vec<_>>().join(" ");
            let p = i.path;
            if template && (p == "/launchOptions" || p.starts_with("/launchOptions/")) {
                Issue::new(Source::Config, format!("/values{p}"), message)
            } else if template && (p.starts_with("/values/") || p.starts_with("/system/")) {
                Issue::new(Source::Config, p, message)
            } else {
                Issue::new(Source::LauncherConfig, p, message)
            }
        })
        .collect()
}

/// The arch Tauri puts in an NSIS installer's name for a Windows `target`, or `None` for one it does not build.
fn nsis_arch(target: &str) -> Option<&'static str> {
    if !target.contains("windows") {
        return None;
    }
    match target.split('-').next()? {
        "x86_64" => Some("x64"),
        "i686" => Some("x86"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}

/// `p` resolved through its nearest existing ancestor (symlinks, `..`, case on Windows), with the rest appended.
fn resolved_path(p: &Path) -> PathBuf {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut rest = Vec::new();
    let mut base = p.as_path();
    loop {
        if let Ok(c) = std::fs::canonicalize(base) {
            return rest
                .iter()
                .rev()
                .fold(c, |acc: PathBuf, part| acc.join(part));
        }
        match (base.parent(), base.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                base = parent;
            }
            _ => return p,
        }
    }
}

/// Whether one of `a` and `b` is the other or inside it.
fn overlaps(a: &Path, b: &Path) -> bool {
    let (a, b) = (resolved_path(a), resolved_path(b));
    a.starts_with(&b) || b.starts_with(&a)
}

fn check_version(v: &str) -> Result<(), BuildError> {
    if SEMVER.is_match(v) {
        Ok(())
    } else {
        Err(invalid(
            Source::Args,
            "--version",
            format!("{v:?} is not a semver version"),
        ))
    }
}

/// The live view's title of a step of `build.json`'s durations.
fn step_title(step: &str) -> &str {
    match step {
        "stage" => "Stage template",
        "configCheck" => "Check config",
        "frontend" => "Build frontend",
        "tauri" => "Build launcher",
        "sign" => "Sign installer",
        other => other,
    }
}

/// Times one step into `durations`.
fn timed<T>(
    durations: &mut BTreeMap<&'static str, f64>,
    step: &'static str,
    f: impl FnOnce() -> Result<T, BuildError>,
) -> Result<T, BuildError> {
    crate::ui::step(step_title(step));
    let t = Instant::now();
    let r = f();
    durations.insert(step, (t.elapsed().as_secs_f64() * 100.0).round() / 100.0);
    r
}

/// Runs a pnpm step in `cwd`. Plain mode passes the output through (the build service keeps the whole log); the live
/// view captures it, shows its last lines under the step and, if the step fails, the failure's report keeps them.
fn run_pnpm(
    pnpm: &Path,
    step: &str,
    args: &[String],
    cwd: &Path,
    target: &Path,
) -> Result<(), BuildError> {
    let mut all = vec!["--config.verify-deps-before-run=false".to_string()];
    all.extend(args.iter().cloned());
    let live = crate::ui::is_live();
    let line = format!("ldx: {step}: pnpm {}", all.join(" "));
    if live {
        crate::ui::item(&line);
    } else {
        eprintln!("{line}");
    }
    let mut cmd = Command::new(pnpm);
    cmd.args(&all)
        .current_dir(cwd)
        // Pinned: the stage lives outside the project, where cargo would not find its .cargo/config.toml.
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        // ldx signs the installer itself; an inherited Tauri signing key must not reach the build.
        .env_remove("TAURI_SIGNING_PRIVATE_KEY")
        .env_remove("TAURI_SIGNING_PRIVATE_KEY_PASSWORD");
    let status = (if live {
        run_captured(&mut cmd)
    } else {
        cmd.status()
    })
    .map_err(|e| BuildError::failed(format!("{step} build failed: {e}")))?;
    if !status.success() {
        let code = status
            .code()
            .map_or("signal".to_string(), |c| c.to_string());
        return Err(BuildError::failed(format!(
            "{step} build failed (exit {code})"
        )));
    }
    Ok(())
}

/// Runs `cmd` with its stdout and stderr read line by line into the live view.
fn run_captured(cmd: &mut Command) -> std::io::Result<std::process::ExitStatus> {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    fn pump(r: impl Read + Send + 'static) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut r = BufReader::new(r);
            let mut buf = Vec::new();
            while r.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                crate::ui::item(&String::from_utf8_lossy(&buf));
                buf.clear();
            }
        })
    }
    let out = child.stdout.take().map(pump);
    let err = child.stderr.take().map(pump);
    let status = child.wait();
    for t in [out, err].into_iter().flatten() {
        let _ = t.join();
    }
    status
}

/// The frontend script: `ludix:build` when the project has one (e.g. building a workspace package first), else
/// `build`.
fn frontend_script(project: &Path) -> String {
    let pkg = read_json(&project.join("package.json")).unwrap_or(Value::Null);
    if pkg["scripts"].get("ludix:build").is_some() {
        "ludix:build".into()
    } else {
        "build".into()
    }
}

/// `tauri build` arguments: NSIS only, the overrides, the target (cargo-xwin on Linux), `--locked` for cargo.
fn tauri_args(overrides: &Path, target: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = ["exec", "tauri", "build", "--bundles", "nsis", "--config"]
        .map(String::from)
        .to_vec();
    a.push(overrides.to_string_lossy().into_owned());
    if cfg!(target_os = "linux") {
        a.extend([
            "--runner".into(),
            "cargo-xwin".into(),
            "--target".into(),
            target.unwrap_or(WINDOWS_TARGET).into(),
        ]);
    } else if let Some(t) = target {
        a.extend(["--target".into(), t.into()]);
    }
    a.extend(["--".into(), "--locked".into()]);
    a
}

/// Where tauri leaves the NSIS installer.
fn nsis_dir(target_dir: &Path, target: Option<&str>) -> PathBuf {
    let triple = if cfg!(target_os = "linux") {
        Some(target.unwrap_or(WINDOWS_TARGET))
    } else {
        target
    };
    let mut d = target_dir.to_path_buf();
    if let Some(t) = triple {
        d.push(t);
    }
    d.join("release").join("bundle").join("nsis")
}

/// What differs between a template and a plain project once the checks passed.
struct Plan {
    template: Value,
    config_sha256: String,
    product: String,
    /// The output installer is `<file>_<version>_<arch>-setup.exe`: ASCII for makensis (see [`file_name`]).
    file: String,
    version: String,
    identifier: String,
    /// The updater key, when the installer is to be signed.
    signer: Option<SecretKey>,
}

fn sha256_file(p: &Path) -> Result<String, BuildError> {
    let bytes = std::fs::read(p)
        .map_err(|e| BuildError::failed(format!("cannot read {}: {e}", p.display())))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn warn_without_pubkey(pubkey: &Option<String>) {
    if pubkey.is_none() {
        crate::ui::warn(
            "ldx: warning: no updater public key (no --updater-key and no system.updaterPubkey): this launcher \
             cannot verify, so will never install, a self-update",
        );
    }
}

/// Run a build.
pub fn build(args: &BuildArgs) -> Result<Built, BuildError> {
    let started = SystemTime::now();
    crate::ui::step("Check project");
    let tools = tools::check(&tools::required(args.stage_only.is_some()))?;
    let dir = std::path::absolute(&args.dir)
        .map_err(|e| BuildError::failed(format!("{}: {e}", args.dir.display())))?;
    if !dir.join("src-tauri").join("tauri.conf.json").is_file() {
        return Err(BuildError::failed(format!(
            "{} is not a launcher project (no src-tauri/tauri.conf.json)",
            dir.display()
        )));
    }
    let key = args.updater_key.as_deref();
    if let Some(k) = key.filter(|k| !k.is_file()) {
        return Err(invalid(
            Source::Args,
            "--updater-key",
            format!("{} not found", k.display()),
        ));
    }
    if let Some(t) = args.target.as_deref().filter(|t| nsis_arch(t).is_none()) {
        return Err(invalid(
            Source::Args,
            "--target",
            format!("{t:?} is not an x86_64, i686 or aarch64 Windows target"),
        ));
    }
    let template_project = dir.join("template.json").is_file();
    if template_project && args.config.is_none() {
        return Err(invalid(
            Source::Args,
            "--config",
            "a template project needs a build config (--config)",
        ));
    }
    if !template_project && args.config.is_some() {
        return Err(invalid(
            Source::Args,
            "--config",
            "only a template project takes a build config",
        ));
    }
    if !template_project && args.stage_only.is_some() {
        return Err(invalid(
            Source::Args,
            "--stage-only",
            "only a template project is staged",
        ));
    }
    if args.stage_only.is_none() && !dir.join("node_modules").is_dir() {
        return Err(BuildError::failed(format!(
            "{} not found: run `pnpm install` in the project first",
            dir.join("node_modules").display()
        )));
    }
    let tauri_conf = read_json(&dir.join("src-tauri").join("tauri.conf.json"))?;
    let version = args
        .version
        .clone()
        .unwrap_or_else(|| tauri_conf["version"].as_str().unwrap_or("").to_string());
    let mut durations = BTreeMap::new();

    if template_project {
        build_template(args, &tools, &dir, version, key, started, durations)
    } else {
        check_version(&version)?;
        let baked_path = dir.join("src-tauri").join("launcher.config.json");
        let text = std::fs::read_to_string(&baked_path).map_err(|e| {
            invalid(
                Source::LauncherConfig,
                "",
                format!("launcher.config.json cannot be read: {e}"),
            )
        })?;
        let issues = timed(&mut durations, "configCheck", || {
            Ok(core_check(&text, false))
        })?;
        if !issues.is_empty() {
            return Err(BuildError::Invalid(issues));
        }
        let baked: Value = serde_json::from_str(&text).expect("checked above");
        let configured = baked["system"]["updaterPubkey"].as_str();
        let pubkey = updater_pubkey(configured, key, Source::LauncherConfig)?;
        warn_without_pubkey(&pubkey);
        let signer = updater_signer(key, pubkey.as_deref(), Source::LauncherConfig)?;
        let cache = dir.join(CACHE_DIR);
        let _lock = lock_cache(&cache)?;
        let overrides =
            plain_overrides(&baked["system"], &tauri_conf, &version, pubkey.as_deref())?;
        let overrides_path = cache.join(OVERRIDES_FILE);
        write_overrides(&overrides_path, overrides, &tauri_conf, &baked["system"])
            .map_err(|e| BuildError::failed(format!("{}: {e}", overrides_path.display())))?;
        let plan = Plan {
            template: Value::Null,
            config_sha256: sha256_file(&baked_path)?,
            product: tauri_conf["productName"].as_str().unwrap_or("").to_string(),
            // a plain project names its own exe; its installer keeps the product name
            file: tauri_conf["productName"].as_str().unwrap_or("").to_string(),
            identifier: tauri_conf["identifier"].as_str().unwrap_or("").to_string(),
            version,
            signer,
        };
        finish(
            args,
            &tools,
            &dir,
            &dir,
            &overrides_path,
            plan,
            started,
            durations,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn build_template(
    args: &BuildArgs,
    tools: &tools::Tools,
    dir: &Path,
    version: String,
    key: Option<&Path>,
    started: SystemTime,
    mut durations: BTreeMap<&'static str, f64>,
) -> Result<Built, BuildError> {
    let config = args.config.as_deref().expect("checked by build()");
    let resolved = resolve(dir, config).map_err(BuildError::Invalid)?;
    match sdk_in_range(&resolved.template, ludix_spec::SDK_VERSION) {
        Ok(()) => {}
        Err(e @ SdkRangeError::OutOfRange { .. }) => {
            return Err(BuildError::SdkOutOfRange(e.to_string()))
        }
        Err(SdkRangeError::Invalid) => {
            return Err(invalid(
                Source::Template,
                "/sdk",
                "sdk is not a valid semver range",
            ))
        }
    }
    check_version(&version)?;
    let pubkey = updater_pubkey(
        resolved.system["updaterPubkey"].as_str(),
        key,
        Source::Config,
    )?;
    warn_without_pubkey(&pubkey);
    let signer = updater_signer(key, pubkey.as_deref(), Source::Config)?;
    let project = resolved.system["launcher"]["project"]
        .as_str()
        .unwrap_or("");
    let ident = identifier(project)
        .map_err(|e| invalid(Source::Config, "/system/launcher/project", e.to_string()))?;

    let template_id = resolved.template["id"]
        .as_str()
        .unwrap_or("template")
        .to_string();
    let stage_dir = match &args.stage_only {
        Some(d) => {
            let d = std::path::absolute(d)
                .map_err(|e| BuildError::failed(format!("{}: {e}", d.display())))?;
            let config_dir = config.parent().unwrap_or(Path::new("."));
            if overlaps(&d, dir) || overlaps(&d, config_dir) {
                return Err(invalid(
                    Source::Args,
                    "--stage-only",
                    "must be a folder outside the project and the build config's folder",
                ));
            }
            d
        }
        None => dir.join(CACHE_DIR).join("stage").join(&template_id),
    };
    if let Some(parent) = stage_dir.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| BuildError::failed(format!("{}: {e}", parent.display())))?;
    }
    // One build per cache: the project's .ludix-build, or the folder --stage-only stages into.
    let cache = match &args.stage_only {
        Some(_) => stage_dir
            .parent()
            .map_or_else(|| stage_dir.clone(), Path::to_path_buf),
        None => dir.join(CACHE_DIR),
    };
    let _lock = lock_cache(&cache)?;
    let opts = StageOptions {
        version: version.clone(),
        updater_pubkey: pubkey.clone(),
        sign: key.is_some(),
    };
    let plan = Plan {
        template: json!({ "id": resolved.template["id"], "version": resolved.template["version"] }),
        config_sha256: sha256_file(config)?,
        product: resolved.product_name.clone(),
        file: file_name(&resolved.product_name, project)?,
        version,
        identifier: ident,
        signer,
    };

    // An interrupt removes the stage, as the end of the build would (not one the user asked to keep).
    let _stage_in_use =
        (!args.keep_stage && args.stage_only.is_none()).then(|| StageInUse::new(&stage_dir));
    let result = (|| {
        timed(&mut durations, "stage", || {
            stage(&resolved, dir, &stage_dir, &opts)
        })?;
        let baked_path = stage_dir.join("src-tauri").join("launcher.config.json");
        let issues = timed(&mut durations, "configCheck", || {
            let text = std::fs::read_to_string(&baked_path).map_err(|e| {
                BuildError::failed(format!(
                    "generate.mjs wrote no {}: {e}",
                    baked_path.display()
                ))
            })?;
            Ok(core_check(&text, true))
        })?;
        if !issues.is_empty() {
            return Err(BuildError::Invalid(issues));
        }
        if args.stage_only.is_some() {
            return Ok(Built::Staged(stage_dir.clone()));
        }
        let overrides_path = stage_dir.join("src-tauri").join(OVERRIDES_FILE);
        finish(
            args,
            tools,
            dir,
            &stage_dir,
            &overrides_path,
            plan,
            started,
            std::mem::take(&mut durations),
        )
    })();
    if !args.keep_stage && args.stage_only.is_none() {
        if let Err(e) = remove_stage(&stage_dir) {
            crate::ui::warn(&format!(
                "ldx: warning: cannot remove the stage {}: {e}",
                stage_dir.display()
            ));
        }
    }
    result
}

/// Frontend, Tauri, the installer to `--out`, `build.json`.
#[allow(clippy::too_many_arguments)]
fn finish(
    args: &BuildArgs,
    tools: &tools::Tools,
    project: &Path,
    cwd: &Path,
    overrides_path: &Path,
    plan: Plan,
    started: SystemTime,
    mut durations: BTreeMap<&'static str, f64>,
) -> Result<Built, BuildError> {
    let pnpm = tools
        .pnpm
        .as_deref()
        .ok_or_else(|| BuildError::failed("pnpm not found on PATH"))?;
    let target_dir = target_dir(project)?;
    let target = args.target.as_deref();
    let script = frontend_script(cwd);
    timed(&mut durations, "frontend", || {
        run_pnpm(pnpm, "frontend", &["run".into(), script], cwd, &target_dir)
    })?;

    let nsis = nsis_dir(&target_dir, target);
    let arch = nsis_arch(target.unwrap_or(WINDOWS_TARGET)).expect("checked by build()");
    // Tauri names its installer after productName; the copy in --out gets the ASCII file name.
    let tauri_installer = format!("{}_{}_{arch}-setup.exe", plan.product, plan.version);
    let installer = format!("{}_{}_{arch}-setup.exe", plan.file, plan.version);
    let _ = std::fs::remove_file(nsis.join(&tauri_installer)); // never ship a stale one
    let overrides_path =
        std::path::absolute(overrides_path).unwrap_or_else(|_| overrides_path.to_path_buf());
    timed(&mut durations, "tauri", || {
        run_pnpm(
            pnpm,
            "tauri",
            &tauri_args(&overrides_path, target),
            cwd,
            &target_dir,
        )
    })?;

    let built = nsis.join(&tauri_installer);
    if !built.is_file() {
        return Err(BuildError::failed(format!(
            "installer not found after the build: {}",
            built.display()
        )));
    }
    let out = match &args.out {
        Some(o) => o.clone(),
        None => project.join(CACHE_DIR).join("out"),
    };
    std::fs::create_dir_all(&out)
        .map_err(|e| BuildError::failed(format!("{}: {e}", out.display())))?;
    std::fs::copy(&built, out.join(&installer)).map_err(|e| {
        BuildError::failed(format!(
            "cannot copy the installer to {}: {e}",
            out.display()
        ))
    })?;
    let mut artifacts = vec![installer.clone()];
    let sig_name = format!("{installer}.sig");
    // Never leave a signature of an earlier installer next to this one.
    match std::fs::remove_file(out.join(&sig_name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(BuildError::failed(format!(
                "cannot remove {}: {e}",
                out.join(&sig_name).display()
            )))
        }
        _ => {}
    }
    if let Some(sk) = &plan.signer {
        timed(&mut durations, "sign", || {
            let sig = sign_file(&out.join(&installer), sk)?;
            std::fs::write(out.join(&sig_name), sig).map_err(|e| {
                BuildError::failed(format!(
                    "cannot write {}: {e}",
                    out.join(&sig_name).display()
                ))
            })
        })?;
        artifacts.push(sig_name);
    }
    let info = BuildInfo {
        template: plan.template,
        config_sha256: plan.config_sha256,
        sdk: sdk_info(),
        started_at: rfc3339(started),
        durations,
        launcher: LauncherInfo {
            product_name: plan.product,
            version: plan.version,
            identifier: plan.identifier,
        },
        artifacts,
    };
    let path = out.join("build.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&info).expect("JSON") + "\n",
    )
    .map_err(|e| BuildError::failed(format!("{}: {e}", path.display())))?;
    Ok(Built::Installer(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupt_removes_the_stage_in_use_and_only_that() {
        let tmp = tempfile::tempdir().unwrap();
        let stage_dir = tmp.path().join("stage");
        std::fs::create_dir_all(&stage_dir).unwrap();
        std::fs::write(stage_dir.join(super::super::stage::STAGE_MARKER), "").unwrap();
        {
            let _guard = StageInUse::new(&stage_dir);
            assert_eq!(cleanup_interrupted(), Some(stage_dir.clone()));
            assert!(!stage_dir.exists());
        }
        // Once the build is past the stage (the guard dropped), an interrupt leaves things alone.
        std::fs::create_dir_all(&stage_dir).unwrap();
        {
            let _guard = StageInUse::new(&stage_dir);
        }
        assert_eq!(cleanup_interrupted(), None);
        assert!(stage_dir.exists());
    }

    #[test]
    fn core_issues_point_back_into_the_build_config() {
        let text = r#"{"system": {"cdn": "https://c.x", "games": [{"id": "main", "project": "p", "publicKey": "k",
            "channel": "c", "exe": "g.exe", "installDir": "G"}], "launcher": {"project": "p", "channel": "c"}},
            "launchOptions": [{"id": "h", "label": "H", "kind": "text", "argTemplate": ["{value}"],
            "pattern": "[[a-z]+", "maxLength": 9, "default": "a"}]}"#;
        let t = core_check(text, true);
        assert!(
            t.iter().all(
                |i| i.source == Source::Config && i.path.starts_with("/values/launchOptions/0")
            ),
            "{t:?}"
        );
        let p = core_check(text, false);
        assert!(
            p.iter()
                .all(|i| i.source == Source::LauncherConfig
                    && i.path.starts_with("/launchOptions/0")),
            "{p:?}"
        );
        let bad = core_check("{}", true);
        assert_eq!(bad[0].source, Source::LauncherConfig);
        assert_eq!(bad[0].path, "");
        assert!(core_check(&text.replace("[[a-z]+", "[a-z]+"), true).is_empty());
    }

    #[test]
    fn versions_are_semver() {
        assert!(check_version("1.0.1").is_ok());
        assert!(check_version("1.0.0-beta.1+b5").is_ok());
        assert!(check_version("1.0").is_err());
        assert!(check_version("01.0.0").is_err());
    }
}
