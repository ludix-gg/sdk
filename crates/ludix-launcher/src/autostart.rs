//! "Start with Windows": the entry is the launcher's path in quotes, under the current user only.
//!
//! tauri-plugin-autostart (through auto-launch) writes the `Run` value as the bare path, so a path with a space
//! (`D:\My Games\...\Launcher.exe`) can make Windows start `D:\My.exe` at login instead. When the launcher runs
//! elevated, it also writes the machine-wide `Run` key, which starts the launcher for every user. After the plugin
//! enables the entry, [`fix`] rewrites it quoted under `HKEY_CURRENT_USER` and removes a machine-wide copy. At start-up
//! it does the same for an entry an earlier version wrote. Elsewhere it does nothing.

use std::path::Path;
use tauri::{AppHandle, Runtime};

/// The `Run` key, under `HKEY_CURRENT_USER` (and `HKEY_LOCAL_MACHINE`).
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The `Run` value for `exe`: its path in quotes.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether a `Run` value starts with a quoted path.
pub fn is_quoted(value: &str) -> bool {
    value.trim_start().starts_with('"')
}

/// Rewrites the launcher's "Start with Windows" entry, if it has one, as [`run_value`] under the current user, and
/// removes a machine-wide copy (possible only while elevated; logged otherwise). Best effort, never fails.
pub fn fix<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(windows)]
    {
        let name = app.package_info().name.clone();
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let machine = reg::get(reg::Root::Machine, RUN_KEY, &name);
        let user = reg::get(reg::Root::User, RUN_KEY, &name);
        if machine.is_none() && user.is_none() {
            return;
        }
        let want = run_value(&exe);
        if user.as_deref() != Some(want.as_str()) {
            if let Err(e) = reg::set(RUN_KEY, &name, &want) {
                log(&format!("writing the start-with-Windows entry: {e}"));
                return;
            }
        }
        if machine.is_some() {
            if let Err(e) = reg::remove(reg::Root::Machine, RUN_KEY, &name) {
                log(&format!(
                    "a start-with-Windows entry for every user remains (removing it needs administrator rights): {e}"
                ));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
fn log(m: &str) {
    tauri_plugin_ludix::diag::log("autostart", m);
}

#[cfg(windows)]
mod reg {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RRF_RT_REG_SZ,
    };

    #[derive(Clone, Copy)]
    pub enum Root {
        User,
        Machine,
    }

    fn hkey(r: Root) -> HKEY {
        match r {
            Root::User => HKEY_CURRENT_USER,
            Root::Machine => HKEY_LOCAL_MACHINE,
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The string value `name` of `<root>\<key>`, or `None`.
    pub fn get(root: Root, key: &str, name: &str) -> Option<String> {
        let (key, name) = (wide(key), wide(name));
        let mut buf = vec![0u16; 4096];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: NUL-terminated key and name; `buf` holds `len` bytes.
        let rc = unsafe {
            RegGetValueW(
                hkey(root),
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return None;
        }
        let n = (len as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    /// Sets the string value `name` of `HKEY_CURRENT_USER\<key>`.
    pub fn set(key: &str, name: &str, value: &str) -> std::io::Result<()> {
        let key = wide(key);
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: NUL-terminated key; `h` is written on success and closed below.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut h,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        let (name, data) = (wide(name), wide(value));
        // SAFETY: `h` is open; `data` is `data.len() * 2` bytes including the NUL.
        let rc = unsafe {
            let rc = RegSetValueExW(
                h,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            );
            RegCloseKey(h);
            rc
        };
        if rc != 0 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        Ok(())
    }

    /// Removes the value `name` of `<root>\<key>`; a missing one is fine.
    pub fn remove(root: Root, key: &str, name: &str) -> std::io::Result<()> {
        let (key, name) = (wide(key), wide(name));
        // SAFETY: NUL-terminated key and name.
        let rc = unsafe { RegDeleteKeyValueW(hkey(root), key.as_ptr(), name.as_ptr()) };
        if rc != 0 && rc != 2 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_quotes_the_path() {
        let exe = Path::new(r"D:\My Games\Aurora Online\Aurora Online.exe");
        assert_eq!(
            run_value(exe),
            r#""D:\My Games\Aurora Online\Aurora Online.exe""#
        );
        assert!(is_quoted(&run_value(exe)));
        assert!(!is_quoted(r"D:\My Games\Aurora Online\Aurora Online.exe "));
    }
}
