# @ludix/sdk

Typed JavaScript API for Ludix launchers: game updates, verify and repair, launching games, and the launcher's own
update. It talks to the [`tauri-plugin-ludix`](https://crates.io/crates/tauri-plugin-ludix) Rust plugin, so it only
works inside a Tauri v2 app that registers that plugin.

## Install

```sh
pnpm add @ludix/sdk @tauri-apps/api @tauri-apps/plugin-process
```

`@tauri-apps/api` (2.13 or later) is a peer dependency. `@tauri-apps/plugin-process` is only needed for `relaunch()`
after a launcher update.

On the Rust side, register the plugin (`cargo add tauri-plugin-ludix`) and grant its permissions in
`src-tauri/capabilities/default.json`, for example
`"permissions": ["core:default", "ludix:default", "ludix:allow-launch", "process:allow-restart"]`.

## Use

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

Failures reject with a `LudixError`, whose `kind` (`"Network"`, `"Busy"`, `"Cancelled"`, …) says what went wrong.

The full guide (plugin configuration, events, private channels, security notes) is at <https://ludix.gg>.

## License

MIT or Apache-2.0, at your option.
