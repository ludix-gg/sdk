// Release launchers: no browser right-click menu (Back, Reload, Inspect, …), except where a player types or copies
// text (inputs, text areas, editable content), so pasting an invite code still works. A page's own contextmenu
// handlers still run. Installed by tauri-plugin-ludix (`context_menu::script`), not in debug builds.
(function () {
  if (window.__ludixNoContextMenu) return;
  window.__ludixNoContextMenu = true;
  var TYPING = ["", "text", "search", "url", "tel", "email", "password", "number"];
  function typing(el) {
    if (!el || el.nodeType !== 1) return false;
    if (el.isContentEditable) return true;
    if (el.closest && el.closest('[contenteditable]:not([contenteditable="false"])')) return true;
    if (el.tagName === "TEXTAREA") return !el.disabled;
    if (el.tagName === "INPUT") {
      return !el.disabled && TYPING.indexOf((el.getAttribute("type") || "").toLowerCase()) >= 0;
    }
    return false;
  }
  window.addEventListener(
    "contextmenu",
    function (e) {
      var target = e.composedPath ? e.composedPath()[0] : e.target;
      if (target && target.nodeType === 3) target = target.parentElement;
      if (!typing(target)) e.preventDefault();
    },
    true,
  );
})();
