//! What would make a Mac build fail on players' Macs, found before anything is uploaded. Everything is read from the
//! files, so it works on Windows and Linux too; Apple's own tools check more.

use std::collections::BTreeSet;

use ludix_core::links::LinkEntry;
use ludix_core::model::Policy;
use ludix_core::system::{MACOS, MACOS_ARM64, MACOS_X64};

use crate::programs::{Mac, Program};
use crate::scan::{is_app, ScannedFile};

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
    programs(system, files, &mut found);
    frameworks(files, links, &mut found);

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

    let apps: BTreeSet<&str> = (files.iter())
        .filter_map(|f| inside(&f.path, is_app))
        .collect();
    for app in apps {
        // Where `xcrun stapler staple` puts Apple's ticket.
        let ticket = format!("{app}/Contents/CodeResources");
        if !files.iter().any(|f| f.path == ticket) {
            found.warnings.push(format!(
                "{app} has no notarization ticket. Players may see a warning from macOS, or not be able to start it. \
                 Notarize it and run `xcrun stapler staple` before pushing"
            ));
        }
    }
    found
}

fn programs(system: &str, files: &[ScannedFile], found: &mut Found) {
    let all: Vec<(&str, Mac)> = (files.iter())
        .filter_map(|f| match f.program {
            Program::Mac(m) if m.starts => Some((f.path.as_str(), m)),
            _ => None,
        })
        .collect();
    let (arm64, x64) = (all.iter().any(|p| p.1.arm64), all.iter().any(|p| p.1.x64));
    match (system, arm64, x64) {
        (MACOS, true, false) => found.errors.push(
            "this build runs only on Apple silicon Macs. Push it with --mac-arm64, or build it for both kinds of Mac"
                .into(),
        ),
        (MACOS_ARM64, false, true) => found.errors.push(
            "this build has only programs for Intel Macs. Push it with --mac-intel".into(),
        ),
        (MACOS_X64, true, false) => found.errors.push(
            "this build has only programs for Apple silicon Macs. Push it with --mac-arm64".into(),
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
    let (programs, libraries) = (unsigned(true), unsigned(false));
    if !programs.is_empty() {
        found.errors.push(format!(
            "Apple silicon Macs don't start programs without a signature. Sign the build with `codesign` first:\n{}",
            some_of(&programs)
        ));
    }
    if !libraries.is_empty() {
        found.warnings.push(format!(
            "these libraries have no signature, so Apple silicon Macs may refuse to load them:\n{}",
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
