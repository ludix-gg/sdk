//! The webview's own right-click menu (Back, Reload, Inspect, …) is a browser's, not a launcher's: release builds
//! turn it off everywhere except where a player types (inputs, text areas, editable content), so pasting still works.
//! An init script rather than WebView2's `AreDefaultContextMenusEnabled`, which would also take the menu from inputs.

/// The init script (`context-menu.js`).
pub const SCRIPT: &str = include_str!("context-menu.js");

/// The script for this build: `None` in a debug build (developers keep Inspect), `Some` in a release build.
pub fn script() -> Option<&'static str> {
    script_for(cfg!(debug_assertions))
}

fn script_for(debug: bool) -> Option<&'static str> {
    (!debug).then_some(SCRIPT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_release_builds_lose_the_menu() {
        assert_eq!(script_for(false), Some(SCRIPT));
        assert_eq!(script_for(true), None);
    }

    #[test]
    fn the_script_keeps_typing_places() {
        assert!(SCRIPT.contains(r#""contextmenu""#));
        assert!(SCRIPT.contains("preventDefault"));
        for kept in ["TEXTAREA", "INPUT", "contenteditable", "isContentEditable"] {
            assert!(SCRIPT.contains(kept), "{kept}");
        }
    }
}
