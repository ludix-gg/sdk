# @ludix/launcher-kit

React UI kit for Ludix launchers, used by the demo launcher and the launcher templates. It runs on
top of `@ludix/sdk` and the native core (`crates/ludix-launcher`, Tauri plugin `ludix-launcher`).
It also holds the template and config checks (`checkTemplate`, `checkConfig`).

## Use

```css
/* src/index.css */
@import "tailwindcss";
@import "@ludix/launcher-kit/styles.css";
```

```tsx
import { applyAccent, core, PlayButton, ProgressBar, SettingsModal, TitleBar, ServerStatus, useGame } from "@ludix/launcher-kit";

const config = await core.config();
applyAccent(config.values.accentColor); // on <html>, so the dialog and select portals get it too
```

- `useGame()` gives the state (`idle | checking | updating | ready | running | error`), the progress and the actions.
- `PlayButton` and `ProgressBar` take the `useGame()` value as `game`.
- `SettingsModal` takes `open`, `onOpenChange`, `config` and `game`.
- Links open in the system browser through the core's `open_url`, which accepts http/https only.
- Every UI string goes through `t(key)`, which is English only in v1.

Peer dependencies: `react`, `react-dom`, `@ludix/sdk`, `@tauri-apps/api`, `@tauri-apps/plugin-dialog`
(for the install folder picker) and `@tauri-apps/plugin-process` (to relaunch after a launcher
self-update). The native core registers every plugin they need, so a template's `main.rs` stays
one line.

## Capability a template must grant

`src-tauri/capabilities/default.json`: this list, and nothing more:

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "core:window:allow-start-dragging",
    "core:window:allow-internal-toggle-maximize",
    "core:window:allow-minimize",
    "core:window:allow-toggle-maximize",
    "core:window:allow-close",
    "ludix-launcher:default",
    "ludix:allow-games",
    "ludix:allow-status",
    "ludix:allow-check",
    "ludix:allow-update",
    "ludix:allow-verify",
    "ludix:allow-repair",
    "ludix:allow-cancel",
    "ludix:allow-launcher-check",
    "ludix:allow-launcher-install",
    "dialog:allow-open",
    "process:allow-restart"
  ]
}
```

| permission | used by |
|---|---|
| `core:default` | SDK state events (`listen`) |
| `core:window:allow-*` above | `TitleBar`: drag, double-click maximise, minimise, maximise, close |
| `ludix-launcher:default` | `config`, `prefs`, `set_prefs`, `play`, `set_install_dir`, `open_url` |
| `ludix:allow-*` above | `useGame` (status, check, update, verify, repair, cancel), install folder (`games`), `useLauncherUpdate` |
| `dialog:allow-open` | Settings → Game → Change (`open({directory: true})`) |
| `process:allow-restart` | relaunch after a launcher self-update |

Never grant these:
- `ludix:allow-launch`: page script could pass game arguments. Play goes through the core, which builds the argv itself.
- `ludix:allow-register`.
- Any `opener:*` permission.
