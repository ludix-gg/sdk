# Ludix launcher SDK

> The API reference under [`docs/sdk/api/`](sdk/api/README.md) is generated, see [API reference](#api-reference).

The SDK lets a Tauri v2 app act as a launcher for one or more Ludix-hosted games: update, verify, repair and launch
games, and update the launcher itself. It has three parts:

| Part | Where | What it is |
| --- | --- | --- |
| `tauri-plugin-ludix` | `crates/tauri-plugin-ludix` | Rust plugin wrapping `ludix-core`. Owns all file and process access. |
| `@ludix/sdk` | `packages/sdk` | Typed JavaScript API over the plugin commands. Depends only on `@tauri-apps/api`. |
| Demo launcher | `examples/demo-launcher` | Two-game launcher with launcher self-update. |

Platforms: Windows is first-class. CI builds and tests on Linux; the end-to-end test runs on Windows and Linux.
macOS is expected to build but is not tested yet.

## Install

Rust, in `src-tauri/Cargo.toml` (the plugin is not published to crates.io yet, use a git dependency on this repository):

```toml
[dependencies]
tauri-plugin-ludix = { git = "https://github.com/ludix-gg/sdk" }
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
pnpm add @tauri-apps/api @tauri-apps/plugin-process
# @ludix/sdk is not published yet: use a workspace or path dependency until it is
# (for example "@ludix/sdk": "workspace:*" in a pnpm workspace).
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
[Security notes](#security-notes)). Grant `ludix:allow-launch` only if the page itself starts games.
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
| `launch` | object | no | none | Without it the game can be updated but not launched (`GameInfo.launchable` is false and `launch` rejects with `Invalid`). |

### `plugins.ludix.games[].launch`

| Field | Type | Required | Default | Notes |
| --- | --- | --- | --- | --- |
| `exe` | string | yes | | Executable path, relative to `installDir` or absolute. Must resolve inside `installDir`. On Windows it must be a `.exe`. |
| `args` | string array | no | `[]` | Fixed arguments, always passed. |
| `allowExtraArgs` | boolean | no | `false` | If true, JS may append arguments per launch via `game.launch(extraArgs)`. If false, extra args are rejected. |
| `cwd` | string | no | the folder containing `exe` | Working directory; must also resolve inside `installDir`. |

### installDir

- Relative: resolved against the folder of the launcher executable (private-server launchers usually live in the game
  folder, so `"."` is common).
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
- `launch` while any operation is in flight or the game is running rejects with `Busy`.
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
- Event unions are open: ignore unknown `event` kinds and statuses.
- Rust host code that calls the plugin directly must not drop an update future mid-flight to cancel it. Use `cancel`.

### Launching

- `launch()` resolves with nothing in JS (the pid is available from the Rust `launch`). The `onExit` callback receives
  the exit code. The code is `null` when the process was killed by a Unix signal, and can be negative on Windows
  (an NTSTATUS, for example `-1073741819` after a crash).
- Arguments are passed as an argv vector, never through a shell. `launch.exe` is never run through `cmd`.
- Unix: synced files carry no permission bits, so before spawning the plugin adds the user execute bit (and group/other
  execute where they can read) to `launch.exe` if it is missing.
- The JS SDK has no `register` wrapper. Callers granted `ludix:allow-register` use
  `invoke("plugin:ludix|register", { game })`, where `game` is a game config object.
- Windows: `launch.exe` must have the `.exe` extension; `.bat`, `.cmd`, `.com` and extensionless files are refused.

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

### Errors

Every rejection is a `LudixError` with a stable `kind`:

| `kind` | Meaning |
| --- | --- |
| `NotConfigured` | Unknown game id, or launcher self-update not configured / updater not registered. |
| `GameRunning` | `update` or `repair` while the game is running. |
| `Busy` | Another operation holds the game or install dir, `launch` during an operation, or a launcher update in progress. |
| `Cancelled` | The operation was cancelled with `cancel()`. |
| `Network` | CDN unreachable or bad response. |
| `BadSignature` | A release or the launcher update failed signature verification. |
| `FileLocked` | A file could not be replaced because it is in use. |
| `DiskFull` | Out of disk space. |
| `Io` | Other file system error. |
| `Invalid` | Bad configuration or arguments (a path outside the install dir, extra args not allowed, or launching a game with no `launch` spec). |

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

## Demo launcher walkthrough

`examples/demo-launcher` is a Tauri v2 app (Vite, vanilla TypeScript) that lists two games, with check, update with a
progress bar and cancel, verify, repair and play with an exit-code readout, plus a launcher self-update banner.

Run it:

```sh
pnpm install
cd examples/demo-launcher
pnpm tauri dev
```

`pnpm tauri dev` runs the `beforeDevCommand` (`pnpm dev`, which builds `@ludix/sdk` and starts Vite) and opens the app
against `http://localhost:5174`. To run just the page, use `pnpm --filter demo-launcher dev`. Vite binds `0.0.0.0` on
port 5174 (`strictPort`), so the page is reachable from other machines too; open it locally as `http://localhost:5174`.

Layout:

- `src-tauri/tauri.conf.json`: `plugins.ludix` with the CDN, launcher project and two games (`alpha`, `beta`, installed
  under `{localData}/games/`), and `plugins.updater.pubkey`. The shipped values are placeholders (`prj_REPLACE_*`, a
  dummy public key); replace them with real project ids and keys, or override them for a local stack with
  `pnpm tauri dev --config <file>` (CDN `http://localhost:9000/public`, plus
  `plugins.updater.dangerousInsecureTransportProtocol: true`).
- `src-tauri/capabilities/default.json`: `core:default`, `ludix:default`, `process:allow-restart`. No
  `ludix:allow-register`.
- `src-tauri/src/lib.rs`: registers the ludix, updater and process plugins (`with_plugins`).
- `src/main.ts`: the page, using only `@ludix/sdk` and `relaunch()`.
- `src-tauri/tests/config.rs` checks the shipped config; `src-tauri/tests/e2e.rs` is the end-to-end test.

End-to-end test: it needs a running Ludix server stack. The server's end-to-end script starts it, seeds two game
projects, then runs
`cargo test -p demo-launcher --test e2e -- --ignored`. It syncs two games concurrently, cancels mid-update and resumes,
repairs, launches a dummy exe and receives its exit code, and checks that update is refused while the game runs. It
also covers launcher check and the launcher download with signature verification; the OS install step itself is not
executed.

## Contributing notes

- Plugin tests run with `cargo test -p tauri-plugin-ludix`. On Windows, test binaries that link Tauri need a
  comctl32 v6 manifest; the plugin's `build.rs` embeds one for its tests.
- Linux builds need the Tauri system packages (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev` and friends, see the Tauri
  prerequisites).
- After changing exported types in `packages/sdk/src`, run `pnpm --filter @ludix/sdk docs` and commit the output.
