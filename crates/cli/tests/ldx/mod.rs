//! The only way a test starts the `ldx` binary (`isolation.rs` checks that). `ldx` is built for the real servers, so
//! a test that got further than it meant to would act with the login of whoever runs it. Started from here it has no
//! login, none of the computer's `LUDIX_*` variables, and only reaches this computer.
#![allow(dead_code)]

use std::path::Path;

/// Nothing listens on it: every request that isn't to this computer fails at once.
const CLOSED: &str = "http://127.0.0.1:1";

pub fn ldx() -> assert_cmd::Command {
    assert_cmd::Command::from_std(ldx_std())
}

/// [`ldx`] as a plain process command (to spawn one and keep it running).
pub fn ldx_std() -> std::process::Command {
    // Never created: a test that stores a login sets a folder of its own.
    let config = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-ldx-config");
    assert!(
        !config.exists(),
        "a test wrote to {}: give it its own LUDIX_CONFIG_DIR, and delete that folder",
        config.display()
    );
    let mut c = std::process::Command::new(assert_cmd::cargo::cargo_bin("ldx"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().to_uppercase().starts_with("LUDIX_") {
            c.env_remove(name);
        }
    }
    c.env("LUDIX_CONFIG_DIR", config);
    // The usual proxy settings, which `ldx` follows like any other program. Both spellings: some programs that `ldx`
    // starts only read the small one.
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        c.env(name, CLOSED).env(name.to_lowercase(), CLOSED);
    }
    for name in ["NO_PROXY", "no_proxy"] {
        c.env(name, "127.0.0.1,localhost,::1");
    }
    c
}
