# Ludix launcher SDK

> The API reference under [`docs/sdk/api/`](sdk/api/README.md) is generated, see [API reference](#api-reference).

The SDK lets a Tauri v2 app act as a launcher for one or more Ludix-hosted games: update, verify, repair and launch
games, and update the launcher itself. It has three parts:

| Part | Where | What it is |
| --- | --- | --- |
| `tauri-plugin-ludix` | `crates/tauri-plugin-ludix` | Rust plugin wrapping `ludix-core`. Owns all file and process access. |
| `@ludix/sdk` | `packages/sdk` | Typed JavaScript API over the plugin commands. Depends only on `@tauri-apps/api`. |
| Demo launcher | `examples/demo-launcher` | Two-game launcher with launcher self-update, built on the launcher core (`crates/ludix-launcher`) and `@ludix/launcher-kit`. |

Platforms: Windows is first-class. CI builds and tests on Linux; the end-to-end test runs on Windows and Linux.
macOS is expected to build but is not tested yet.

## Install

Rust, in `src-tauri/Cargo.toml` (the crates are on crates.io):

```toml
[dependencies]
tauri-plugin-ludix = "0.6"
tauri-plugin-updater = "2"   # needed for launcher self-update
tauri-plugin-process = "2"   # needed for relaunch() after a launcher update
```

Register the plugins:

```rust
tauri::Builder::default()
    .plugin(tauri_plugin_ludix::init())            // reads plugins.ludix from tauri.conf.json
    .plugin(tauri_plugin_updater::Builder::new().build())
    .plugin(tauri_plugin_process::init())
    .run(tauri::generate_context!())
    .expect("error while running the launcher");
```

JavaScript, in the page project:

```sh
pnpm add @ludix/sdk @tauri-apps/api @tauri-apps/plugin-process
```

Permissions, in `src-tauri/capabilities/default.json`:

```json
{
  "identifier": "default",
  "windows": ["main"],
  "permissions": ["core:default", "ludix:default", "ludix:allow-launch", "process:allow-restart"]
}
```

`ludix:default` contains every command except `allow-launch` and `allow-register` (see
[Security notes](#security-notes)). Grant `ludix:allow-launch` only if the page itself starts games. A launcher on the
launcher core never grants it, because its `play` builds the argv natively (see [Building on the launcher core](#building-on-the-launcher-core)).
`process:allow-restart` is only needed for `relaunch()` after a launcher update.

Minimal use:

```ts
import { game, launcher } from "@ludix/sdk";
import { relaunch } from "@tauri-apps/plugin-process";

const g = game("main");
const check = await g.check();
if (check.status === "updateAvailable") {
  await g.update((e) => {
    if (e.event === "progress") console.log(e.data.doneBytes, "/", e.data.totalBytes);
  });
}
await g.launch();

if (await launcher.install()) await relaunch(); // false: no launcher update, do not relaunch
```

## Configuration reference

Everything lives under `plugins.ludix` in `tauri.conf.json`. The config is bundled with the app and cannot be changed
by page script. Keys are camelCase. Unknown keys are ignored, so check spelling; a missing required key makes the
plugin fail to start.

### `plugins.ludix`

| Field | Type | Required | Default | Notes |
| --- | --- | --- | --- | --- |
| `cdn` | URL string | yes | | Base URL of the Ludix CDN, for example `https://cdn.ludix.gg`. Used for game data and the launcher updater endpoint. |
| `launcher` | object | no | none | Enables launcher self-update. Without it, `launcher.check` / `launcher.install` reject with `NotConfigured`. |
| `games` | array of game objects | no | `[]` | The games this launcher manages. |

### `plugins.ludix.launcher`

| Field | Type | Required | Default | Notes |
| --- | --- | --- | --- | --- |
| `project` | string | yes | | Project id that holds the launcher releases (`prj_...`). |
| `channel` | string | no | `"live"` | Release channel. |

The updater endpoint is exactly `{cdn}/p/{launcher.project}/launcher/{launcher.channel}.json`. The minisign public key
is **not** part of `plugins.ludix`: Tauri requires it in the app's own `plugins.updater.pubkey`. Release builds only
accept `https` endpoints; use `plugins.updater.dangerousInsecureTransportProtocol: true` solely for local testing, and
never ship it.

### `plugins.ludix.games[]`

| Field | Type | Required | Default | Notes |
| --- | --- | --- | --- | --- |
| `id` | string | yes | | Id used by the JS API (`game("main")`). Unique per launcher. |
| `project` | string | yes | | Ludix project id of the game (`prj_...`). |
| `publicKey` | string | yes | | Base64 ed25519 public key of the project. Releases are verified against it (`BadSignature` on mismatch). |
| `channel` | string | no | `"live"` | Release channel to follow. |
| `installDir` | string | yes | | Where the game is installed, see [installDir](#installdir). |
| `system` | string | no | the best build for this computer | `"windows"` installs the Windows build on every system, for a game that runs through Wine or ships its Linux files in that build. No other value is accepted. |
| `launch` | object | no | none | Without it the game can be updated but not launched (`GameInfo.launchable` is false and `launch` rejects with `Invalid`). |

### `plugins.ludix.games[].launch`

| Field | Type | Required | Default | Notes |
| --- | --- | --- | --- | --- |
| `exe` | string | yes | | Executable path, relative to `installDir` or absolute. Must resolve inside `installDir`. On Windows it must be a `.exe`. On a Mac it may be an `.app`: the program its `Info.plist` names is started directly. |
| `args` | string array | no | `[]` | Fixed arguments, always passed. |
| `allowExtraArgs` | boolean | no | `false` | If true, JS may append arguments per launch via `game.launch(extraArgs)`. If false, extra args are rejected. |
| `cwd` | string | no | the folder containing `exe` | Working directory; must also resolve inside `installDir`. For an `.app` the default is the folder the app is in. |
| `systems` | object | no | none | What differs on `windows`, `macos` or `linux`: any of `exe`, `args`, `cwd` and `installDir`. What is left out comes from `launch` and the game itself. |

```json
"installDir": "game",
"launch": {
  "exe": "Game.exe",
  "args": ["-online"],
  "systems": {
    "macos": { "exe": "Game.app" },
    "linux": { "exe": "game.x86_64", "args": ["-online", "-vulkan"] }
  }
}
```

### installDir

- Relative: resolved against the folder of the launcher executable (private-server launchers usually live in the game
  folder, so `"."` is common). A launcher that runs from a Mac app, an AppImage or a Linux package can't keep a game
  next to itself: there it is resolved against `games` in Tauri's local data directory. Under `/usr` and `/opt`, a
  folder the player may write to is not a package's, and the game stays next to the launcher.
- Absolute: allowed.
- `{appData}` / `{localData}` prefix: resolved to Tauri's app data / local data directories, for example
  `{localData}/games/alpha`. Any other `{...}` prefix is an `Invalid` error.

`launch.exe` and `launch.cwd` are canonicalised (symlinks and junctions resolved) and must stay inside the canonical
install dir. The check is repeated at launch time, so a link planted after startup does not help.

Two games may share or nest install dirs, but their operations are serialised: while one has an operation in flight the
other is refused with `Busy`, or with `GameRunning` if the other game is running.

### Example

```json
{
  "plugins": {
    "ludix": {
      "cdn": "https://cdn.ludix.gg",
      "launcher": { "project": "prj_launcher", "channel": "live" },
      "games": [
        {
          "id": "main",
          "project": "prj_game",
          "publicKey": "<base64 ed25519>",
          "channel": "live",
          "installDir": ".",
          "launch": { "exe": "main.exe", "args": ["connect", "/ip"], "allowExtraArgs": false, "cwd": "." }
        }
      ]
    },
    "updater": { "pubkey": "<contents of your tauri signer public key>" }
  }
}
```

### Registering games from Rust

Host code can add games at runtime, for example from a branding file the launcher reads at startup:

```rust
use tauri_plugin_ludix::{config::GameConfig, LudixExt};
app.ludix().register(game_config)?;
```

`register` takes the same `GameConfig` struct as the JSON config and applies the same validation.

## Behaviour

### States

A game is in one of `idle | checking | updating | running`; `ludix://game-state` fires on each change (`game.onState`).

- While `running`: `check` and `verify` are allowed (the state stays `running`); `update` and `repair` reject with
  `GameRunning`.
- `launch` while an `update`, `repair` or `verify` is in flight or the game is running rejects with `Busy`. A `check` in flight does not hold it back: the state shows `running` and stays so when the check ends.
- `verify` shows as `updating` while it runs.
- Operations on different games run concurrently; operations on one game are serialised.
- The running game is not tracked across a launcher restart, and there is no kill/stop command in v1.

### Updating, verifying, repairing

- `update(onEvent)` streams `checking`, then either `done` or `planned`, `progress`*, `deleting`*, `done`. `progress` is
  throttled to at most 10 per second.
- `repair` always reports `updated`: it is a full re-verify, even if nothing changed.
- `verify` on a never-synced install creates `.ludix/lock` but writes no game files.
- `cancel()` is a no-op if nothing is running, only targets the operation in flight, and a cancel issued just before
  an operation starts can be missed. A cancelled operation rejects with `Cancelled`, leaves the install consistent (no
  `.part` files), and the next `update` resumes.
- A game with no build this computer can run gives `{ status: "noBuild", reason, system, installed }` from `check`,
  `update`, `repair` and `verify`. Nothing is downloaded or deleted. `reason` is `"notOffered"`, `"otherProcessor"` when
  there is a build for this system but not for this processor, or `"needsRosetta"` when the only Mac build is for Intel
  and the Mac has no Rosetta. When `installed` is true, a copy from before that this computer can run is there, and
  `launch` still starts it. `useGame` in the kit shows the message, or keeps such a copy playable.
- Event unions are open: ignore unknown `event` kinds and statuses.
- Rust host code that calls the plugin directly must not drop an update future mid-flight to cancel it. Use `cancel`.

### Launching

- `launch()` resolves with nothing in JS (the pid is available from the Rust `launch`). The `onExit` callback receives
  the exit code. The code is `null` when the process was killed by a Unix signal, and can be negative on Windows
  (an NTSTATUS, for example `-1073741819` after a crash).
- Arguments are passed as an argv vector, never through a shell. `launch.exe` is never run through `cmd`.
- Linux: a launcher running from an AppImage starts the game without the image's own variables and library folders, so
  the game loads the system's libraries and not the launcher's.
- Unix: a Windows build carries no permission bits, so before spawning the plugin adds the user execute bit (and group/other
  execute where they can read) to `launch.exe` if it is missing.
- The JS SDK has no `register` wrapper. Callers granted `ludix:allow-register` use
  `invoke("plugin:ludix|register", { game })`, where `game` is a game config object.
- Windows: `launch.exe` must have the `.exe` extension; `.bat`, `.cmd`, `.com` and extensionless files are refused.

### Channels

- `game(id)` acts on the game's configured `channel` (the default one) in its `installDir`, exactly as before.
  `game(id, "beta")` acts on another channel: every command (`status`, `check`, `update`, `verify`, `repair`,
  `cancel`, `launch`) passes `channel`, and that channel is installed in its own folder.
- A channel's folder is the sibling `<installDir> (<channel>)`, e.g. `…\Aurora Online` and `…\Aurora Online (beta)`,
  unless the host set one (Rust `Ludix::set_channel_dir`; `ludix-launcher` uses the channel's display label or the
  player's choice). When `installDir` is a drive root there is no sibling and the channel's operations reject with
  `Invalid` until a folder is set. A channel folder never equals, contains or sits inside `installDir`.
- Each channel has its own state: live and Beta can update, verify and run at the same time. Folders of any two
  games or channels that nest conflict like games sharing a folder (`Busy` / `GameRunning`).
- Events of another channel carry `channel`: `{ "gameId": "main", "channel": "beta", "state": "updating" }`; the default
  channel's events never do. So pass the channel to `game()` only for a non-default channel.
- An update of a non-default channel copies files it shares with the default channel's install instead of
  downloading them. Rust hosts can give a channel its own fetcher with `Ludix::set_remote` (private channels).

### Launcher self-update

- `launcher.check()` returns `{ available, version?, notes? }`.
- `launcher.install(onProgress)` resolves `true` if an update was installed and `false` if none was available. The SDK
  never relaunches: call `relaunch()` from `@tauri-apps/plugin-process` only when it resolved `true`. On Windows the
  installer may end the process before the promise resolves.
- The host app must register `tauri_plugin_updater` and set `plugins.updater.pubkey`. If the updater plugin is not
  registered, launcher calls reject with `NotConfigured` and one panic line is printed to stderr (this needs
  `panic = "unwind"`; hosts built with `panic = "abort"` must register the updater).
- A second `install` while one runs rejects with `Busy` ("launcher update in progress"). `install` also rejects with
  `Busy` while any game has an update, repair or verify in flight, because the installer may end the process. A running
  game does not block it.

### Right-click menu

In a release build the plugin turns off the webview's own right-click menu (Back, Reload, Inspect, …) with an init
script: the menu stays in text fields, text areas and editable content, so players can still paste. Debug builds
(`tauri dev`) keep it everywhere. A page's own `contextmenu` handlers still run.

### Log file

A release launcher has no console, so the plugin writes its own log: `launcher.log` in the app's log folder, on
Windows `%LOCALAPPDATA%\<identifier>\logs\launcher.log` (the identifier is `gg.ludix.l.<launcher project>` for
`ldx launcher build` launchers). Players can send it to the server's team.

- Each line: `<UTC time> <launcher version> [<area>] <message>`, areas `start`, `channels`, `update`, `launch`,
  `self-update`, `settings`. The first line of each run names the identifier, the launcher channel and the API and
  CDN hosts.
- Failed checks, updates, repairs, verifies, launches and launcher updates are logged (a cancel is not), as are the
  private-channel and start-up problems that used to go to stderr.
- At 1 MB the file becomes `launcher.1.log` (replacing the previous one) and a new one starts.
- Never logged: URL query strings, the value of a ticket, code, invite, credential, token, password, device id or
  device hash, a `Bearer` token, or any run of 32+ letters and digits (a hash or key).
- Logging never gets in the way: a line that can't be written is dropped, and a log that can't be moved aside
  keeps growing. Release builds only: a debug build (`tauri dev`) prints each line on stderr and writes no file.
  Rust code can add lines with `tauri_plugin_ludix::diag::log(area, message)`.

### Errors

Every rejection is a `LudixError` with a stable `kind`:

| `kind` | Meaning |
| --- | --- |
| `NotConfigured` | Unknown game id, or launcher self-update not configured / updater not registered. |
| `GameRunning` | `update` or `repair` while the game is running. |
| `Busy` | Another operation holds the game or install dir, `launch` during an update, repair or verify, or a launcher update in progress. |
| `Cancelled` | The operation was cancelled with `cancel()`. |
| `Network` | CDN or API unreachable, bad response, or a refusal worth retrying later (too many requests); a server refusal carries its plain-text message. The message is for the player; an address that couldn't be reached is in the launcher log. |
| `BadSignature` | A release or the launcher update failed signature verification. |
| `Damaged` | A downloaded file's content isn't what the release lists. Trying again can work. The message is for the player. Up to SDK 0.6.0 this was `BadSignature`. |
| `FileLocked` | A file could not be replaced because it is in use. |
| `DiskFull` | Out of disk space. |
| `Io` | Other file system error. |
| `Invalid` | Bad configuration or arguments (a path outside the install dir, extra args not allowed, or launching a game with no `launch` spec). |
| `AccessEnded` | A private channel the server no longer lets this computer get (invite revoked or ended, computer removed). The message is for the player ("Your Beta access has ended."). |
| `Unavailable` | The game or channel has no release on the server right now (never published, or taken away). The message is for the player; what was missing is in the launcher log. Up to SDK 0.6.0 this was `Network`. |

## Security notes

**Why games are declared in config.** The web view is the least trusted part of a Tauri app: it renders web content
and can be affected by XSS. If JS could pass an install dir or an executable to the plugin, a compromised page could
make the plugin write files anywhere or run any program. So the plugin never takes paths from JS. Games (id, project,
key, install dir, executable) are declared in `plugins.ludix`, which is bundled with the app and not changeable by page
script; JS only refers to a game by id.

What JS can and cannot do with `ludix:default` (plus `ludix:allow-launch` where noted):

- It can update, verify, repair and cancel the configured games, and check/install launcher updates.
- With `ludix:allow-launch` it can also launch them. That permission is not in `ludix:default`: for a game with
  `allowExtraArgs: true` it gives page script control over the extra argv, so grant it only when the page should
  start games itself. Launchers built on `ludix-launcher` never grant it; their core builds argv natively.
- It can never write outside a configured install dir or execute a file outside it. `launch.exe` and `launch.cwd` are
  canonicalised (symlinks and junctions resolved) and re-checked at launch time.
- It can add extra launch arguments only for games with `allowExtraArgs: true`. Arguments are passed as argv, never
  to a shell.
- On Windows only real `.exe` files launch.
- Releases are verified against the game's `publicKey`; launcher updates against `plugins.updater.pubkey`.

**`ludix:allow-register`.** This permission lets JS register any game, including an absolute `installDir`, and so
defeats the model above. It is deliberately not part of `ludix:default`. Grant it only if the page is fully trusted
(bundled, no remote content, no user-supplied HTML). Prefer registering from Rust with `app.ludix().register(...)`.

Keep the capability's `windows` list tight, and set a strict CSP (see the demo's `tauri.conf.json`).

## API reference

The reference is generated from the TypeScript types with TypeDoc and `typedoc-plugin-markdown`:
[`docs/sdk/api/README.md`](sdk/api/README.md).

```sh
pnpm --filter @ludix/sdk docs         # regenerate docs/sdk/api (commit the result)
pnpm --filter @ludix/sdk docs:check   # CI: regenerate to a temp dir and fail if the committed output is stale
```

The generator lives in `tools/sdk-docs`. It is a separate private package because TypeDoc needs the JavaScript
TypeScript compiler (6.x at most), while the rest of the repo type-checks with TypeScript 7.

## Building on the launcher core

Most launchers do not need to wire the plugin by hand. Two shared pieces do it for you, and the demo launcher and
the Ludix launcher templates are built on them:

| Part | Where | What it is |
| --- | --- | --- |
| `ludix-launcher` | `crates/ludix-launcher` | Native core. Reads a baked `launcher.config.json`, registers the games and the plugins a launcher needs, and exposes the launcher's own commands. |
| `@ludix/launcher-kit` | `packages/launcher-kit` | React UI kit: hooks (`useGame`, `useLauncherUpdate`, `usePrefs`), the title bar, Play button, progress bar, settings modal, links, server status and news cards. See its [README](../packages/launcher-kit/README.md). |

**Native side.** The whole app crate is one call:

```rust
// src-tauri/src/lib.rs (or main.rs)
pub fn run() {
    ludix_launcher::run(tauri::generate_context!(), include_str!("../launcher.config.json"));
}
```

### Native start-up splash

On Windows a launcher can show its splash picture natively, the moment it starts, instead of after WebView2 and the
page have loaded (about 0.8 s sooner on a fast PC, more on a slow one). The template opts in three ways:

1. Its build script adds `"splash": { "image": "src/generated/assets/splashImage.png", "style": "floating" | "window",
   "background": "#rrggbb", "minMs": 2000, "radius": 12 }` to the baked config, and writes an empty `src-tauri/splash.png`.
   `ldx launcher build` then replaces that file with the picture (png, jpeg or webp), fitted in 1280×800, as RGBA PNG.
2. Its main window starts hidden: `"visible": false` in `tauri.conf.json`.
3. It calls `ludix_launcher::run_with_splash(tauri::generate_context!(), include_str!("../launcher.config.json"),
   include_bytes!("../splash.png"))` instead of `run`.

`floating` is the picture alone, see-through where it is, fitted in 640×400 logical pixels; `window` is a window the
size of the main window filled with `background`, the picture in 70% × 60% of it, corners rounded by `radius` (logical pixels; 8 matches a rounded launcher window, which Windows 11 rounds
itself; 0 or none: square; not on Windows 10, which rounds neither). It opens where the main window will: over its saved place and size (the player may have moved or
resized it), else in the middle of the primary monitor, scaled for that monitor. The core restores the main window's
saved state without its visibility, so a hidden main window stays hidden until the hand-over. Without a picture, outside Windows, or in a dev build
(`splash.png` empty) there is no native splash and the core shows the main window at once. With one, the kit's
`<Splash>` renders nothing and calls `app_ready` once its `ready` is true; the core then shows the main window (not
before `minMs` since the start) and fades the splash out. If the page never calls it, the window shows after 15 s.

`run` parses and checks the baked config. Bad JSON or a bad launch option exits before any window opens, with the
error on stderr and, on Windows, in a message box (a release launcher has no console); so does any other start-up
failure. Run the same check at build time with `cargo run --release -p ludix-launcher --bin ludix-config-check --
<launcher.config.json>` (exit 1 lists every problem as `<pointer>: <message>`): the template build does. It registers `tauri-plugin-ludix` with every game, plus the updater (with the baked minisign key, if any),
process, autostart, window-state, opener and dialog plugins and its own `ludix-launcher` plugin. The core's commands are:

| Command | What it does |
| --- | --- |
| `config` | The public part of the config: `values`, launch-option definitions, game ids and the launcher version. Never the keys. |
| `prefs` / `set_prefs` | The player's saved preferences (launch-option choices per game in `gameChoices`, close on Play, language, start with Windows), validated and stored in the app-data folder. An old `choices` map is read as the first game's. |
| `play` | Launch a game (default: the first) with an argv built natively from that game's launch options and its saved choices. |
| `set_install_dir` | Point a game at a folder the player chose, remembered across starts. |
| `open_url` | Open an http(s) URL in the system browser. |
| `server_status` | GET the baked `values.statusUrl`, or with `gameId` that game's own `values.games[<id>].statusUrl` (5 s timeout, 64 KB cap), and return `{online, players?}`. `NotConfigured` when there is none (a game never falls back to the launcher's). The page passes no URL; the endpoint needs no CORS headers, and the page's CSP `connect-src` stays at IPC. |
| `news` | GET `{cdn}/p/{project}/news.json` (`project`: the launcher's, or with `gameId` that game's) (5 s timeout, 64 KB cap) and return `{updatedAt, posts: [{id, title, date, url?, image?}]}`: at most 20 posts, `url` http(s) only, `image` only when under the baked CDN. `NotConfigured` when nothing is published. |
| `welcome` | GET `{cdn}/p/{project}/welcome.json` (launcher or per game, like `news`) (5 s timeout, 128 KB cap) and return `{updatedAt, markdown}`. `NotConfigured` when nothing is published. |
| `release_notes` | GET a game's `{cdn}/p/{game project}/notes/{game channel}.json` (5 s timeout, 2 MB cap) and return `{updatedAt, channel, releases: [{releaseId, version, publishedAt, markdown}]}`, newest first. Optional `gameId` (default: the first game). |
| `unseen_release_notes` | The installed release's notes entry when the player has not been shown it, else `null`. A fresh install records the installed release silently. |
| `mark_release_notes_seen` | Remember `releaseId` as shown for the game's channel (`release-notes-seen.json` in the app-data folder). |
| `access_status` | Private channels: every game's channels after a fresh `/access` call (the last known ones offline): `[{game, selected, offline, channels: [{name, label, default, unlocked, installed}]}]`. `[]` without `system.api`. |
| `set_channel` | Select a game's channel (`gameId`, `channel`): the default one or an unlocked one. Saved as `selectedChannels`. |
| `forget_access` | "Leave Beta" (`gameId`, `channel`): every invite that opens the channel leaves (`DELETE /play/v1/device`) and is forgotten. Files stay. |
| `channel_install_info` | A channel's folder, whether it is installed, the download it needs and the free space on its drive: `{dir, needsChoice, installed, installedBytes, neededBytes, noBuild?, freeBytes, drive}`. |
| `set_channel_dir` | The player's folder for a channel other than the default one (`gameId`, `channel`, `dir`), remembered in `channelDirs`: `{dir}`. |
| `remove_channel` | "Remove Beta from this computer": the channel's managed files, `.ludix/` and the folder if it is then empty: `{leftFiles}`. Never the default channel, never live's files. |
| `create_channel_shortcut` | "<Game> (<Label>).lnk" on the desktop, starting the launcher with `--channel <name>` (and `--game <id>` with several games). Windows only. |
| `take_channel_notices` | The channel events sent before the page first asked (`[{type, ...payload}]`); from then on they are only emitted. |

**Private channels** (only when the baked config has `system.api`). An invite link opens
`ludix-<launcher project id>://unlock?t=<ticket>&game=<project id>&channel=<name>`; the launcher registers that scheme for
the current user at each start, and a second start hands its arguments (the link, `--channel`, `--game`) to the
running launcher, which comes to the front (`tauri-plugin-single-instance`). The launcher redeems the ticket, stores
the credential (with DPAPI on Windows, in a file only the user can read on Mac and Linux), selects the channel and emits `ludix://unlocked` `{game, channel, label}`, or
`ludix://unlock-failed` `{message}`. A channel whose access ends goes back to live with `ludix://access-ended`
`{game, channel, label, installedBytes}`; its files stay until the player removes them, and Play, updates, checks and `channel_install_info` of it
fail with `AccessEnded`. A private channel is only ever read through the API with its
credential, never from the CDN: without access it is refused before any request (also after a restart). An unlocked channel the studio made public again (`private: false` in the access answer; a missing flag means private) is read from the public CDN like the default channel, without the credential, after the same access check. `--channel <name>` for a channel that isn't unlocked opens live and emits
`ludix://channel-locked` `{game, channel, message}`; for an unlocked one sent to a running launcher (a desktop
shortcut) it selects it and emits `ludix://channel-selected` `{game, channel}` (not kept for the page: its first
`access_status` has the selection). Other channels install next to live, in `<live folder> (<Label>)`. A folder
saved in `channelDirs` that can't be used any more (it now overlaps live, say) is never swapped for another: the
channel waits for the player's choice (`needsChoice`). Technical failures of the channel commands, and of
`check`/`update`/`repair`/`verify`/`launch` on a private channel, reach the player as "Something went wrong on our
side. Try again." (the detail is logged); `Busy`, `GameRunning` and `AccessEnded` keep their kinds. Without
`system.api` none of this runs and the launcher starts as before.

**Scheme registration** (ruling R14). The launcher writes the scheme under `HKCU\Software\Classes` at every start,
pointing at its own exe. The installer's registration at install and its removal at uninstall come from
`ldx launcher build` (templates 1.2.0, Part E); until then the scheme exists only after the launcher's first start,
and uninstalling does not remove it.

The app crate's `Cargo.toml` depends on `ludix-launcher` and also, directly, on `tauri-plugin-ludix`,
`tauri-plugin-dialog` and `tauri-plugin-process`. `tauri-build` only checks a capability against the permissions of
direct dependencies. It also needs `serde_json`, because `tauri::generate_context!` expands to code that uses it.
See `examples/demo-launcher/src-tauri/Cargo.toml`.

**The baked config** (`src-tauri/launcher.config.json`, shape in `spec/config.schema.json`):

```json
{
  "values": {},
  "system": {
    "cdn": "https://cdn.ludix.gg",
    "games": [
      { "id": "alpha", "project": "prj_…", "publicKey": "…", "channel": "live",
        "exe": "game.exe", "installDir": "{localData}/games/alpha" }
    ],
    "launcher": { "project": "prj_…", "channel": "live" },
    "updaterPubkey": "…"
  },
  "launchOptions": [],
  "gameLaunchOptions": {}
}
```

- `system.games` is an array, so one launcher can serve several games. `installDir` takes the forms described under
  [installDir](#installdir).
- A game may have `systems`, with what differs on `windows`, `macos` or `linux`: any of `exe` (on a Mac, an `.app`),
  `args` and `installDir`. What is left out comes from the game itself.
- A game may have `system: "windows"`: its Windows build is installed on every system, for a game that runs through Wine
  or ships its Linux files in that build. Left out, the best build for the player's computer is installed. No other
  value is accepted.
- `values` holds a template's branding (server name, accent colour, links and so on). The page reads it through
  `config`.
- `launchOptions` (at most 10) are checkbox, select or text options for the first game. The player picks values in
  Settings, and `play` turns the saved choices into arguments.
- `splash` (optional, the template build script writes it) sets up the native start-up splash; see
  [Native start-up splash](#native-start-up-splash).
- `gameLaunchOptions` (game id → at most 10 options each) gives games their own launch options; a template with a
  `perGame` option bakes them from `values.games[<id>].launchOptions`. A game's options are its entry here, else
  `launchOptions` for the first game, else none (`launchOptionsFor(config, id)` in the kit). Not both at once.
- Every game's `project` and `channel` match `^[A-Za-z0-9_-]+$`.
- A game may have `args` (at most 20 fixed arguments of 1-200 characters, no control characters) and `registryKey`
  (a key under `HKCU\Software`, 1-4 parts, not starting with `Classes`, `Microsoft`, `Policies`, `Wow6432Node` or
  `Ludix`). An arg may hold `{option-id}` placeholders naming one of that game's launch options; `{{` and `}}` are
  literal braces. `play` builds the argv as the fixed args with placeholders filled, then each option's own args
  (`argsOn`/`argsOff`, a choice's `args`, a text option's `argTemplate`). An arg that is only a placeholder and fills
  to `""` is dropped.
- A game may have `launchVars` (at most 20 `{key, default}`; a key is 1-64 letters, digits, underscores or hyphens
  starting with a letter, a default at most 200 characters with no control characters). An arg may hold `{channel.<key>}`
  naming one of them: `play` fills it with the selected channel's value (set per channel on the server, so changing
  it needs no rebuild), or with `default` when the channel has no value, its value is invalid, or none is known yet.
  Values go in as separate argv elements, never through a shell.
  Public channels' values come from `{cdn}/p/{project}/launch-values.json` (`{"channels": {"<name>": {"<key>":
  "<value>"}}}`), fetched at Play within 2 s and cached in `launch-values.json` next to `prefs.json` (unreachable: the
  cached file; 404: none). A private channel's values come only with its `/access` or `/redeem` answer
  (`launchValues`), kept with the access and deleted with it.
- A setting's value: select, the choice's `value` or else its id; checkbox, `valueOn`/`valueOff` (both or neither)
  or else `1`/`0`; text, the typed value.
- Any launch option may have `target`: `{"kind": "ini", "file", "section", "key"}`, `{"kind": "json", "file",
  "pointer"}` or `{"kind": "registry", "name"}`. Just before launch `play` writes each target: files are
  release-file paths inside the install folder (no `..`, no reparse points on the way; folders are created; the file
  is replaced atomically; 1 MiB cap), and a registry value goes under the game's `registryKey` (a checkbox without
  `valueOn`/`valueOff` writes a DWORD). INI files are edited as bytes, so any ASCII-based code page works, keeping the BOM, each line's end, comments and key spelling. JSON files
  are rewritten pretty-printed with keys sorted. Writes run once the launch is admitted (nothing else runs on the install folder and the exe is there), so a refused launch writes nothing; a failed write stops the launch with the option's label in the
  error. Outside Windows registry targets are skipped, and so are files inside an `.app` on a Mac, where a write would
  break the app's signature. The option's arguments still apply; an option left with nothing to do there isn't shown.
  The page never sees `target` (`PublicConfig` strips it). Rules and messages: `spec/templates/README.md` and
  `spec/vectors/targets.json`.
  A text option's `pattern` is ASCII and is read the same way by the core (Rust `regex`, ASCII mode), Python
  `re.ASCII` and JavaScript without the `u` flag: see `spec/templates/README.md`.
- `template` (`{id, version}`) is set by template builds. A plain launcher such as the demo leaves it out.
- `updaterPubkey` is optional. Without it, the updater uses `plugins.updater.pubkey` from `tauri.conf.json`, which the
  updater plugin needs in any case. Never set `plugins.updater.dangerousInsecureTransportProtocol` in a shipped config.

**Capability.** Grant exactly the list in the launcher-kit README (also in the `ludix-launcher` crate docs). It
includes `ludix-launcher:default`, the plugin's commands one by one, and the window, dialog and restart permissions
the kit uses. Do **not** grant `ludix:allow-launch`: page script could then start a game with any arguments. Play goes
through the core's `play`, which builds the argv itself. Do not grant `ludix:default` either; list the plugin
permissions you need. Never grant `ludix:allow-register` or any `opener:*` permission.

**Page side.** Import the kit's styles after Tailwind (`@import "tailwindcss"; @import "@ludix/launcher-kit/styles.css";`).
Use `useGame(id)` per game and `useLauncherUpdate({ autoInstall: true })` for self-update; start the game updates
once it is `settled` (a failed launcher install must not hold them back) and show `LauncherUpdateNotice`. Then compose `TitleBar`,
`PlayButton`, `ProgressBar` and `SettingsModal` (which includes "Powered by Ludix" under About). The window is frameless
(`"decorations": false`), and the kit's `TitleBar` provides the drag region and window buttons.

**Releases pushed while the launcher is open.** Play checks for a newer release first (it gives up after 3 seconds).
If there is one, the button reads UPDATING… with the progress bar, and the game starts once the update is done; if the
update fails, the game does not start and the error shows as usual. If the check itself fails (offline, slow, server
down), the installed version starts and nothing is shown. The launcher also checks quietly when its window regains
focus and every 15 minutes, while the game is ready (at most once per 2 minutes per game and channel): a newer
release turns Play into UPDATE before the player clicks it. Found while the game runs, it sets `available` at once (e.g. Realms' rail flag shows during play) and the button reads UPDATE once the game exits. Play never waits more than about 3 seconds for a check,
even when a background check is already running: the game starts and that check goes on, and if it finds a newer
release, Play reads UPDATE once the game is closed. Templates get this from `useGame` and `PlayButton` with no change.
The plugin admits `launch` while a `check` is in flight (not while an `update`, `repair` or `verify` is).

### Several games

One launcher can serve up to 20 games (`system.games`); each is a Ludix project.

- **Template options.** A template gives every game its own values through one `perGame` option:
  `{"key": "games", "type": "perGame", "label": "Games", "item": [...]}`. `values.games` maps each game id to that
  game's values for `item` (text, color, image, icon, url, select, bool, list, launchOptions; not `perGame`). The keys
  must be exactly the ids of `system.games`. `checkTemplate()` / `checkValues(template, values, {gameIds})` in the
  kit and `check_template()` / `check_values(..., game_ids=)` in the build check it; rules in
  `spec/templates/README.md`.
- **Launch options.** The build bakes each game's `launchOptions` into `gameLaunchOptions`; `play(gameId)` and
  `launchOptionsFor(config, gameId)` pick the game's own list.
- **Choices.** Saved per game in `prefs.gameChoices[gameId]`.
- **Content.** `news` / `welcome` with a `gameId` read that game's project (below); `release_notes` already takes
  one.

**Upgrading from `Prefs.choices`.** `Prefs.choices` (the first game's choices) became `Prefs.gameChoices`
(`{<gameId>: {<optionId>: choice}}`). The core reads an old `prefs.json` (and an old-shape `set_prefs`) as the first
game's choices and writes the new shape on the next save, so players keep their settings. Page code should read
`prefs.gameChoices[gameId]` and save with `usePrefs().save({gameChoices: {[gameId]: {...}}})`, which merges per
game and option. The kit's `SettingsGame` and `LaunchOptionField` (now with a `gameId` prop) already do.

### News and welcome

A launcher can show news cards and a welcome message that its owner publishes from the Ludix console. The core
fetches two files from the baked CDN (`system.cdn`), so the page needs no `connect-src` and the files need no CORS
headers; it only lists `img-src` for the CDN origin when posts or the welcome carry images. Both commands are in
`ludix-launcher:default` (or `ludix-launcher:allow-news` and `ludix-launcher:allow-welcome`).

`{cdn}/p/{project}/news.json` (`Cache-Control: public, max-age=60`; an unpublished launcher has no file):

```json
{
  "version": 1,
  "updatedAt": "2026-12-03T10:00:00Z",
  "posts": [
    {"id": "np_…", "title": "Season 3 is live", "date": "2026-12-02T18:00:00Z",
     "url": "https://forum.example.com/t/123", "image": "https://cdn.ludix.gg/p/…/media/….webp"}
  ]
}
```

The newest 20 non-hidden posts, newest first; `url` and `image` are omitted when unset. The core drops a `url` that is
not http(s) and an `image` that is not under the baked CDN, and returns `{updatedAt, posts}`.

`{cdn}/p/{project}/welcome.json`: `{"version": 1, "updatedAt": "…", "markdown": "…"}` (at most 10 000 characters;
an empty welcome has no file). The core returns `{updatedAt, markdown}`.

Both commands reject `NotConfigured` when nothing is published, `Network` when the file cannot be read (5 s timeout;
64 KB cap for news, 128 KB for the welcome), and `Invalid` for another body shape or version.

**Per game.** With a `gameId`, both commands read that game's project instead of the launcher's
(`{cdn}/p/{game project}/news.json`), so a launcher with several games shows each game's own news and welcome, as
published in that game's console. An unknown game id is `NotConfigured`. In the kit pass `gameId` to the hooks and
to `NewsCards`, `NewsList`, `NewsCarousel` and `Welcome`.

In the kit: `core.news(gameId?)` and `core.welcome(gameId?)`; `useNews()` and `useWelcome()` load at mount and every 10 minutes
(`{refreshMs}` changes that), treat `NotConfigured` as empty data with no error, and return the mock outside Tauri;
`<NewsCards />` without `source` shows `useNews()` (a post without an image gets one of six gradients, picked by
its id); a `source` you pass yourself is not checked against the CDN (only the launcher's CSP, which limits
images to the CDN origin); `<Welcome fallback={…} />` renders the message, or `fallback` (default nothing) while loading or empty.
`<WelcomeNotice />` is for layouts with no room for the message in the page: a dialog that opens when the message is
new to this player and again whenever it changes (a fingerprint of the last message closed is kept in localStorage
under `ludix.welcome.seen`); closing it in any way marks it seen, and an empty message shows nothing. It takes
`markdown`, `title` (default "Welcome"), `cdn` and `enabled` (false keeps it shut, e.g. in a site preview);
`markWelcomeSeen(markdown)` marks a message as read without showing it (tests, previews).
`PublicConfig.cdn` is the baked CDN URL (no trailing slash, no query).

### Release notes

Every game release can carry optional Markdown notes (at most 20 000 characters), set with `ldx push --notes`,
`ldx releases notes` or on the release in the console, and editable after publishing (they are not signed). For each
channel the server publishes `{cdn}/p/{project}/notes/{channel}.json`:

```json
{
  "version": 1,
  "updatedAt": "2026-12-03T10:00:00Z",
  "channel": "live",
  "releases": [
    {"releaseId": "rel_…", "version": "1.5.0", "publishedAt": "2026-12-02T18:00:00Z", "markdown": "## Fixes
…"}
  ]
}
```

It lists the last 20 releases that have been live on the channel and have notes, newest first, never newer than the
channel's current release (after a rollback the newer notes leave the file). It is rewritten when notes change, a
release goes live or a channel is rolled back, and removed with the channel. Each entry is an object, so translated
notes can be added later without breaking readers.

The core reads the file of a game's own project and channel (`release_notes`). For the "what's new" notice it compares
the installed release (from the game folder's local state) with the last release whose notes the player saw on that
channel: `unseen_release_notes` returns that release's entry, or `null` when nothing is installed, the release was
already seen or it has no notes. With no record yet (a fresh install, or a launcher from before release notes) it
records the installed release and returns `null`. `mark_release_notes_seen` stores the record. The three commands
are in `ludix-launcher:default`.

In the kit: `core.releaseNotes()`, `core.unseenReleaseNotes()`, `core.markReleaseNotesSeen()`;
`useReleaseNotes({gameId?})` (newest first, the mock outside Tauri);
`<ReleaseNotes />` shows the newest notes in full and older ones collapsed, or `fallback` when there are none;
`<WhatsNew version={game.version} onShowAll={…} />` opens a one-time "What's new in <version>" dialog. It checks again
whenever `version` changes, so it appears after an in-session update. Any way of closing it marks the notes seen.

**Markdown rules** (`SafeMarkdown`, the same as the console's preview). Customer content never runs script or
loads foreign resources:

- Raw HTML is dropped (`skipHtml`), never shown as elements. Rendered: paragraphs, headings (a `role="heading"` paragraph,
  at most `h3` size), bold, italic, strikethrough, lists, block quotes, inline code, code blocks, rules, links,
  images, tables and line breaks (GitHub-flavoured Markdown). Any other element is replaced by its text.
- Links: http and https only, opened in the system browser through `core.openUrl`; any other link is plain text.
- Images: shown only when the URL is under the baked CDN (`underCdn`: same scheme, host and port, path under the CDN's
  path prefix, no userinfo); the rest are dropped. `loading="lazy"`, at most the container's width.
- `dir="auto"` on blocks, so Hebrew and Arabic read right to left.

### Private channels in the page

With `system.api` baked (see **Private channels** above), a player who opened an invite link has more than one
channel. The kit's pieces, all in `@ludix/launcher-kit`:

- `useChannels(gameId)` → `{channels, all, current, channel, offline, loaded, select(name), refresh()}`. `loaded` is false until the first `access_status` answer (or its failure, or an older launcher's null) has been applied, then true for good: wait for it before the start-up `game.update()`. `channels` are the
  ones to pick (the default channel first, then the unlocked ones); `all` also lists a channel whose access ended while
  its files are still installed. Every component shares one copy: on first use it subscribes to `ludix://unlocked`,
  `ludix://access-ended`, `ludix://unlock-failed`, `ludix://channel-locked` and `ludix://channel-selected`, then calls `take_channel_notices` once
  (so an invite link that started the launcher is not lost), then reads `access_status`. It reads again after an
  unlock, an access that ended, a channel the launcher selected or found locked (`--channel`), and a remount of the
  page. The channel components show `Busy` / `GameRunning` as the kind's text and an ended access as
  "Your Beta access has ended." with the channel's label. Without `system.api` (or with an older core) it is empty.
- `useGame(id, channel)`: pass `useChannels(id).channel`, which is undefined for the default channel. Naming the
  default channel would act on the right folder but silence `onState` / `onExit` (its events carry no `channel`).
  Play then starts that channel's copy (`core.play(id, channel)`); a change of channel starts over from `idle`.
- `<PlayButton />` fits its label: a label too long for the button shrinks (one size per language, the longest label's, so states don't jump), down to `PLAY_LABEL_MIN_PX` (12px); past that it ends in "…" with the whole text as the tooltip. Size the button (`className`) and the label follows; the button's size never depends on the label.
- `<PlayButton onInstall? />`: with `onInstall`, a press in `idle` calls it instead of `game.update()` (e.g. to open `ChannelInstallNotice` before a non-default channel's first install); `error` and `ready` are unchanged, and so is `idle` with `game.available` and `game.installed` set (a newer release found for a copy the hook knows is installed), which updates. A check of a channel with nothing installed also sets `available`, so that press still calls `onInstall`.
- `<ChannelPicker gameId size="standard" | "compact" | "mini" disabled? onSelect? />`: a small select for next to Play
  (`mini`: a compact select for the action row). It renders nothing while only one channel is available.
- `<ChannelAccessSection gameId gameName? />`, already in `SettingsGame`: for each unlocked channel "Add desktop shortcut",
  "Remove Beta from this computer (12.4 GB)" (when installed) and "Leave Beta"; a channel whose access ended keeps
  only Remove. Remove and Leave each open a confirmation first ("Removes Aurora Online (Beta) from this computer" /
  "You'll lose access to Beta on this computer", Cancel and the action's own button); `gameName` is the game's name
  there (`SettingsGame` passes the template's `serverName`, else the install folder's name). Nothing when there is no
  such channel. There is no input field: channels are unlocked only through the
  invite link.
- `<UnlockedNotice onInstall={(gameId, channel) => …} />`: a dialog with "Beta unlocked", Install and Add desktop
  shortcut; Install opens the install notice, whose Install calls `onInstall` (start the channel's update there). It
  also shows why an invite link failed (the launcher's text) and that a `--channel` shortcut named a locked channel.
- `<ChannelInstallNotice gameId channel onInstall onClose />`: before a first install, "Beta needs 12.4 GB. 80.0 GB free
  on D:" with Install and Change folder (`dialog:allow-open`). When live is in a drive root only Change folder is
  offered until the player picks one.
- `<AccessEndedNotice config? gameName? />`: "Your Beta access has ended."; with files installed, "Remove Beta files (12.4 GB)"
  (`remove_channel`, after the same confirmation; pass `config` (the `PublicConfig`) so each notice's game is named from `values.games[id].name`, else `serverName`, or `gameName` for one fixed name; without either, the install folder's name) and "Keep for now" (no confirmation).
- Texts are the `channels.*` keys (en, he, es, pt-BR), overridable through `launcherText`. Channel labels are the
  studio's (the default channel's is its capitalised name).
- Preview: the browser mock's `invited` scenario (`?mock=invited`, or the editor's `ludix-preview-state`) gives every
  game Live and Beta (not installed: 12.4 GB, 80.0 GB free on D:). `?notice=unlocked | unlock-failed | access-ended` (or `installBrowserMock({notice})`, `mockNoticeFromUrl()`) makes the first `take_channel_notices` return that one notice, for the first game's `beta`, so the dialogs can be shown; `access-ended` also locks Beta and selects the default channel. Unknown values and other scenarios: nothing.


### Private games

A private game is one only invited players see. The launcher's installer never contains it: when the player opens its invite
link, the launcher gets the game as a **card** (its launch settings, options, texts and picture names, signed with the
launcher's update key) and adds it to its games while it runs. It needs `system.api` and `system.updaterPubkey`; without
the key the launcher takes no private games.

- A card is used only with a good signature, for this launcher, this channel and the invite's game, when the game passes the
  same checks as a built-in one, and never when it is from an older launcher release than the card already held. A bad card is
  logged and its game isn't shown. A card in a newer format says "Update the launcher to play this game."
- Private games come after the built-in ones, in the order their invites were accepted. The last card and its pictures are
  kept in `private-games` in the app-data folder, so the game works offline, and are deleted when the access ends.
- When the access ends, or the studio takes the game out of the launcher, the game leaves the list. Its installed files
  stay until the player removes them, and a new invite finds them again.
- A launcher page may show the game's pictures only from the address in the config (`http://ludix-media.localhost/…` on
  Windows, `ludix-media://localhost/…` elsewhere). `ldx launcher build` allows it in the page's content policy.

| Command | |
| --- | --- |
| `leave_game` `{gameId}` | This computer gives up its invites to the private game, which leaves the launcher. Its files stay. |
| `kept_files` | Games that left and still have files here: `[{game, name, installedBytes}]`. |
| `remove_kept_files` `{gameId}` | Removes those files, never the player's own: `{leftFiles}`. |

Events: `ludix://game-added` `{game, name, channel?}`, `ludix://game-ended` `{game, name, installedBytes, removed}` (both also
from `take_channel_notices`), and `ludix://games-changed` (no payload): read `config` again.

In the page:

- `useLauncherConfig()` → `{config, error}`, read again whenever the games change. A game's hooks and widgets belong in a
  component per game, because games come and go. `config.games[].private` marks a private game; `page` is its page of blocks.
- `<UnlockedNotice onInstall onInstallGame />` also shows "Vega Rift is now in your launcher". Pass `onInstallGame={(gameId) => …}`
  to offer Install for it: start `useGame(gameId).update()`.
- `<AccessEndedNotice />` also shows "Your access to Vega Rift has ended.", with Remove when files are installed.
- "Leave Vega Rift" is in `SettingsGame` and "Files kept from Vega Rift (12.4 GB)" in `SettingsLauncher`, only when they apply.

## Building the installer (`ldx launcher`)

`ldx` builds the Windows installer (NSIS, unsigned for Authenticode) of a launcher project, checks configs, and
signs installers for the launcher's self-update. Two kinds of project:

- a **plain SDK launcher** (like `examples/demo-launcher`): its own `src-tauri/launcher.config.json` is checked and
  the build runs in place;
- a **template** (has `template.json`): it takes a build config `{template, values, system}` with `--config`. The
  template is copied to `<DIR>/.ludix-build/stage/<template id>` (without `node_modules`, `target`, `dist` and
  generated files; `node_modules` is linked), `scripts/generate.mjs --config <abs path>` writes the baked config, and
  the build runs in the stage.

```sh
ldx launcher check [DIR] --config <file> [--json]       # template + build config, no build
ldx launcher check-template [DIR | --file <file>] [--json]   # a template.json on its own
ldx launcher check-values --template <file> --values <file> --images <dir> [--games <file>] [--json]   # values, no system
ldx launcher build [DIR] [--config <file>] [--out <dir>] [--version <semver>]
                   [--updater-key <file>] [--target <triple>] [--keep-stage] [--stage-only <dir>]
ldx launcher sign <FILE> (--key <file> | --key-stdin) [--out <file>]
```

`check-values --games` takes a look's games, a JSON array of `{id, args?, registryKey?, launchVars?}`: a `perGame` value
must have exactly those ids, and each game's fixed args (`{setting}` placeholders against its own launch options,
`{channel.<key>}` against its `launchVars`), channel values, registry key and settings targets are checked as the build checks `system.games` (issue paths `/games/<i>/...`).

Exit codes: `0` ok; `2` invalid template, config or arguments (one `source:path: message` line per problem on
stderr, or `{"issues": [...]}` on stdout with `--json`); `3` the template needs another SDK version (its `sdk`
range); `4` a build step failed (one `ldx: ...` line).

What a build does, in order:

1. Finds `node`, `pnpm` and `cargo` on `PATH` (on Linux also `cargo-xwin`, `clang-cl`, `lld-link`, `llvm-lib` and
   `makensis`), and names every missing one.
2. Checks the template and config (the same rules as the console and `@ludix/launcher-kit`'s `checkTemplate`), then
   the baked config with the core's own start-up check.
3. Runs the frontend build: `pnpm run ludix:build` if `package.json` has that script, else `pnpm run build`. A
   template that needs a workspace package built first (such as `@ludix/launcher-kit`) does it in `ludix:build`.
4. Runs `tauri build --bundles nsis` with a generated `--config` file: product name, version, identifier
   (`gg.ludix.l.<launcher project>`), window title and size, a CSP that only lets the page reach its IPC and load
   images from the CDN, icons made from the `appIcon` value, and the updater endpoint and public key. Tauri never
   signs (`createUpdaterArtifacts` is `false`) and `TAURI_SIGNING_*` is removed from its environment.
   The installer also registers the launcher's URI scheme `ludix-<launcher project>` (lower-cased, `_` as `-`) under
   `HKCU\Software\Classes`, so invite links work before the first start, and the uninstaller removes the key and the
   per-channel desktop shortcuts (`* (*).lnk` aimed at its exe) through an NSIS hooks file (`ludix-hooks.nsh`)
   written next to the `--config` file. A plain project that sets its own `bundle.windows.nsis.installerHooks` keeps
   its hooks.

   **Renaming the server.** The identifier, the URI scheme, the update feed and the updater key come from the launcher
   project id and never change. Tauri's installer keys the install folder, the uninstall entry, its shortcuts and
   the autostart value on the product name, which follows the server name. So every install records itself under
   `HKCU\Software\Ludix\Launchers\<identifier>` (folder, exe, product name), and an installer with a new name looks
   for that record (or, for a launcher from before it, the URI scheme's open command) and installs over the earlier
   install where it is: games inside the folder stay, the old exe goes, the launcher's and per-channel shortcuts are
   renamed or re-aimed at the new exe, autostart moves to the new name, and the old uninstall entry is removed. It
   does this only when the installer would use the default folder for the new name and no `/D=` was passed.
5. Copies `<Product>_<version>_x64-setup.exe` to `--out` (default `<DIR>/.ludix-build/out`) with `build.json`:
   template id and version, the config's SHA-256, the SDK version, start time, per-step durations and artifacts.

On Linux `ldx` cross-compiles to `x86_64-pc-windows-msvc` with `cargo-xwin`; on Windows it builds natively (pass
`--target` for another triple). Cargo builds into `$CARGO_TARGET_DIR`, else the target dir `cargo metadata` reports,
so repeat builds only recompile the app crate. One build at a time runs per `.ludix-build` folder; a second one exits
4 at once. Add `.ludix-build/` to the project's `.gitignore`.

**Updater signatures.** The launcher only installs a self-update whose `.sig` verifies against its baked
`plugins.updater.pubkey`. Make a key with `pnpm tauri signer generate -w updater.key` and keep it secret; the public
key goes in `system.updaterPubkey` (or `updater.key.pub` next to the key). With `--updater-key`, `ldx` decrypts the
key before building (password from `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, unset meaning empty; it never prompts),
refuses a key that does not match the public key (exit 2), and writes `<installer>.sig` next to the installer.
`ldx launcher sign` signs any file the same way (`--key-stdin` reads the key from stdin, for CI secrets). Without a
public key the build warns: that launcher can never verify, so never install, an update.

## Demo launcher walkthrough

`examples/demo-launcher` is a Tauri v2 app (Vite, React, Tailwind) built on the launcher core and kit. It is not a
template: it has no customer options, two games (`alpha`, `beta`) and mocked news. It uses the Hero layout:

- a frameless window with the kit's title bar (settings gear, minimise, maximise, close);
- a game switcher and a small mocked welcome panel (`mockWelcome()`) top, mocked news cards (`mockNews()`) bottom-left;
- progress and the Play button bottom-right;
- the settings modal with install folder, check and repair, close on Play, language, start with Windows, and the About
  section with "Powered by Ludix".

On start it checks for a launcher self-update first (installing it and relaunching if one is found), then updates
both games.

Run it:

```sh
pnpm install
cd examples/demo-launcher
pnpm tauri dev
```

`pnpm tauri dev` runs the `beforeDevCommand` (`pnpm dev`, which builds `@ludix/launcher-kit` and `@ludix/sdk` and
starts Vite) and opens the app against `http://localhost:5174`. Vite binds `0.0.0.0` on port 5174 (`strictPort`), so
the page is reachable from other machines too; open it locally as `http://localhost:5174`. The page only works
inside the app, because it needs the Tauri IPC.

With the shipped placeholders the games cannot update, so each game shows "Update failed" with RETRY. To use real
games, put your project ids and public keys in `launcher.config.json`. For a local server stack, also set `system.cdn`
to `http://localhost:9000/public` and pass `pnpm tauri dev --config <file>` with
`plugins.updater.dangerousInsecureTransportProtocol: true`. Never commit those settings.

Layout:

- `src-tauri/launcher.config.json`: the baked config. It has the CDN, the launcher project and channel and the two
  games, with placeholders (`prj_REPLACE_*`, a dummy public key), no `values` and no `launchOptions`.
- `src-tauri/tauri.conf.json`: the frameless `main` window and `plugins.updater.pubkey` (a placeholder).
- `src-tauri/capabilities/default.json`: the core's documented capability. It grants `core:default`, the window
  permissions, `ludix-launcher:default`, the plugin's `games`, `status`, `check`, `update`, `verify`, `repair`,
  `cancel`, `launcher-check` and `launcher-install`, plus `dialog:allow-open` and `process:allow-restart`. It does
  not grant `ludix:allow-launch`, `ludix:default`, `ludix:allow-register` or any `opener:*` permission.
- `src-tauri/src/lib.rs`: `ludix_launcher::run(tauri::generate_context!(), CONFIG)`.
- `src/App.tsx`: the page, using only `@ludix/launcher-kit`.
- `src-tauri/tests/config.rs` checks the shipped config and capability. `src-tauri/tests/e2e.rs` is the end-to-end
  test.

End-to-end test: it needs a running Ludix server stack. The server's end-to-end script starts it, seeds two game
projects, then runs `cargo test -p demo-launcher --test e2e -- --ignored`. It builds the core's full plugin set
(`ludix_launcher::with_plugins_and_ludix_in`, with a gated fetcher and its data under the temporary folder) on the Tauri mock runtime and calls commands through
IPC, allowing exactly the commands the demo's capability grants. It:

- syncs two games concurrently, cancels mid-update and resumes, and repairs;
- checks that the plugin's own `launch` is refused to the page;
- plays the first game through the core and receives its exit code, with the argv coming from a saved launch-option
  choice;
- checks that update is refused while the game runs, and plays the second game with no arguments;
- covers the launcher check and the launcher download with signature verification. The OS install step itself is not
  executed.

## Contributing notes

- Plugin tests run with `cargo test -p tauri-plugin-ludix`. On Windows, test binaries that link Tauri need a
  comctl32 v6 manifest; the plugin's `build.rs` embeds one for its tests.
- Linux builds need the Tauri system packages (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev` and friends, see the Tauri
  prerequisites).
- After changing exported types in `packages/sdk/src`, run `pnpm --filter @ludix/sdk docs` and commit the output.
