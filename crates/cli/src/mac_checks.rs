//! What would make a Mac build fail on players' Macs, found before anything is uploaded. Everything is read from the
//! files, so it works on Windows and Linux too; Apple's own tools check more.

use std::collections::{BTreeSet, HashSet};

use ludix_core::links::LinkEntry;
use ludix_core::model::Policy;
use ludix_core::paths::name_key;
use ludix_core::system::{MACOS, MACOS_ARM64, MACOS_X64};

use crate::programs::{Mac, Program};
use crate::scan::{is_app, read_source, ScannedFile};

/// Problems that stop the push, and warnings.
#[derive(Debug, Default)]
pub struct Found {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// `path` up to and including its first part that `is` picks: the outermost app or framework a file is in.
fn inside(path: &str, is: impl Fn(&str) -> bool) -> Option<&str> {
    let mut end = 0;
    for part in path.split('/') {
        end += part.len();
        if is(part) && end < path.len() {
            return Some(&path[..end]);
        }
        end += 1;
    }
    None
}

/// Up to five of `items`, one a line.
pub fn some_of(items: &[&str]) -> String {
    let mut lines: Vec<String> = items.iter().take(5).map(|i| format!("  {i}")).collect();
    if items.len() > 5 {
        lines.push(format!("  and {} more", items.len() - 5));
    }
    lines.join("\n")
}

pub fn check(system: &str, files: &[ScannedFile], links: &[LinkEntry]) -> Found {
    let mut found = Found::default();
    if files.iter().any(|f| f.path == "Contents/Info.plist") {
        found.errors.push(
            "this is the inside of a Mac app. Push the folder whose name ends in .app, or the folder that holds it"
                .into(),
        );
        return found;
    }
    let apps: BTreeSet<&str> = (files.iter())
        .filter_map(|f| inside(&f.path, is_app))
        .collect();
    programs(system, files, &apps, &mut found);
    frameworks(files, links, &mut found);
    if found.errors.is_empty() {
        sealed(files, links, &mut found); // a framework without its links would be listed here again
    }

    let preserved: Vec<&str> = (files.iter())
        .filter(|f| f.policy == Policy::Preserve && inside(&f.path, is_app).is_some())
        .map(|f| f.path.as_str())
        .collect();
    if !preserved.is_empty() {
        found.errors.push(format!(
            "files inside a Mac app can't be under `preserve`: a changed file breaks the app's signature. Let the \
             game keep them outside the app:\n{}",
            some_of(&preserved)
        ));
    }

    for app in apps {
        // Where `xcrun stapler staple` puts Apple's ticket.
        let ticket = format!("{app}/Contents/CodeResources");
        if !files.iter().any(|f| f.path == ticket) {
            found.warnings.push(format!(
                "{app} has no notarization ticket. If it isn't notarized, macOS may stop players from starting it. If \
                 it is, run `xcrun stapler staple` on it, so that it also starts without internet"
            ));
        }
    }
    found
}

/// The programs that decide which Macs run the build: each app's own, as its Info.plist names it, so a helper for the
/// other kind of Mac doesn't count. Without an app, every program.
fn main_programs(files: &[ScannedFile], apps: &BTreeSet<&str>) -> Vec<Mac> {
    let all = |is: &dyn Fn(&str) -> bool| -> Vec<Mac> {
        (files.iter())
            .filter_map(|f| match f.program {
                Program::Mac(m) if m.starts && is(&f.path) => Some(m),
                _ => None,
            })
            .collect()
    };
    let mut out = Vec::new();
    for app in apps {
        let folder = format!("{app}/Contents/MacOS/");
        let named = read_plist(files, &format!("{app}/Contents/Info.plist"))
            .and_then(|d| Some(d.get("CFBundleExecutable")?.as_string()?.to_string()))
            .map(|name| all(&|p| p.strip_prefix(&folder) == Some(&name)))
            .filter(|m| !m.is_empty());
        out.extend(named.unwrap_or_else(|| all(&|p| p.starts_with(&folder))));
    }
    if out.is_empty() {
        out = all(&|_| true);
    }
    out
}

fn read_plist(files: &[ScannedFile], path: &str) -> Option<plist::Dictionary> {
    let f = files.iter().find(|f| f.path == path)?;
    let value = plist::Value::from_reader(std::io::Cursor::new(read_source(f).ok()?)).ok()?;
    value.into_dictionary()
}

/// Files a signature lists but the build lacks: left out by `ignore` or by default (`.env`), or lost before. macOS
/// then calls the app damaged.
fn sealed(files: &[ScannedFile], links: &[LinkEntry], found: &mut Found) {
    let key = |p: &str| name_key(Some(MACOS), p);
    let mut names: HashSet<String> = HashSet::new();
    for path in (files.iter().map(|f| &f.path)).chain(links.iter().map(|l| &l.path)) {
        let mut k = Some(key(path));
        while let Some(p) = k {
            k = p.rsplit_once('/').map(|(dir, _)| dir.to_string());
            if !names.insert(p) {
                break;
            }
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for f in files {
        let Some(bundle) = f.path.strip_suffix("_CodeSignature/CodeResources") else {
            continue;
        };
        let list = read_plist(files, &f.path);
        let list = list.as_ref().and_then(|d| d.get("files2")?.as_dictionary());
        for (name, entry) in list.into_iter().flatten() {
            let optional = (entry.as_dictionary()).and_then(|e| e.get("optional")?.as_boolean());
            let path = format!("{bundle}{name}");
            if optional != Some(true) && !names.contains(&key(&path)) {
                missing.push(path);
            }
        }
    }
    if !missing.is_empty() {
        let missing: Vec<&str> = missing.iter().map(String::as_str).collect();
        found.errors.push(format!(
            "the app was signed with these files, but they aren't in the build, so macOS would call it damaged. Files \
             like .env and private keys are left out: remove them from the app and sign it again, or list them under \
             `include` in ludix.toml:\n{}",
            some_of(&missing)
        ));
    }
}

fn programs(system: &str, files: &[ScannedFile], apps: &BTreeSet<&str>, found: &mut Found) {
    let mains = main_programs(files, apps);
    let (arm64, x64) = (mains.iter().any(|m| m.arm64), mains.iter().any(|m| m.x64));
    if !mains.is_empty() && !arm64 && !x64 {
        found.errors.push(
            "this build has only programs for very old Macs (32-bit or PowerPC). No macOS since 2019 runs them".into(),
        );
    }
    match (system, arm64, x64) {
        (MACOS, true, false) => found.errors.push(
            "this build runs only on Apple silicon Macs. Push it with --mac-arm64, or build it for both kinds of Mac"
                .into(),
        ),
        (MACOS_ARM64, false, true) => found.errors.push(
            "this build runs only on Intel Macs. Push it with --mac-intel".into(),
        ),
        (MACOS_X64, true, false) => found.errors.push(
            "this build runs only on Apple silicon Macs. Push it with --mac-arm64".into(),
        ),
        (MACOS, false, true) => found.warnings.push(
            "this build is for Intel Macs only. Apple silicon Macs need Rosetta to run it, and Apple is ending that. \
             Build it for both kinds of Mac if you can"
                .into(),
        ),
        _ => {}
    }

    let unsigned = |starts: bool| -> Vec<&str> {
        (files.iter())
            .filter(
                |f| matches!(f.program, Program::Mac(m) if m.unsigned_arm64 && m.starts == starts),
            )
            .map(|f| f.path.as_str())
            .collect()
    };
    let (mut programs, mut libraries) = (unsigned(true), unsigned(false));
    if system == MACOS_X64 {
        libraries.append(&mut programs); // Intel Macs don't mind
    }
    if !programs.is_empty() {
        found.errors.push(format!(
            "Apple silicon Macs don't start programs without a signature. Sign the build with `codesign` first:\n{}",
            some_of(&programs)
        ));
    }
    if !libraries.is_empty() {
        found.warnings.push(format!(
            "these files have no signature, so Apple silicon Macs may refuse to load them:\n{}",
            some_of(&libraries)
        ));
    }
}

/// A framework with versions needs its links (`Versions/Current` and others); copying it on Windows loses them.
fn frameworks(files: &[ScannedFile], links: &[LinkEntry], found: &mut Found) {
    let is_framework = |name: &str| name.ends_with(".framework");
    // The innermost framework: an outer one may have its links while one inside it lost them.
    fn innermost<'a>(path: &'a str, is: &dyn Fn(&str) -> bool) -> Option<&'a str> {
        let mut dir = path;
        while let Some((parent, _)) = dir.rsplit_once('/') {
            dir = parent;
            if is(dir.rsplit('/').next().unwrap_or(dir)) {
                return Some(dir);
            }
        }
        None
    }
    let linked: BTreeSet<&str> = (links.iter())
        .filter_map(|l| innermost(&l.path, &is_framework))
        .collect();
    let broken: BTreeSet<&str> = (files.iter())
        .filter_map(|f| {
            let framework = innermost(&f.path, &is_framework)?;
            (f.path[framework.len()..].starts_with("/Versions/") && !linked.contains(framework))
                .then_some(framework)
        })
        .collect();
    if !broken.is_empty() {
        found.errors.push(format!(
            "these frameworks lost their links, so the app's signature is broken. Push from a Mac, or push a zip made \
             on one:\n{}",
            some_of(&broken.into_iter().collect::<Vec<_>>())
        ));
    }
}
