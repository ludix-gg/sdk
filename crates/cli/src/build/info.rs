//! `build.json`, written next to the installer: what was built, from what, and how long each step took.

use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// The SDK this `ldx` was built from. `tag` and `commit` are set at compile time by release builds
/// (`LUDIX_SDK_TAG`, `LUDIX_SDK_COMMIT`); a developer build has neither.
#[derive(Debug, Clone, Serialize)]
pub struct SdkInfo {
    pub version: &'static str,
    pub tag: Option<&'static str>,
    pub commit: Option<&'static str>,
}

pub fn sdk_info() -> SdkInfo {
    SdkInfo {
        version: env!("CARGO_PKG_VERSION"),
        tag: option_env!("LUDIX_SDK_TAG").filter(|t| !t.is_empty()),
        commit: option_env!("LUDIX_SDK_COMMIT").filter(|c| !c.is_empty()),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherInfo {
    pub product_name: String,
    pub version: String,
    pub identifier: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    /// `{id, version}` of the template, or null for a plain project.
    pub template: Value,
    /// sha256 of the build config (a plain project: of its `launcher.config.json`).
    pub config_sha256: String,
    pub sdk: SdkInfo,
    pub started_at: String,
    /// Seconds per step: stage, configCheck, frontend, tauri, sign.
    pub durations: BTreeMap<&'static str, f64>,
    pub launcher: LauncherInfo,
    pub artifacts: Vec<String>,
}

/// `t` as `YYYY-MM-DDTHH:MM:SSZ` (UTC, whole seconds).
pub fn rfc3339(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rfc3339_utc() {
        assert_eq!(rfc3339(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00Z"
        );
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_secs(1_796_342_399)),
            "2026-12-03T23:59:59Z"
        );
    }
}
