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
  `play()` checks for a newer release first (3 s at most): if there is one it updates (state `updating`, with
  progress) and then launches; if the check fails it launches the installed version with no error. While `ready`,
  the hook also checks quietly when the window regains focus and every 15 minutes (at most once per 2 minutes per game
  and channel, shared by every hook): a newer release sets `available` and the state `idle` (if the game is running,
  once it exits; `available` is set at once, so a flag such as Realms' rail shows during play). Play reuses a background
  check already in flight, still waiting about 3 s at most in all. `installed` is true once the hook knows the copy is
  installed (it was `ready` or `running`, or an update finished).
- `PlayButton` and `ProgressBar` take the `useGame()` value as `game`; `PlayButton` also takes `disabled` (pass
  `launcher.installing`, so a game update cannot race the launcher's self-install and relaunch). While Play runs the
  button reads STARTING…, or UPDATING… while Play installs a newer release.
- `useLauncherUpdate({ autoInstall: true })` checks for and installs a launcher self-update. Start the game
  update once `settled` (the check is done and no install is running): a failed install is not fatal, it sets
  `installFailed` and `error`. `LauncherUpdateNotice` shows "Updating the launcher to …" while it installs and a
  non-blocking "Launcher update failed · Retry" after a failed install.
- `ServerStatus url={statusUrl}` shows the server status. Inside the launcher it asks the core
  (`core.serverStatus()`, command `server_status`), which GETs the baked `values.statusUrl` (5 s timeout, 64 KB
  cap). For a game's own address (`statusUrl` inside the `perGame` option) also pass `gameId`, and the core reads
  `values.games[gameId].statusUrl`. The endpoint needs no CORS headers and the page no `connect-src` beyond IPC. It must return JSON
  `{"online": true, "players": 123}` (`players` optional). Outside Tauri (a browser preview) it fetches `url`.
- `NewsCards` (no `source`) and `Welcome` show what the launcher's owner published: `useNews()` / `useWelcome()` call
  the core's `news` / `welcome` commands at mount and every 10 minutes (mocks outside Tauri; `NotConfigured` means
  nothing shown). `Welcome` renders Markdown with `SafeMarkdown`: raw HTML dropped, http(s) links only (opened through
  the core), images only from `PublicConfig.cdn`, `dir="auto"`. See `docs/sdk.md` (News and welcome).
- `WelcomeNotice` shows the welcome message as a dialog, once per message, for layouts with no room for `Welcome`;
  `onDone` fires once it is closed or won't show, so the page can open `WhatsNew` after it, never on top.
- `WhatsNew` shows the installed release's notes once ("What's new in 1.5.0"); `ReleaseNotesDialog` shows every
  release's notes (`WhatsNew`'s `onShowAll`).
- Launch-option patterns use one dialect everywhere (`compileLaunchPattern`, `patternDialectProblem`): ASCII, `\w
  \d \s` ASCII classes, no nested `[` or `&&`/`--`/`~~` in a class, counts at most 1000, lengths in code points.
- `SettingsModal` takes `open`, `onOpenChange`, `config` and `game`.
- Private channels (invite links): `useChannels(gameId)` with `useGame(id, channels.channel)`, `ChannelPicker` (`size`
  `standard` / `compact` / `mini`; nothing with one channel), `UnlockedNotice`, `ChannelInstallNotice` and
  `AccessEndedNotice` as dialogs; `ChannelAccessSection` is already in Settings → Game. See `docs/sdk.md` (Private
  channels in the page). The browser mock's `invited` scenario shows them.
- Links open in the system browser through the core's `open_url`, which accepts http/https only.
- Every UI string goes through `t(key, vars)`, in English, Hebrew, Spanish or Portuguese (Brazil) (`LANGUAGES`; the
  non-English tables await native-speaker review). Call `useLauncherLanguage(fallback)` once at the page's root, with
  the template's `language` option: it shows the player's stored choice, else the first system language the kit has
  (`navigator.languages`; `es-MX` → `es`, `iw` → `he`, `pt-PT` → `pt-BR`), else `fallback`, else English, and sets
  `<html lang dir>`. Re-render with `useLanguage()` where the root doesn't. The Settings picker lists "System default
  (…)" first and switches at once.
- Right to left (Hebrew): use logical utilities (`ms-`, `pe-`, `start-`, `end-`, `border-s`, `text-start`) and `rtl:`
  variants where there is none (`rtl:bg-linear-to-l`, `rtl:-scale-x-100` on arrows). `node
  scripts/check-logical-css.mjs <folders>` fails on physical ones (also exported as
  `@ludix/launcher-kit/scripts/check-logical-css.mjs`, `checkDirs`). Put `dir="auto"` on the customer's own text, on an
  inline element so the block keeps the layout's alignment. `ltr(text)` keeps a version or size in order inside a
  right-to-left sentence; the kit's own sizes, speeds and dates already follow the language with Latin digits.
- Previews: `setPreviewLanguage(id)` shows a language without saving it (the editor's `language`, the embed's
  `?lang=` and `language` message).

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
| `ludix-launcher:default` | `config`, `prefs`, `set_prefs`, `play`, `set_install_dir`, `open_url`, `server_status`, `news`, `welcome`, release notes, and the private-channel commands (`access_status`, `set_channel`, `forget_access`, `channel_install_info`, `set_channel_dir`, `remove_channel`, `create_channel_shortcut`, `take_channel_notices`), and the private-game ones (`leave_game`, `kept_files`, `remove_kept_files`) |
| `ludix:allow-*` above | `useGame` (status, check, update, verify, repair, cancel), install folder (`games`), `useLauncherUpdate` |
| `dialog:allow-open` | Settings → Game → Change, and Change folder in `ChannelInstallNotice` (`open({directory: true})`) |
| `process:allow-restart` | relaunch after a launcher self-update |

Never grant these:
- `ludix:allow-launch`: page script could pass game arguments. Play goes through the core, which builds the argv itself.
- `ludix:allow-register`.
- Any `opener:*` permission.
