//! Per-customer Tauri settings (`tauri build --config <ludix.build.json>`).
//!
//! The file is a JSON merge patch over the template's `src-tauri/tauri.conf.json`: objects merge, arrays replace.
//! So the window list is copied from the template with the title changed and, when the template has a
//! `windowSize` option, the size from [`WINDOW_SIZES`]. A template whose own window is not resizable stays so.

use super::icons::BUNDLE_ICONS;
use super::BuildError;
use ludix_spec::names::PICTURE_SCHEME;
use ludix_spec::template::{is_loopback_url, own_window, Resolved, SERVER_NAME_KEY};
use serde_json::{json, Value};
use std::path::Path;

/// The page's own IPC: all it may connect to. The server status is fetched by the core (`server_status`).
pub const IPC_CONNECT: &str = "ipc: http://ipc.localhost";

/// The `windowSize` option (a `select`).
const WINDOW_SIZE_KEY: &str = "windowSize";
/// The `windowShape` option (a `select`): `rounded` (the default) or `square`.
const WINDOW_SHAPE_KEY: &str = "windowShape";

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
    // A private game's pictures and videos, which the launcher serves itself: the address differs per system.
    let local = format!("http://{PICTURE_SCHEME}.localhost {PICTURE_SCHEME}:");
    let mut out = Vec::new();
    let mut has_img = false;
    let mut has_media = false;
    let mut default = "'self'".to_string();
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
            if d.split_whitespace().skip(1).any(|s| s == origin) {
                out.push(format!("{d} {local}"));
            } else {
                out.push(format!("{d} {origin} {local}"));
            }
            continue;
        }
        if name == "media-src" {
            has_media = true;
            out.push(format!("{d} {local}"));
            continue;
        }
        if name == "default-src" {
            default = d.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
        }
        out.push(d.to_string());
    }
    if !has_img {
        out.push(format!("img-src 'self' data: {origin} {local}"));
    }
    if !has_media {
        out.push(format!("media-src {default} {local}"));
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
    let size_id = resolved.values.get(WINDOW_SIZE_KEY).and_then(Value::as_str);
    let mut size = size_id.and_then(window_size);
    // A page of blocks may give its window a size of its own.
    let options = resolved.template["options"].as_array();
    let page = options
        .into_iter()
        .flatten()
        .find(|o| o["type"] == "blocks");
    let own = page
        .and_then(|o| resolved.values.get(o["key"].as_str()?))
        .and_then(|page| own_window(page, size_id?));
    if let (Some(size), Some(own)) = (size.as_mut().and_then(Value::as_object_mut), own) {
        size.extend(own.clone());
    }
    let square = resolved
        .values
        .get(WINDOW_SHAPE_KEY)
        .and_then(Value::as_str)
        == Some("square");
    for w in windows.as_array_mut().into_iter().flatten() {
        let Some(w) = w.as_object_mut() else { continue };
        w.insert("title".into(), json!(title));
        // Windows 11 rounds an undecorated window's corners only while it has its shadow; `rounded` keeps the
        // template's window as it is.
        if square {
            w.insert("shadow".into(), json!(false));
        }
        if let Some(size) = size.as_ref().and_then(Value::as_object) {
            // A template whose own window is fixed (the one made of blocks) stays fixed at every size.
            let fixed = w.get("resizable") == Some(&json!(false));
            w.remove("minWidth");
            w.remove("minHeight");
            w.extend(size.clone());
            if fixed {
                w.remove("minWidth");
                w.remove("minHeight");
                w.insert("resizable".into(), json!(false));
                w.insert("maximizable".into(), json!(false));
            }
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

/// Where every install records itself (`HKCU\<key>`): the folder, exe and product name it was installed with. The
/// next installer reads it to find the install after a rename (see [`installer_hooks`]).
pub fn install_record_key(identifier: &str) -> String {
    format!(r"Software\Ludix\Launchers\{identifier}")
}

/// The NSIS hooks file (UTF-8 with a BOM). Tauri's installer keys the install folder, the uninstall entry, the
/// `Software\<Manufacturer>\<Product>` key, its shortcuts and the autostart value on the product name, which is the
/// server name and changes when the customer renames the server. The identifier, link scheme, update feed and
/// updater key all come from the project id and never change. These hooks carry the install across a rename:
///
/// - **After every install**, record it under [`install_record_key`]: folder, exe, product name.
/// - **Before installing** with the default folder for this name (no `/D=`; the updater passes none), look for
///   this launcher's earlier install: the record, else (a launcher from before the record) the open command of its
///   link scheme, `"<folder>\<exe>" "%1"`, which every launcher rewrites at each start. When it is somewhere else,
///   install over it there instead (games installed inside it stay put), after closing the old exe. The old exe
///   name goes into the new uninstall entry, so Tauri's own step deletes the old exe and points the start-menu and
///   desktop shortcuts at the new one; the old-named `<Old>.lnk` shortcuts are renamed to the new name first.
/// - **After that install**, point every other desktop shortcut still aimed at the old exe (the per-channel ones)
///   at the new exe, move the autostart value to the new name, and remove the old name's uninstall entry (only when
///   it is this install's) and the old `Software\<Manufacturer>\<Old>` values.
/// - **After an uninstall** (not an update): delete the per-channel desktop shortcuts the launcher created,
///   `* (*).lnk` aimed at this install's exe (whatever game name they were made with), and the record.
///
/// Not carried over: autostart turned off in Task Manager (`StartupApproved\Run`, a binary value) comes back on under
/// the new name.
///
/// Registers: `IsShortcutTarget` uses `$0`-`$3`; the hooks use `$R5`-`$R9` (Tauri's template uses none).
pub fn installer_hooks(identifier: &str, scheme: &str) -> Vec<u8> {
    const HOOKS: &str = r##"; Written by ldx launcher build: keeps the install across a rename of the server (product) name, and removes
; the per-channel desktop shortcuts on uninstall.
!define LDX_RECORD "@RECORD@"
!define LDX_SCHEME_COMMAND "Software\Classes\@SCHEME@\shell\open\command"
!define LDX_UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define LDX_RUN "Software\Microsoft\Windows\CurrentVersion\Run"
; The earlier install found before installing: its folder, exe file name and product name ("" when not known).
; $LdxOldDir stays "" when there is nothing to carry over.
Var LdxOldDir
Var LdxOldExe
Var LdxOldName

; Aim a shortcut at `target` and take its icon from there, keeping its arguments (Tauri's SetShortcutTarget changes
; only the path; the launcher's per-channel shortcuts take their icon from the exe, which the update deletes).
!macro LdxAimShortcut shortcut target
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${shortcut}", ${STGM_READWRITE})'
      ${IShellLink::SetPath} $0 '(w "${target}")'
      ${IShellLink::SetIconLocation} $0 '(w "${target}", 0)'
      ${IPersistFile::Save} $1 '("${shortcut}",1)'
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  StrCpy $LdxOldDir ""
  StrCpy $LdxOldExe ""
  StrCpy $LdxOldName ""
  ${If} $CmdLineInstallDir == ""
  ${AndIf} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
    ReadRegStr $LdxOldDir HKCU "${LDX_RECORD}" "InstallDir"
    ReadRegStr $LdxOldExe HKCU "${LDX_RECORD}" "MainBinaryName"
    ReadRegStr $LdxOldName HKCU "${LDX_RECORD}" "ProductName"
    ${If} $LdxOldDir == ""
    ${OrIf} $LdxOldExe == ""
      ; A launcher from before the record: its link scheme's open command, "<folder>\<exe>" "%1".
      StrCpy $LdxOldDir ""
      StrCpy $LdxOldExe ""
      StrCpy $LdxOldName ""
      ReadRegStr $R9 HKCU "${LDX_SCHEME_COMMAND}" ""
      StrCpy $R8 $R9 1
      ${If} $R8 == '"'
        StrCpy $R7 1
        ldx_quote:
          StrCpy $R8 $R9 1 $R7
          StrCmp $R8 "" ldx_quote_done
          StrCmp $R8 '"' ldx_quote_done
          IntOp $R7 $R7 + 1
          Goto ldx_quote
        ldx_quote_done:
        ${If} $R8 == '"'
          IntOp $R7 $R7 - 1
          StrCpy $R9 $R9 $R7 1
          ${GetParent} $R9 $LdxOldDir
          ${GetFileName} $R9 $LdxOldExe
        ${EndIf}
      ${EndIf}
      ; Its product name: the uninstall entry installed in that folder.
      ${If} $LdxOldDir != ""
        StrCpy $R7 0
        ldx_enum:
          EnumRegKey $R9 HKCU "${LDX_UNINSTALL}" $R7
          StrCmp $R9 "" ldx_enum_done
          IntOp $R7 $R7 + 1
          ReadRegStr $R8 HKCU "${LDX_UNINSTALL}\$R9" "InstallLocation"
          StrCmp $R8 '"$LdxOldDir"' 0 ldx_enum
          StrCpy $LdxOldName $R9
        ldx_enum_done:
      ${EndIf}
      ; Only an install (one an uninstall entry names), never a copy run from somewhere else.
      ${If} $LdxOldName == ""
        StrCpy $LdxOldDir ""
      ${EndIf}
    ${EndIf}
    ; Carry the earlier install over when it is somewhere else, or here under another exe or name (a rename back).
    StrCpy $R6 0
    ${If} $LdxOldDir != ""
    ${AndIf} $LdxOldExe != ""
    ${AndIf} ${FileExists} "$LdxOldDir\$LdxOldExe"
      ${If} $LdxOldDir != $INSTDIR
        StrCpy $R6 1
      ${ElseIf} $LdxOldExe != "${MAINBINARYNAME}.exe"
        StrCpy $R6 1
      ${ElseIf} $LdxOldName != ""
      ${AndIf} $LdxOldName != "${PRODUCTNAME}"
        StrCpy $R6 1
      ${EndIf}
    ${EndIf}
    ${If} $R6 = 1
      ${If} $LdxOldExe != "${MAINBINARYNAME}.exe"
        !insertmacro CheckIfAppIsRunning "$LdxOldDir\$LdxOldExe" "${PRODUCTNAME}"
      ${EndIf}
      ${If} $LdxOldDir != $INSTDIR
        ; Install over the earlier install, where it is (games inside it stay put); drop the empty default folder.
        StrCpy $R5 $INSTDIR
        StrCpy $INSTDIR $LdxOldDir
        SetOutPath $INSTDIR
        RMDir $R5
      ${EndIf}
      ; Tauri's step then deletes the old exe and points its shortcuts at the new one.
      WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" $LdxOldExe
      ${If} $LdxOldName != ""
      ${AndIf} $LdxOldName != "${PRODUCTNAME}"
        ${IfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
          !insertmacro IsShortcutTarget "$DESKTOP\$LdxOldName.lnk" "$INSTDIR\$LdxOldExe"
          Pop $ShortcutTargetMatches
          ${If} $ShortcutTargetMatches = 1
            Rename "$DESKTOP\$LdxOldName.lnk" "$DESKTOP\${PRODUCTNAME}.lnk"
          ${EndIf}
        ${EndIf}
        ${IfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
          !insertmacro IsShortcutTarget "$SMPROGRAMS\$LdxOldName.lnk" "$INSTDIR\$LdxOldExe"
          Pop $ShortcutTargetMatches
          ${If} $ShortcutTargetMatches = 1
            Rename "$SMPROGRAMS\$LdxOldName.lnk" "$SMPROGRAMS\${PRODUCTNAME}.lnk"
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${Else}
      StrCpy $LdxOldDir ""
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $LdxOldDir != ""
    ${If} $LdxOldExe != "${MAINBINARYNAME}.exe"
      ; Desktop shortcuts still aimed at the old exe (the per-channel ones, and the launcher's own when Tauri's
      ; step skipped it): aim them at the new exe, keeping their arguments.
      FindFirst $R8 $R9 "$DESKTOP\*.lnk"
      ldx_retarget:
        StrCmp $R9 "" ldx_retarget_done
        !insertmacro IsShortcutTarget "$DESKTOP\$R9" "$INSTDIR\$LdxOldExe"
        Pop $ShortcutTargetMatches
        ${If} $ShortcutTargetMatches = 1
          !insertmacro LdxAimShortcut "$DESKTOP\$R9" "$INSTDIR\${MAINBINARYNAME}.exe"
        ${EndIf}
        FindNext $R8 $R9
        Goto ldx_retarget
      ldx_retarget_done:
      FindClose $R8
      !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\$LdxOldExe"
      Pop $ShortcutTargetMatches
      ${If} $ShortcutTargetMatches = 1
        !insertmacro LdxAimShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      ${EndIf}
    ${EndIf}
    ${If} $LdxOldName != ""
    ${AndIf} $LdxOldName != "${PRODUCTNAME}"
      ; Autostart is a Run value named after the product: move it to the new name and exe.
      ReadRegStr $R9 HKCU "${LDX_RUN}" $LdxOldName
      ${If} $R9 != ""
        nsis_tauri_utils::StrReplace $R9 "$INSTDIR\$LdxOldExe" "$INSTDIR\${MAINBINARYNAME}.exe"
        Pop $R9
        WriteRegStr HKCU "${LDX_RUN}" "${PRODUCTNAME}" $R9
        DeleteRegValue HKCU "${LDX_RUN}" $LdxOldName
      ${EndIf}
      ; The old name's uninstall entry, only when it is this install's.
      ReadRegStr $R9 HKCU "${LDX_UNINSTALL}\$LdxOldName" "InstallLocation"
      ${If} $R9 == '"$INSTDIR"'
        DeleteRegKey HKCU "${LDX_UNINSTALL}\$LdxOldName"
      ${EndIf}
      ; The old name's install-location and language values; the key only when nothing else is left in it.
      DeleteRegValue HKCU "Software\${MANUFACTURER}\$LdxOldName" ""
      DeleteRegValue HKCU "Software\${MANUFACTURER}\$LdxOldName" "Installer Language"
      DeleteRegKey /ifempty HKCU "Software\${MANUFACTURER}\$LdxOldName"
    ${EndIf}
  ${EndIf}
  WriteRegStr HKCU "${LDX_RECORD}" "InstallDir" $INSTDIR
  WriteRegStr HKCU "${LDX_RECORD}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "${LDX_RECORD}" "ProductName" "${PRODUCTNAME}"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; The per-channel shortcuts, "<Game> (<Channel>).lnk", whatever game name they were made with: only those
    ; aimed at this install's exe, so a player's own shortcut or another launcher's survives.
    FindFirst $R8 $R9 "$DESKTOP\* (*).lnk"
    ldx_channel:
      StrCmp $R9 "" ldx_channel_done
      !insertmacro IsShortcutTarget "$DESKTOP\$R9" "$INSTDIR\${MAINBINARYNAME}.exe"
      Pop $ShortcutTargetMatches
      ${If} $ShortcutTargetMatches = 1
        Delete "$DESKTOP\$R9"
      ${EndIf}
      FindNext $R8 $R9
      Goto ldx_channel
    ldx_channel_done:
    FindClose $R8
    ; The record, when it is this install's (not another copy installed elsewhere).
    ReadRegStr $R9 HKCU "${LDX_RECORD}" "InstallDir"
    ${If} $R9 == $INSTDIR
      DeleteRegKey HKCU "${LDX_RECORD}"
    ${EndIf}
    DeleteRegKey /ifempty HKCU "Software\Ludix\Launchers"
    DeleteRegKey /ifempty HKCU "Software\Ludix"
  ${EndIf}
!macroend
"##;
    let out = HOOKS
        .replace("@RECORD@", &install_record_key(identifier))
        .replace("@SCHEME@", scheme);
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(out.as_bytes());
    bytes
}

/// Write the overrides file at `path`, plus the NSIS hooks file next to it, which `bundle.windows.nsis.installerHooks`
/// names (absolute). A project whose own `tauri.conf.json` already sets `installerHooks` keeps its hooks: ours is
/// neither written nor named. The hooks' record key comes from the identifier the build uses (the overrides', else
/// the project's own).
pub fn write_overrides(
    path: &Path,
    mut overrides: Value,
    tauri_conf: &Value,
    system: &Value,
) -> std::io::Result<()> {
    if tauri_conf["bundle"]["windows"]["nsis"]["installerHooks"].is_null() {
        let identifier = overrides["identifier"]
            .as_str()
            .or_else(|| tauri_conf["identifier"].as_str())
            .unwrap_or("")
            .to_string();
        let scheme =
            ludix_spec::names::uri_scheme(system["launcher"]["project"].as_str().unwrap_or(""));
        let hooks = path.with_file_name(HOOKS_FILE);
        std::fs::write(&hooks, installer_hooks(&identifier, &scheme))?;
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
    fn hooks_text(bytes: &[u8]) -> String {
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        String::from_utf8(bytes[3..].to_vec()).unwrap()
    }

    #[test]
    fn installer_hooks_carry_the_install_and_clean_up() {
        let text = hooks_text(&installer_hooks(
            "gg.ludix.l.prj-01j0abc",
            "ludix-prj-01j0abc",
        ));
        for m in [
            "!macro NSIS_HOOK_PREINSTALL",
            "!macro NSIS_HOOK_POSTINSTALL",
            "!macro NSIS_HOOK_POSTUNINSTALL",
        ] {
            assert_eq!(text.matches(m).count(), 1, "{m}\n{text}");
        }
        assert!(!text.contains('@'), "a placeholder is left: {text}");
        // the record, under the stable identifier
        assert!(
            text.contains(
                r#"!define LDX_RECORD "Software\Ludix\Launchers\gg.ludix.l.prj-01j0abc""#
            ),
            "{text}"
        );
        assert!(text.contains(r#"WriteRegStr HKCU "${LDX_RECORD}" "InstallDir" $INSTDIR"#));
        assert!(text.contains(r#"WriteRegStr HKCU "${LDX_RECORD}" "ProductName" "${PRODUCTNAME}""#));
        // the fallback for launchers from before the record: the stable link scheme's open command
        assert!(
            text.contains(
                r#"!define LDX_SCHEME_COMMAND "Software\Classes\ludix-prj-01j0abc\shell\open\command""#
            ),
            "{text}"
        );
        // moves only from the default folder for this name and without /D=, and only onto an existing old exe
        assert!(text.contains(r#"${AndIf} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}""#));
        assert!(text.contains(r#"${If} $CmdLineInstallDir == """#));
        assert!(text.contains(r#"${AndIf} ${FileExists} "$LdxOldDir\$LdxOldExe""#));
        assert!(text.contains(r#"!insertmacro CheckIfAppIsRunning "$LdxOldDir\$LdxOldExe""#));
        // Tauri deletes the old exe and moves its shortcuts when the uninstall entry names the old exe
        assert!(text.contains(r#"WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" $LdxOldExe"#));
        assert!(text.contains(
            r#"!insertmacro LdxAimShortcut "$DESKTOP\$R9" "$INSTDIR\${MAINBINARYNAME}.exe""#
        ));
        assert!(text.contains(r#"${IShellLink::SetIconLocation} $0 '(w "${target}", 0)'"#));
        // a rename back (same folder, another exe or name) is carried over too
        assert!(
            text.contains(r#"${ElseIf} $LdxOldExe != "${MAINBINARYNAME}.exe""#),
            "{text}"
        );
        // the scheme fallback only trusts an exe an uninstall entry names
        assert!(
            text.contains("${If} $LdxOldName == \"\"\n        StrCpy $LdxOldDir \"\""),
            "{text}"
        );
        // the record is removed only by its own install's uninstaller
        assert!(text.contains(r#"${If} $R9 == $INSTDIR"#), "{text}");
        // the old uninstall entry goes only when it is this install's; the manufacturer key only when empty
        assert!(text.contains(r#"${If} $R9 == '"$INSTDIR"'"#));
        assert!(
            text.contains(r#"DeleteRegKey /ifempty HKCU "Software\${MANUFACTURER}\$LdxOldName""#)
        );
        assert!(
            !text.contains(r#"DeleteRegKey HKCU "Software\${MANUFACTURER}"#),
            "{text}"
        );
        // uninstall: channel shortcuts by target, whatever game name they carry; never by pattern alone
        assert!(text.contains(r#"FindFirst $R8 $R9 "$DESKTOP\* (*).lnk""#));
        assert!(text.contains(
            r#"!insertmacro IsShortcutTarget "$DESKTOP\$R9" "$INSTDIR\${MAINBINARYNAME}.exe""#
        ));
        assert!(text.contains(r#"DeleteRegKey HKCU "${LDX_RECORD}""#));
        assert_eq!(text.matches("!macro ").count(), 4, "{text}");
        assert_eq!(text.matches("!macroend").count(), 4, "{text}");
        // well formed: every block closed, every label defined once
        let opens = text.matches("${If}").count() + text.matches("${IfNot}").count();
        assert_eq!(opens, text.matches("${EndIf}").count(), "{text}");
        for line in text.lines().map(str::trim) {
            if let Some(label) = line.strip_suffix(':').filter(|l| l.starts_with("ldx_")) {
                assert_eq!(text.matches(&format!("{label}:")).count(), 1, "{label}");
                assert!(
                    text.contains(&format!(" {label}")),
                    "{label} is never jumped to"
                );
            }
        }
    }

    fn resolved(values: Value) -> Resolved {
        Resolved {
            template: json!({}),
            values,
            system: system(&["main"]),
            product_name: String::new(),
            config_path: Default::default(),
            image_paths: Default::default(),
        }
    }

    /// The gap this guards: renaming the server must not make the next build a different app.
    #[test]
    fn renaming_and_rebuilding_keeps_the_install_identity() {
        let conf = json!({ "app": { "windows": [{ "title": "T" }], "security": { "csp": "" } } });
        let build = |name: &str| {
            let mut r = resolved(json!({ "serverName": name }));
            r.product_name = ludix_spec::template::sanitise_product_name(name);
            let o = overrides(&r, &conf, "1.2.0", Some("KEY")).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("ludix.build.json");
            write_overrides(&path, o.clone(), &conf, &r.system).unwrap();
            let hooks = std::fs::read(path.with_file_name(HOOKS_FILE)).unwrap();
            (o, hooks)
        };
        let (before, hooks_before) = build("Aurora Online");
        let (after, hooks_after) = build("Nova: Reborn");

        // identity: the same app for Windows, the updater and links
        for p in [
            "/identifier",
            "/plugins/deep-link/desktop/schemes",
            "/plugins/updater/endpoints",
            "/plugins/updater/pubkey",
            "/bundle/windows/nsis/installMode",
        ] {
            assert_eq!(before.pointer(p), after.pointer(p), "{p}");
            assert!(before.pointer(p).is_some(), "{p}");
        }
        assert_eq!(before["identifier"], "gg.ludix.l.prj-01j0abc");
        // the hooks that carry an install across the rename don't depend on the name at all
        assert_eq!(hooks_before, hooks_after);
        assert!(
            hooks_text(&hooks_after).contains(r"Software\Ludix\Launchers\gg.ludix.l.prj-01j0abc")
        );
        // what players see follows the rename
        assert_eq!(before["productName"], "Aurora Online");
        assert_eq!(after["productName"], "Nova Reborn");
        assert_eq!(after["app"]["windows"][0]["title"], "Nova: Reborn");
        assert_ne!(before["mainBinaryName"], after["mainBinaryName"]);
    }

    #[test]
    fn a_plain_project_records_its_own_identifier() {
        let conf = json!({ "identifier": "com.example.mine", "app": {} });
        let o = plain_overrides(&system(&["a"]), &conf, "1.0.0", None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ludix.build.json");
        write_overrides(&path, o, &conf, &system(&["a"])).unwrap();
        let text = hooks_text(&std::fs::read(path.with_file_name(HOOKS_FILE)).unwrap());
        assert!(
            text.contains(r"Software\Ludix\Launchers\com.example.mine"),
            "{text}"
        );
    }

    #[test]
    fn a_project_with_its_own_hooks_keeps_them() {
        let conf = json!({ "bundle": { "windows": { "nsis": { "installerHooks": "mine.nsh" } } } });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ludix.build.json");
        write_overrides(&path, json!({}), &conf, &system(&["a"])).unwrap();
        assert!(!path.with_file_name(HOOKS_FILE).exists());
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
            "default-src 'self'; img-src 'self' https://c.x http://ludix-media.localhost ludix-media:; \
             media-src 'self' http://ludix-media.localhost ludix-media:; connect-src ipc: http://ipc.localhost"
        );
        let own = narrow_csp("media-src 'self' https://v.x", "https://c.x");
        assert!(
            own.contains("media-src 'self' https://v.x http://ludix-media.localhost ludix-media:;"),
            "{own}"
        );
    }
}
