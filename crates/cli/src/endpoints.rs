//! Where `ldx` talks to. Fixed at build time, never chosen at run time: a build is for one environment.
//! Production unless the build sets `LUDIX_API_URL` / `LUDIX_CDN_URL` / `LUDIX_CONSOLE_URL` (staging and test builds).

use std::sync::LazyLock;

const PRODUCTION_API_URL: &str = "https://api.ludix.gg";
const PRODUCTION_CDN_URL: &str = "https://cdn.ludix.gg";
const PRODUCTION_CONSOLE_URL: &str = "https://console.ludix.gg";

/// The management API.
pub const API_URL: &str = match option_env!("LUDIX_API_URL") {
    Some(url) => url,
    None => PRODUCTION_API_URL,
};

/// The public CDN `ldx sync` and `ldx verify` read from.
pub const CDN_URL: &str = match option_env!("LUDIX_CDN_URL") {
    Some(url) => url,
    None => PRODUCTION_CDN_URL,
};

/// The console `ldx login` opens to authorize this computer.
pub const CONSOLE_URL: &str = match option_env!("LUDIX_CONSOLE_URL") {
    Some(url) => url,
    None => PRODUCTION_CONSOLE_URL,
};

/// What `ldx --version` prints: the version alone for a production build, and the version plus the API it was built
/// for otherwise, so a staging binary can't pass for a production one (the release pipeline checks this too).
pub static VERSION: LazyLock<String> =
    LazyLock::new(|| version_line(API_URL, CDN_URL, CONSOLE_URL));

fn version_line(api: &str, cdn: &str, console: &str) -> String {
    version_line_of(env!("CARGO_PKG_VERSION"), api, cdn, console)
}

/// Whether this build is for production (ldx's defaults, no host set at build time).
pub fn is_production() -> bool {
    API_URL == PRODUCTION_API_URL
        && CDN_URL == PRODUCTION_CDN_URL
        && CONSOLE_URL == PRODUCTION_CONSOLE_URL
}

/// What `--version` prints after `ldx ` for `version` built for this build's environment.
pub fn version_text(version: &str) -> String {
    version_line_of(version, API_URL, CDN_URL, CONSOLE_URL)
}

/// How this binary was built, set at build time by the scripts that publish it (`LDX_DIST_KIND`): `release`
/// (`scripts/ldx-dist.sh`: a versioned release, may upgrade itself), `commit` (`scripts/ldx-commit-dist.sh`: pinned
/// to one sdk commit, never upgrades itself), anything else a build from source.
pub const DIST_KIND: &str = match option_env!("LDX_DIST_KIND") {
    Some(k) => k,
    None => "source",
};

fn version_line_of(version: &str, api: &str, cdn: &str, console: &str) -> String {
    if api == PRODUCTION_API_URL && cdn == PRODUCTION_CDN_URL && console == PRODUCTION_CONSOLE_URL {
        version.to_string()
    } else {
        format!("{version} (non-production build for {api})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_build_prints_the_version_alone() {
        let line = version_line(
            PRODUCTION_API_URL,
            PRODUCTION_CDN_URL,
            PRODUCTION_CONSOLE_URL,
        );
        assert_eq!(line, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn any_other_build_names_its_api() {
        let line = version_line(
            "https://ludix-api.dev.example",
            "https://ludix-cdn.dev.example",
            "https://ludix-console.dev.example",
        );
        assert_eq!(
            line,
            format!(
                "{} (non-production build for https://ludix-api.dev.example)",
                env!("CARGO_PKG_VERSION")
            )
        );
        let only_cdn = version_line(
            PRODUCTION_API_URL,
            "http://127.0.0.1:9000",
            PRODUCTION_CONSOLE_URL,
        );
        assert!(only_cdn.contains("non-production"), "{only_cdn}");
    }
}
