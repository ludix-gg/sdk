//! Which of a version's builds this computer gets (`spec/vectors/systems.json`).

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

pub const WINDOWS: &str = "windows";
/// Only for 32-bit Windows, next to a `windows` build it can't run. Nothing publishes it yet; launchers know it from the
/// start because one that doesn't would take `windows` forever.
pub const WINDOWS_X86: &str = "windows-x86";
pub const MACOS: &str = "macos";
pub const MACOS_ARM64: &str = "macos-arm64";
pub const MACOS_X64: &str = "macos-x64";
pub const LINUX: &str = "linux";

/// Every name this build knows. Others in a pointer are ignored.
pub const ALL: [&str; 6] = [WINDOWS, WINDOWS_X86, MACOS, MACOS_ARM64, MACOS_X64, LINUX];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86,
    X64,
    Arm64,
    Other,
}

/// The computer itself, whatever this program was built for: a 32-bit launcher on 64-bit Windows says `X64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Computer {
    pub os: Os,
    pub arch: Arch,
}

/// Why a computer gets no build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoBuild {
    /// The channel offers nothing for this computer's system.
    NotOffered,
    /// It does offer one, but for another processor: an Apple silicon build to an Intel Mac, say.
    OtherProcessor,
    /// There is an Intel Mac build, and this Apple silicon Mac can't run Intel programs.
    NeedsRosetta,
}

/// Builds that replace each other in one install folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Windows,
    #[serde(rename = "macos")]
    Mac,
    Linux,
}

impl Family {
    /// This computer's; `None` where games don't run.
    pub fn current() -> Option<Family> {
        Computer::current().family()
    }

    /// Its key in configs (`systems`).
    pub fn id(self) -> &'static str {
        match self {
            Family::Windows => "windows",
            Family::Mac => "macos",
            Family::Linux => "linux",
        }
    }

    /// The name players know.
    pub fn title(self) -> &'static str {
        match self {
            Family::Windows => "Windows",
            Family::Mac => "Mac",
            Family::Linux => "Linux",
        }
    }
}

/// The family of a system's name; `None` for a name this build doesn't know.
pub fn family(system: &str) -> Option<Family> {
    match system {
        WINDOWS | WINDOWS_X86 => Some(Family::Windows),
        MACOS | MACOS_ARM64 | MACOS_X64 => Some(Family::Mac),
        LINUX => Some(Family::Linux),
        _ => None,
    }
}

/// The builds a computer can take, best first. A new system is a new name here.
pub fn choices(c: Computer) -> &'static [&'static str] {
    match (c.os, c.arch) {
        (Os::Windows, Arch::X86) => &[WINDOWS_X86, WINDOWS],
        (Os::Windows, _) => &[WINDOWS],
        (Os::Mac, Arch::Arm64) => &[MACOS_ARM64, MACOS, MACOS_X64],
        (Os::Mac, _) => &[MACOS_X64, MACOS],
        (Os::Linux, Arch::X64) => &[LINUX],
        _ => &[],
    }
}

/// The best of the `offered` builds for `computer`. `runs_intel` is asked only when an Apple silicon Mac has nothing
/// better than an Intel build.
pub fn pick(
    computer: Computer,
    offered: &[&str],
    runs_intel: impl FnOnce() -> bool,
) -> Result<&'static str, NoBuild> {
    let Some(best) = choices(computer).iter().find(|s| offered.contains(s)) else {
        let own = |s: &&str| family(s).is_some() && family(s) == computer.family();
        return Err(if offered.iter().any(own) {
            NoBuild::OtherProcessor
        } else {
            NoBuild::NotOffered
        });
    };
    if *best == MACOS_X64 && computer.arch == Arch::Arm64 && !runs_intel() {
        return Err(NoBuild::NeedsRosetta);
    }
    Ok(best)
}

/// Whether this computer can run the `system` build a folder's state names. Without a name it may be a Windows build
/// that was asked for on purpose, so yes. May run a program, as [`runs_intel`] does.
pub fn runs_here(system: Option<&str>) -> bool {
    system.is_none_or(|s| pick(Computer::current(), &[s], runs_intel).is_ok())
}

impl Computer {
    fn family(self) -> Option<Family> {
        match self.os {
            Os::Windows => Some(Family::Windows),
            Os::Mac => Some(Family::Mac),
            Os::Linux => Some(Family::Linux),
            Os::Other => None,
        }
    }

    pub fn current() -> Computer {
        static CURRENT: OnceLock<Computer> = OnceLock::new();
        *CURRENT.get_or_init(detect)
    }
}

fn detect() -> Computer {
    let os = match std::env::consts::OS {
        "windows" => Os::Windows,
        "macos" => Os::Mac,
        "linux" => Os::Linux,
        _ => Os::Other,
    };
    let built_for = match std::env::consts::ARCH {
        "x86" => Arch::X86,
        "x86_64" => Arch::X64,
        "aarch64" => Arch::Arm64,
        _ => Arch::Other,
    };
    real_computer(os, built_for, on_64_bit_windows, on_apple_silicon)
}

/// The computer under a program built for `os` and `built_for`.
fn real_computer(
    os: Os,
    built_for: Arch,
    on_64_bit_windows: impl FnOnce() -> bool,
    on_apple_silicon: impl FnOnce() -> bool,
) -> Computer {
    let arch = match (os, built_for) {
        (Os::Windows, Arch::X86) if on_64_bit_windows() => Arch::X64,
        (Os::Mac, Arch::X64) if on_apple_silicon() => Arch::Arm64,
        _ => built_for,
    };
    Computer { os, arch }
}

/// For a 32-bit program: Windows shows it a `Sysnative` folder only when Windows itself is 64-bit.
fn on_64_bit_windows() -> bool {
    std::env::var_os("SystemRoot")
        .is_some_and(|r| std::path::Path::new(&r).join("Sysnative").is_dir())
}

/// For an Intel program: true under Rosetta.
fn on_apple_silicon() -> bool {
    std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.optional.arm64"])
        .output()
        .is_ok_and(|o| o.stdout.trim_ascii() == b"1")
}

/// Whether this Apple silicon Mac runs Intel programs, found by running one. Not cached: Rosetta can be installed
/// while the launcher is open. macOS answers with an error, and shows nothing, when it can't.
pub fn runs_intel() -> bool {
    std::process::Command::new("/usr/bin/arch")
        .args(["-x86_64", "/usr/bin/true"])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_32_bit_launcher_on_either_windows() {
        let both = [WINDOWS, WINDOWS_X86];
        for (windows_is_64_bit, gets) in [(true, WINDOWS), (false, WINDOWS_X86)] {
            let c = real_computer(
                Os::Windows,
                Arch::X86,
                || windows_is_64_bit,
                || unreachable!(),
            );
            assert_eq!(pick(c, &both, || unreachable!()), Ok(gets));
            assert_eq!(pick(c, &[WINDOWS], || unreachable!()), Ok(WINDOWS));
        }
    }

    #[test]
    fn an_intel_launcher_on_either_mac() {
        let both = [MACOS_ARM64, MACOS_X64];
        for (apple_silicon, gets) in [(true, MACOS_ARM64), (false, MACOS_X64)] {
            let c = real_computer(Os::Mac, Arch::X64, || unreachable!(), || apple_silicon);
            assert_eq!(pick(c, &both, || unreachable!()), Ok(gets));
        }
    }

    /// Our own 64-bit test PCs, asked by a 32-bit test build too.
    #[test]
    #[cfg(windows)]
    fn this_windows_is_64_bit() {
        assert_eq!(Computer::current().arch, Arch::X64);
    }
}
