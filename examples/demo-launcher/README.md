# Ludix demo launcher

A two-game launcher with launcher self-update. It is built on the Ludix launcher core (`crates/ludix-launcher`) and
`@ludix/launcher-kit`. Clone it as a starting point for your own launcher. It is not a template: it has no customer
options, and its news cards, welcome message and patch notes are mocked.

- **Native side:** `src-tauri/src/lib.rs` is one call, `ludix_launcher::run(tauri::generate_context!(), CONFIG)`. The
  core registers both games and the plugins a launcher needs. It also builds the game's arguments when the player
  presses Play.
- **Baked config:** `src-tauri/launcher.config.json` holds the CDN, the launcher project and channel and the two games
  (`alpha`, `beta`). The project ids and public keys are placeholders (`prj_REPLACE_*`); put your own in.
- **Page:** `src/App.tsx` (React and Tailwind) uses the Hero layout:
  - a frameless window with the kit's title bar;
  - a game switcher;
  - mocked news bottom-left;
  - a Welcome / Patch notes panel top-right (`Welcome` and `ReleaseNotes` with `mockWelcome()` / `mockReleaseNotes()`);
  - `WhatsNew`, the one-time "What's new" dialog for the selected game after an update (the real core in the app);
  - progress and Play bottom-right;
  - the settings modal, whose About section shows "Powered by Ludix".
- **Capability:** `src-tauri/capabilities/default.json` is the list the core documents. It does not grant
  `ludix:allow-launch`, so page script cannot start games or pass arguments.

## Run

```sh
pnpm install
cd examples/demo-launcher
pnpm tauri dev
```

With the placeholder config, both games show "Update failed" and RETRY. The page also only works inside the app,
because it needs the Tauri IPC. To try a local Ludix server stack:

1. Set `system.cdn` to `http://localhost:9000/public` and fill in the real project ids and keys.
2. Run `pnpm tauri dev --config <file>`, where the file sets
   `plugins.updater.dangerousInsecureTransportProtocol: true` and your updater public key.

Never commit either change.

## Tests

```sh
cargo test -p demo-launcher                              # shipped config and capability (tests/config.rs)
cargo test -p demo-launcher --test e2e -- --ignored      # needs a running Ludix server stack (E2E=1)
```

The full walkthrough, including what the end-to-end test covers, is in
[docs/sdk.md](../../docs/sdk.md#demo-launcher-walkthrough).
