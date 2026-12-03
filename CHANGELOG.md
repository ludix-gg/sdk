# Changelog

All crates and public packages share one version (lockstep), enforced by
`pnpm --filter version-check run check`.

## Unreleased

### Added

- `@ludix/launcher-kit`, for game-like launcher looks:
  - `installBrowserMock()`, `mockScenarioFromUrl()`, `BROWSER_MOCK_MARKER`: outside Tauri (dev and preview builds),
    answer the page's IPC with demo data (config, prefs, status, news, welcome, game and launcher updates) in a
    `ready`, `updating`, `error` or `launcher-update` scenario.
  - `TitleBar`: `maximizable` (false hides maximise) and a `links` slot.
  - `Logo` (image and/or a wordmark in the display font), `applyTitleFont()` and `TITLE_FONTS` (`fantasy` Cinzel,
    `scifi` Orbitron, `modern` Inter Tight; bundled from @fontsource, OFL); Inter is the body font.
  - `Links`: `variant` `text` and `stack`, more icons (Twitch, TikTok, forum, wiki, vote, rank, a globe), `linkIcon()`.
  - `NewsCarousel`, `NewsList`, and `NewsCards variant="list"`.
  - `ProgressLine` (phase line and bar, launcher-update notice, error), and `PlayButton` `shape="hex"` and
    `readyLabel` (`play.start`, "START").
  - `previewOverridesFromUrl()`, `installPreviewEmbed()`, `PREVIEW_WINDOWS`: a template's preview build embedded
    on a site takes page options from its URL, live `accent`/`titleFont` changes by `postMessage`, and posts
    `ludix-preview-ready` (with the demo game) to the parent once rendered; a `game` message reloads the frame
    into another demo game through the template's chooser page. `installPreviewEmbed({templateVersion})` adds
    `templateVersion` to the ready message.
  - `checkValues(template, values)`: a config's option values checked against the template, the port of the
    build's value checks (templates' `validate.py`), with image values as data:image/ or blob: URLs
    (`previewImageProblem()`).
  - `updateBrowserMock({config, content, scenario})`: change what the installed mock answers; content `null` is
    "nothing published" (`NotConfigured`). `installPreviewEditor()`, `previewEditorFromUrl()`, `cleanNews()`,
    `cleanWelcome()`: the console's editor preview (`?editor=1`), driven by same-origin `ludix-preview-values`,
    `ludix-preview-content` and `ludix-preview-state` messages.

### Changed

- `PlayButton` is a flat button with square corners in the display font (was rounded, system font).

## 0.3.0 (2026-12-03)

### Changed (breaking, `ldx`)

- `ldx login --token <token>` is the whole login: `ldx` asks the API (`GET /v1/token`) which project the token
  belongs to, checks it on the spot and stores both. `--server` and `--project` are gone.
- The API and CDN addresses are build-time constants (`https://api.ludix.gg`, `https://cdn.ludix.gg`; a staging or
  test build sets `LUDIX_API_URL` / `LUDIX_CDN_URL` when compiling). `LUDIX_SERVER` and `ldx sync|verify --cdn` are
  gone. `LUDIX_PROJECT` and `LUDIX_TOKEN` still override the stored credentials (CI).
- Needs a server with `GET /v1/token`.

### Added

- `ludix-launcher`: `news` and `welcome` commands (in `ludix-launcher:default`): the core GETs
  `{cdn}/p/{project}/news.json` and `welcome.json` (5 s timeout, 64 KB / 128 KB caps) and returns
  `{updatedAt, posts}` and `{updatedAt, markdown}`; news `url`s must be http(s) and `image`s under the baked CDN.
  `PublicConfig.cdn` is the baked CDN URL.
- `@ludix/launcher-kit`: `core.news()`, `core.welcome()`, the `useNews()` and `useWelcome()` hooks (refresh every
  10 minutes, mocks outside Tauri), a `Welcome` component, `SafeMarkdown` (no raw HTML, http(s) links through the
  core, images only from the CDN), `underCdn`, `mockWelcome()`. `NewsCards` takes its `source` optionally and
  then shows `useNews()`. New dependencies: `react-markdown` 10.1.0, `remark-gfm` 4.0.1.
- Docs: the two commands, the `news.json` and `welcome.json` formats and the Markdown rules (`docs/sdk.md`).
- The demo launcher shows a mocked welcome message beside the mocked news.
- `@ludix/launcher-kit`: `PlayButton` takes `icon` to show a state icon (play, download, retry, spinner) before the label.

## 0.2.1 (2026-12-02)

### Fixed

- `ludix-launcher`: launch-option patterns compile in an ASCII dialect (`regex::bytes`, Unicode off: `\w \d \s` are
  ASCII classes, as in JavaScript without the `u` flag and Python `re.ASCII`). Common patterns such as `[\w.-]{1,253}`
  no longer exceed the compiled-size limit, which made the launcher refuse to start. Non-ASCII patterns are refused.
- `ludix-launcher`: a launcher that cannot start (bad baked config, setup failure) now shows the error in a message
  box on Windows before exiting, instead of exiting silently (or panicking).
- `@ludix/launcher-kit`: a failed launcher self-install no longer stops the game update. `useLauncherUpdate` adds
  `settled` and `installFailed`; start game updates once `settled`.
- `@ludix/launcher-kit`: `checkTemplate` and the settings field share one pattern dialect (`compileLaunchPattern`):
  no `u` flag, ASCII only, no nested `[` or `&&`/`--`/`~~` in a class, repetition counts at most 1000, and lengths
  in code points.
- The `ludix:default` permission description reads correctly.

### Added

- `ludix-launcher`: `server_status` command (in `ludix-launcher:default`): the core GETs the baked
  `values.statusUrl` (5 s timeout, 64 KB cap) and returns `{online, players?}`, so status endpoints need no CORS
  headers and the page's CSP `connect-src` stays at IPC. `ServerStatus` uses it inside Tauri
  (`core.serverStatus()`).
- `ludix-launcher`: `BakedConfig::check` (every problem, with JSON pointers) and the `ludix-config-check` binary, for
  build-time checks of a `launcher.config.json`.
- `@ludix/launcher-kit`: `LauncherUpdateNotice` (installing / "Launcher update failed · Retry"), a `disabled` prop on
  `PlayButton`, and `scripts/ensure-built.mjs` for dependents that type-check against `dist/`.
- Shared pattern fixtures in `spec/templates` (`pattern-nested-class`, `pattern-class-intersection`,
  `pattern-repeat-over-1000`, `hostname-pattern`).

## 0.2.0 (2026-12-02)

### Breaking

- `ludix:default` no longer includes `allow-launch`. Apps that launch games must grant `ludix:allow-launch` explicitly in their capabilities.

### Added

- Lockstep versioning: `ludix-core`, `ludix-cli`, `tauri-plugin-ludix` and `@ludix/sdk` share the workspace version, enforced by `pnpm --filter version-check run check` (run in the `js` CI job).
- `set_install_dir` in the plugin, to re-point an installed game at a different folder.
- JSON schemas for `template.json` and the build `config.json` (`spec/`), with fixtures.
- `ludix-launcher`: the native launcher core, including `open_url`.
- `@ludix/launcher-kit`: template and config validation (`checkTemplate`, `checkConfig`) and launcher UI helpers.
- The demo launcher is rebuilt on `ludix-launcher` and `@ludix/launcher-kit`.

## 0.1.x

Initial releases (0.1.0): core crate, `ldx` CLI, Tauri plugin and the `@ludix/sdk` JavaScript API.
