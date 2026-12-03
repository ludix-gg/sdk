//! Where `ldx` talks to. Fixed at build time, never chosen at run time: a build is for one environment.
//! Production unless the build sets `LUDIX_API_URL` / `LUDIX_CDN_URL` / `LUDIX_CONSOLE_URL` (staging and test builds).

/// The management API.
pub const API_URL: &str = match option_env!("LUDIX_API_URL") {
    Some(url) => url,
    None => "https://api.ludix.gg",
};

/// The public CDN `ldx sync` and `ldx verify` read from.
pub const CDN_URL: &str = match option_env!("LUDIX_CDN_URL") {
    Some(url) => url,
    None => "https://cdn.ludix.gg",
};

/// The console `ldx login` opens to authorize this computer.
pub const CONSOLE_URL: &str = match option_env!("LUDIX_CONSOLE_URL") {
    Some(url) => url,
    None => "https://console.ludix.gg",
};
