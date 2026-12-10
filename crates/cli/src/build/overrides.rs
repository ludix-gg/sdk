//! Per-customer Tauri settings (`tauri build --config <ludix.build.json>`).
//!
//! The file is a JSON merge patch over the template's `src-tauri/tauri.conf.json`: objects merge, arrays replace.
//! So the window list is copied from the template with the title changed and, when the template has a
//! `windowSize` option, the size from [`WINDOW_SIZES`].

use super::icons::BUNDLE_ICONS;
use super::BuildError;
use ludix_spec::template::{is_loopback_url, Resolved, SERVER_NAME_KEY};
use serde_json::{json, Value};
use std::path::Path;

/// The page's own IPC: all it may connect to. The server status is fetched by the core (`server_status`).
pub const IPC_CONNECT: &str = "ipc: http://ipc.localhost";

/// The `windowSize` option (a `select`).
const WINDOW_SIZE_KEY: &str = "windowSize";

/// The `windowSize` choices and what each sets on every window.
pub fn window_size(id: &str) -> Option<Value> {
    match id {
        "standard" => Some(
            json!({ "width": 1100, "height": 688, "resizable": true, "maximizable": true,
                                   "minWidth": 1000, "minHeight": 625 }),
        ),
        "compact" => {
            Some(json!({ "width": 960, "height": 550, "resizable": false, "maximizable": false }))
        }
        "wide" => Some(
            json!({ "width": 1280, "height": 760, "resizable": true, "maximizable": true,
                                   "minWidth": 1100, "minHeight": 650 }),
        ),
        "mini" => {
            Some(json!({ "width": 560, "height": 480, "resizable": false, "maximizable": false }))
        }
        _ => None,
    }
}

/// The ids [`window_size`] knows.
pub const WINDOW_SIZES: [&str; 4] = ["standard", "compact", "wide", "mini"];

/// The exe and installer file name: the product name when it is ASCII, else the project's slug (the last part of
/// its [`identifier`]). makensis on Linux crashes on a non-ASCII exe path; players see the product name anyway.
pub fn file_name(product: &str, project: &str) -> Result<String, BuildError> {
    if product.is_ascii() {
        return Ok(product.to_string());
    }
    let id = identifier(project)?;
    Ok(id["gg.ludix.l.".len()..].to_string())
}

/// `gg.ludix.l.<project>`, with what Tauri does not allow in an identifier turned into `-`.
pub fn identifier(project: &str) -> Result<String, BuildError> {
    let mut part = String::new();
    for c in project.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            part.push(c);
        } else if !part.ends_with('\u{0}') {
            part.push('\u{0}'); // one marker per run of disallowed characters
        }
    }
    let part = part.replace('\u{0}', "-");
    let part = part.trim_matches('-');
    if part.is_empty() {
        return Err(BuildError::failed(format!(
            "launcher project {project:?} gives an empty identifier"
        )));
    }
    Ok(format!("gg.ludix.l.{part}"))
}

/// What Rust's url crate escapes in a path segment (`endpoint()` in tauri-plugin-ludix), as percent-encoding.
fn segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `(scheme, authority, path)` of an http(s) URL, as written (no normalising).
fn split_url(url: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let path = &tail[..tail.find(['?', '#']).unwrap_or(tail.len())];
    Some((scheme, authority, path))
}

/// `{cdn}/p/{project}/launcher/{channel}.json`, built as the core builds it at run time.
pub fn launcher_endpoint(cdn: &str, project: &str, channel: &str) -> Result<String, BuildError> {
    let (scheme, authority, path) = split_url(cdn)
        .ok_or_else(|| BuildError::failed(format!("system.cdn {cdn:?} is not a URL")))?;
    Ok(format!(
        "{scheme}://{authority}{}/p/{}/launcher/{}.json",
        path.trim_end_matches('/'),
        segment(project),
        segment(channel)
    ))
}

/// Replace `connect-src` with the IPC sources only (the page fetches nothing itself), and let `img-src` load from
/// the CDN's origin (a CSP source can't carry the path) for news and welcome images.
pub fn narrow_csp(csp: &str, cdn: &str) -> String {
    let origin = split_url(cdn)
        .map(|(s, a, _)| format!("{s}://{a}"))
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut has_img = false;
    for d in csp.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        let name = d
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name == "connect-src" {
            continue;
        }
        if name == "img-src" {
            has_img = true;
            if !d.split_whitespace().skip(1).any(|s| s == origin) {
                out.push(format!("{d} {origin}"));
                continue;
            }
        }
        out.push(d.to_string());
    }
    if !has_img {
        out.push(format!("img-src 'self' data: {origin}"));
    }
    out.push(format!("connect-src {IPC_CONNECT}"));
    out.join("; ")
}

/// The `--config` file for one customer build. Tauri never signs (`createUpdaterArtifacts` is `false`): `ldx
/// launcher sign` signs the installer itself.
pub fn overrides(
    resolved: &Resolved,
    tauri_conf: &Value,
    version: &str,
    pubkey: Option<&str>,
) -> Result<Value, BuildError> {
    let system = &resolved.system;
    let launcher = &system["launcher"];
    let str_of = |v: &Value| v.as_str().unwrap_or("").to_string();
    let name = &resolved.product_name;
    let mut windows = tauri_conf["app"]["windows"].clone();
    // The title is the server name as written: only productName and the file names (Tauri refuses
    // / \ : * ? " < > | there) use the sanitised form.
    let title = resolved
        .values
        .get(SERVER_NAME_KEY)
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .unwrap_or(name);
    let size = resolved
        .values
        .get(WINDOW_SIZE_KEY)
        .and_then(Value::as_str)
        .and_then(window_size);
    for w in windows.as_array_mut().into_iter().flatten() {
        let Some(w) = w.as_object_mut() else { continue };
        w.insert("title".into(), json!(title));
        if let Some(size) = size.as_ref().and_then(Value::as_object) {
            w.remove("minWidth");
            w.remove("minHeight");
            w.extend(size.clone());
        }
    }
    let csp = tauri_conf["app"]["security"]["csp"]
        .as_str()
        .filter(|c| !c.is_empty())
        .unwrap_or("default-src 'self'");
    let cdn = str_of(&system["cdn"]);
    let endpoint = launcher_endpoint(
        &cdn,
        &str_of(&launcher["project"]),
        &str_of(&launcher["channel"]),
    )?;
    // Release builds refuse a plain-http endpoint unless this is set. The checks allow http only for a loopback
    // CDN (a local test stack), and only that case gets the flag.
    let insecure = endpoint.starts_with("http://") && is_loopback_url(&endpoint);
    Ok(json!({
        "productName": name,
        // the installed exe and its process: "<Server name>.exe" (the slug for a non-ASCII name), not the
        // template crate's name
        "mainBinaryName": file_name(name, &str_of(&launcher["project"]))?,
        "version": version,
        "identifier": identifier(&str_of(&launcher["project"]))?,
        // ldx builds the frontend itself (timed separately), before tauri runs.
        "build": { "beforeBuildCommand": "" },
        "app": { "windows": windows, "security": { "csp": narrow_csp(csp, &cdn) } },
        "bundle": {
            "icon": BUNDLE_ICONS,
            "createUpdaterArtifacts": false,
            "windows": { "nsis": { "installMode": "currentUser" } }
        },
        "plugins": {
            "deep-link": deep_link(system),
            "updater": {
                // Never the template's placeholder: no key means a launcher that cannot verify (so never
                // installs) an update.
                "pubkey": pubkey.unwrap_or(""),
                "endpoints": [endpoint],
                "dangerousInsecureTransportProtocol": insecure
            }
        }
    }))
}

/// The `--config` file for a plain SDK project (no template): only what doesn't depend on template values. The
/// project keeps its own name, identifier and windows; the updater endpoint and key come from its baked
/// `system` block.
pub fn plain_overrides(
    system: &Value,
    tauri_conf: &Value,
    version: &str,
    pubkey: Option<&str>,
) -> Result<Value, BuildError> {
    let str_of = |v: &Value| v.as_str().unwrap_or("").to_string();
    let cdn = str_of(&system["cdn"]);
    let launcher = &system["launcher"];
    let endpoint = launcher_endpoint(
        &cdn,
        &str_of(&launcher["project"]),
        &str_of(&launcher["channel"]),
    )?;
    let insecure = endpoint.starts_with("http://") && is_loopback_url(&endpoint);
    let csp = tauri_conf["app"]["security"]["csp"]
        .as_str()
        .filter(|c| !c.is_empty())
        .unwrap_or("default-src 'self'");
    Ok(json!({
        "version": version,
        "build": { "beforeBuildCommand": "" },
        "app": { "security": { "csp": narrow_csp(csp, &cdn) } },
        "bundle": {
            "createUpdaterArtifacts": false,
            "windows": { "nsis": { "installMode": "currentUser" } }
        },
        "plugins": {
            "deep-link": deep_link(system),
            "updater": {
                "pubkey": pubkey.unwrap_or(""),
                "endpoints": [endpoint],
                "dangerousInsecureTransportProtocol": insecure
            }
        }
    }))
}

/// The NSIS hooks file written next to the overrides file.
pub const HOOKS_FILE: &str = "ludix-hooks.nsh";

/// The `plugins.deep-link` entry: tauri-cli's NSIS template registers each scheme under
/// `Software\Classes\<scheme>` (HKCU for a currentUser install) and its uninstaller removes it again. The launcher
/// itself rewrites the key at every start (`register_scheme_at_start`), so this only covers the time before the
/// first start and the uninstall. The plugin crate is not needed for this.
fn deep_link(system: &Value) -> Value {
    let project = system["launcher"]["project"].as_str().unwrap_or("");
    json!({ "desktop": { "schemes": [ludix_spec::names::uri_scheme(project)] } })
}

/// The game's name players see, as the launcher shows it (`game_name` in its channels module):
/// `values.games.<id>.name`, else `values.serverName`, else the id; trimmed.
fn game_name(values: &Value, id: &str) -> String {
    let text = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    text(
        values
            .get("games")
            .and_then(|g| g.get(id))
            .and_then(|g| g.get("name")),
    )
    .or_else(|| text(values.get("serverName")))
    .unwrap_or_else(|| id.to_string())
}

/// The NSIS hooks file (UTF-8 with a BOM, so makensis reads non-ASCII game names): after the uninstall, delete the
/// per-channel desktop shortcuts the launcher created, `<Game> (<Channel>).lnk`, one `Delete` per distinct game
/// name. The live and channel install folders are left alone (they are treated like live's folder is today).
pub fn uninstall_hook(system: &Value, values: &Value) -> Vec<u8> {
    let mut lines: Vec<String> = Vec::new();
    for id in system["games"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g["id"].as_str())
    {
        let name = ludix_spec::names::shortcut_game_part(&game_name(values, id)).replace('$', "$$");
        let line = format!("  Delete \"$DESKTOP\\{name} (*).lnk\"");
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    let mut out = String::from(
        "; Written by ldx launcher build: removes the per-channel desktop shortcuts the launcher creates.\n\
         !macro NSIS_HOOK_POSTUNINSTALL\n",
    );
    for l in &lines {
        out.push_str(l);
        out.push('\n');
    }
    out.push_str("!macroend\n");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(out.as_bytes());
    bytes
}

/// Write the overrides file at `path`, plus the NSIS hooks file next to it, which `bundle.windows.nsis.installerHooks`
/// names (absolute). A project whose own `tauri.conf.json` already sets `installerHooks` keeps its hooks: ours is
/// neither written nor named. `values` is the build config's `values` (game names for the shortcuts).
pub fn write_overrides(
    path: &Path,
    mut overrides: Value,
    tauri_conf: &Value,
    system: &Value,
    values: &Value,
) -> std::io::Result<()> {
    if tauri_conf["bundle"]["windows"]["nsis"]["installerHooks"].is_null() {
        let hooks = path.with_file_name(HOOKS_FILE);
        std::fs::write(&hooks, uninstall_hook(system, values))?;
        let hooks = std::path::absolute(&hooks).unwrap_or(hooks);
        overrides["bundle"]["windows"]["nsis"]["installerHooks"] = json!(hooks.to_string_lossy());
    }
    let text = serde_json::to_string_pretty(&overrides).expect("JSON value serialises") + "\n";
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(games: &[&str]) -> Value {
        json!({
            "cdn": "https://cdn.example.com",
            "launcher": { "project": "prj_01J0ABC", "channel": "live" },
            "games": games.iter().map(|g| json!({ "id": g })).collect::<Vec<_>>()
        })
    }

    #[test]
    fn overrides_register_scheme() {
        let sys = system(&["a"]);
        let conf = json!({ "app": { "windows": [{}] } });
        let plain = plain_overrides(&sys, &conf, "1.0.0", Some("K")).unwrap();
        assert_eq!(
            plain["plugins"]["deep-link"]["desktop"]["schemes"],
            json!(["ludix-prj-01j0abc"])
        );
        assert_eq!(plain["plugins"]["updater"]["pubkey"], "K");
        let resolved = Resolved {
            template: json!({}),
            values: json!({}),
            system: sys,
            product_name: "P".into(),
            config_path: Default::default(),
            image_paths: Default::default(),
        };
        let o = overrides(&resolved, &conf, "1.0.0", Some("K")).unwrap();
        assert_eq!(
            o["plugins"]["deep-link"]["desktop"]["schemes"],
            json!(["ludix-prj-01j0abc"])
        );
        assert_eq!(o["plugins"]["updater"]["pubkey"], "K");
    }

    #[test]
    fn uninstall_hook_removes_channel_shortcuts() {
        let sys = system(&["realms", "arena", "third", "dup"]);
        let values = json!({
            "serverName": "Fallback: Srv",
            "games": {
                "realms": { "name": "  Realms: Hard*  " },
                "arena": { "name": "שרת $ישראל" },
                "dup": { "name": "Realms Hard" }
            }
        });
        let bytes = uninstall_hook(&sys, &values);
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(text.contains("!macro NSIS_HOOK_POSTUNINSTALL"), "{text}");
        assert!(text.contains("!macroend"));
        assert!(
            text.contains(r#"Delete "$DESKTOP\Realms Hard (*).lnk""#),
            "{text}"
        );
        assert!(text.contains("שרת $$ישראל (*).lnk"), "{text}");
        assert!(
            text.contains(r#"Delete "$DESKTOP\Fallback Srv (*).lnk""#),
            "{text}"
        );
        assert_eq!(text.matches("Realms Hard (*)").count(), 1, "{text}");
        assert_eq!(text.matches("Delete ").count(), 3, "{text}");
    }

    #[test]
    fn identifier_collapses_runs() {
        assert_eq!(identifier("a__b..c").unwrap(), "gg.ludix.l.a-b-c");
        assert_eq!(identifier("-x-").unwrap(), "gg.ludix.l.x");
    }

    #[test]
    fn csp_keeps_an_img_src_with_the_origin() {
        let csp = narrow_csp(
            "default-src 'self'; img-src 'self' https://c.x; connect-src http:",
            "https://c.x/p",
        );
        assert_eq!(
            csp,
            "default-src 'self'; img-src 'self' https://c.x; connect-src ipc: http://ipc.localhost"
        );
    }
}
