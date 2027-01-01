# Changelog

Since 0.3.0, ldx (the command line tool, `crates/cli`) and the SDK (every other crate and package) have separate
versions and tags: ldx releases are tagged `ldx-v<version>`, SDK releases `sdk-v<version>`. All SDK crates and
packages still share one version (lockstep), enforced by `pnpm --filter version-check run check`. The tags `v0.2.0`
and `v0.2.1` are SDK releases from before the split, when ldx shipped in lockstep with the SDK.

## Unreleased

### Added

- A template option type `blocks` (key `page`): the launcher as blocks, their settings, and where each one sits in every
  window size. `spec/blocks.json` lists the blocks, settings and limits; `ldx launcher check-values`, the build and the
  kit's `checkValues()` check the value the same way (`spec/templates/README.md`). The kit exports the list as `BLOCKS`,
  with types for the value and `blocksProblems()`. Templates without the option are checked as before.
- `BlockPage` in the kit draws a launcher's page from its blocks, for one game or several. `PlayButton`, `ProgressLine`, `ServerStatus`, `NewsCarousel`, `Logo` and others got optional props
  for it; without them they look the same.
- `ldx launcher build`: a template whose own window has `"resizable": false` keeps a fixed window at every `windowSize`.
- `ludix-core` can install, update, repair and remove Mac and Linux builds. A channel names a build per system
  (`Pointer.systems`), each with its own signed file list, which can mark files to run (`exec`) and contain links
  (`links`, rules in `spec/vectors/links.json`). `SyncOptions::system` names the build; by default the best one for this
  computer is taken (`ludix_core::system`; 32-bit Windows would take a `windows-x86` build first), and `CoreError::NoBuild` says there is none. `CoreError::WrongSystem` refuses
  a folder that holds another system's copy. `ldx` still asks for the Windows build.
- Launchers install the build for the computer they run on. A game with none gives the new result `noBuild` from `check`,
  `update`, `repair` and `verify`, and `useGame` shows "This game isn't available for Linux." or the like in every
  launcher language. An installed copy still plays. `system: "windows"` in a game's plugin config, or of a game in the
  baked config, keeps the Windows build on every system.
- Start settings per system: `launch.systems` in the plugin config, and `systems` of a game in the baked config. On a Mac
  `exe` may be an `.app`.
- Private channels work on Mac and Linux: the computer is known by its hardware UUID or machine id, and only the user can
  read the saved access.
- Private games: a launcher with `system.api` and an update key adds a game while it runs when the player opens its
  invite link, from a card signed with that key, and drops it when the access ends (`docs/sdk.md`, Private games). New
  commands `leave_game`, `kept_files` and `remove_kept_files`; new events `game-added`, `game-ended` and
  `games-changed`. In the kit: `useLauncherConfig`, `KeptFiles`, `LeaveGame`, and `onInstallGame` of `UnlockedNotice`.

### Changed

- `ludix-launcher`: what `prefs.json` holds for a game that isn't in the launcher is kept instead of dropped.
- **If your own launcher runs on Linux or a Mac today, set `system: "windows"` for its games in the plugin config, or
  in `launcher.config.json` if it uses `ludix-launcher`, when you upgrade.** Without it, your players there see "This
  game isn't available for Linux." (or Mac) and get no updates until you publish a build for their system.
- `ludix-core`: on Mac and Linux, `SyncOptions::new` no longer takes a channel's Windows files. Programs that call the
  core directly and want them set `system` to `windows`. `resolve_channel` takes the system too.
- On Mac and Linux, a launcher that runs from an app, an AppImage or a package keeps games with a relative `installDir` in
  a `games` folder in the local data folder (a launcher the player unpacked into a folder of their own keeps them beside
  it, under `/opt` too), and a game started from an AppImage no longer gets the launcher's libraries.
- On Mac and Linux, registry settings are skipped instead of stopping the launch, and an option that only writes the
  registry isn't shown.
- `tauri-plugin-ludix`: `CheckResultDto`, `SyncOutcomeDto` and `VerifyResultDto` have a `NoBuild` variant, `GameConfig` has
  `system` and `LaunchSpec` has `systems`. Programs that match on or build these need a small change.
- `ludix-core`: a file whose name changes only in upper or lower case now gets the new name.
- `ludix-core`: a release can have a folder where the last one had a file of the same name, and the reverse. Such an
  update failed every time. A player's own file or folder in the way is renamed to `<name>.old`.

## ldx (unreleased)

### Added

- `ldx` for Mac: one program for Apple silicon and Intel, macOS 11 or newer. A version can come out before its Mac build
  is ready; `ldx upgrade` on a Mac then says that it isn't available for Mac yet.
- `ldx push` publishes one version for several systems: `--windows`, `--mac`, `--linux`, and `--mac-arm64` or
  `--mac-intel` for a build for one kind of Mac. Each takes a folder or a zip, and `--mac` also takes `Game.app` itself.
  `--common` adds files every system gets; a system's own file of the same name wins. `ldx push ./Game` publishes a
  Windows build as before.
- Mac and Linux builds keep links and the permission to run, from folders on Mac and Linux and from zips. Programs and
  scripts are found by their content, so a build can be pushed from Windows; `executable` in ludix.toml names others.
- A Mac build that would not run is refused before anything is uploaded: no signature on Apple silicon, frameworks that
  lost their links, the wrong flag for the kind of Mac, or `preserve` inside the app. A missing notarization ticket and an
  Intel-only build give a warning.
- `ldx push --part` adds builds to a version that several machines push, and `ldx releases finish VERSION` publishes it.
  Nothing is public until then. `--require windows,mac,linux` refuses while a build is missing. `finish` takes the
  channel, `--private` and the notes. Pushing a system again replaces its build. Running `finish` again is fine: it never
  replaces a version that was published later, or puts back one that was already replaced on the channel.
- Setting a channel (`ldx channels set`, `ldx rollback`, and `--channel` of `push` and `finish`) says which players stay
  on another version, because the release has no build for their system, and says when players with an Intel Mac no longer get a
  channel's versions. `ldx channels list` shows those versions too.
  Channels with only Windows builds print what they did.
- `ldx releases list` shows versions that aren't finished, with their builds, their size and the date they are deleted.
  `ldx releases delete` takes them by version.
- `ldx sync` and `ldx verify` take `--system windows|mac|mac-arm64|mac-intel|linux`. Without it, they use the build the
  folder has, else the one for this computer, else the only one there is. A folder never changes to another system's
  build. **On a Mac or Linux computer this is new:** they always used the Windows build before. A script there that
  copies a game's Windows build into a new folder, or checks a folder that `ldx` didn't make, should pass
  `--system windows`: once the channel has builds for other systems, it would get this computer's build, or an error
  that asks for `--system`.
- `ldx diff` takes the same `--windows`, `--mac`, `--linux` and `--common` as `ldx push`, and compares each build with the
  one the channel has for that system, with links and the permission to run. `ldx diff 2.0.5 2.0.6` compares every system
  both versions have, and names the ones only one of them has. With `--json`, a comparison of more than Windows alone has
  an object for each system.
- `ldx diff ./Game --channel live` shows what a push would change, before pushing: the new, changed and removed files
  by name, how many stay the same, files whose policy changes and the remove list. The folder or zip is scanned as
  `ldx push` scans it. It creates no draft and uploads nothing. `ldx diff 2.0.5 2.0.6` compares two releases.
  `--verbose` lists every changed file, `--json` prints one object, and `--exit-code` exits 1 when something differs.
- `ldx launcher build` lets a launcher's page show the pictures and videos of private games, which the launcher serves itself.
- `ldx switch beta` remembers the game and channel for the folder you are in, and for the folders in it. They are kept
  in your own settings folder (`folders.toml`), never in the game's. `--none` forgets them. Nothing uses them in a script.
- `ldx status` shows the folder's game and channel, the version players have, and the files that changed here since. It
  compares the build of the last push from here, or the one you name.
- `ldx push` without `--channel`, run by a person in a folder with a channel from `ldx switch`, pushes to that channel. It
  first shows who gets the version, and asks when that is everyone. `--yes` skips the question and `--no-channel` publishes
  without a channel. A script still gets no channel, and a line on stderr says so.
- `ldx promote beta live` puts the version on one channel on another, after showing who gets it and asking. A script passes
  `--yes`.
- `ldx patch live --version 2.0.6 data/levels.pak` publishes the channel's version again with only these files replaced, for
  one or several systems, after showing the changes and asking. If someone else sets the channel meanwhile, nothing is
  given to players. It needs a Ludix server with this feature.
- `ldx news` lists the game's news posts, and `ldx news add`, `edit`, `hide`, `show` and `delete` change them, at a
  terminal and in scripts. `add` posts right away; `--hidden` prepares a post for later. `delete` asks first, and a
  script passes `--yes`. `--json` prints the list, or the new post with its id. It needs a Ludix server with this
  feature.
- `ldx diff` remembers file hashes in the user's cache folder, so the next run reads only files whose size or times
  changed. `--rehash` reads them all.
- Every command and option has a help text (`ldx --help`, and `--help` after any command).

### Changed

- `ldx push` hashes files on up to 8 threads (was one).
- A push where a file and a folder have the same name is refused, for Windows builds too, by `ldx` and by the server. No
  computer could install it.
- When the server refuses a push, `ldx` prints its reason alone, and refused file names one a line.

### Fixed

- `ldx rollback`, `ldx releases notes` and `ldx releases delete` find a release by its version only among published
  ones, as their error already said. The server lists only published releases, so this changes nothing today.
- `ldx push` from a zip of many files is much faster: it opened the zip again for every file. 20,000 files took 376
  seconds and now take 28.
- `ldx push` says why when the server refuses a large file because the game was stopped or is over its plan's limits.
  Before, it took the refusal for "already stored", skipped the file, and failed at the end over a missing file.

## ldx 0.8.0 (2026-12-25)

### Added

- `ldx upgrade` replaces ldx with the newest release for this computer. The release list must be signed by a key
  built into ldx, and its signature must name the version it lists. The download's size and checksum are checked,
  and the new ldx must start and print its version before it replaces the old one. On Windows the old file is moved
  aside, put back if the swap fails, and deleted by a later run. On Linux it is one rename, keeping the file's mode
  and following a symlink. It never downgrades, needs no login or project, and runs only when asked. Per-commit
  builds (`ldx/commit/<sha>`) and builds from source refuse. Versions up to 0.7.0 don't have it: download the new
  version by hand once.
- The long commands (`push`, `launcher build`, `launcher push`, `sync`, `verify`) show their work as steps on an
  interactive terminal: a title line per step with its status, totals and time, the running step's last lines under it
  (file names, a build tool's output), redrawn in place. A finished step collapses to its title; a failed one stays open
  with its error and last lines; warnings (such as the public-release hint) stay visible. In color (green done, cyan
  running, red failed, yellow warnings), with symbols that carry the meaning without it (`✓ ● ✗ ○`, or `+ > x -` where
  the terminal may not show Unicode, such as the classic Windows console). `NO_COLOR` turns the color off.
- `--progress auto|plain|tty` (any command; default `auto`): `auto` draws the steps only on an interactive terminal
  that takes ANSI codes, and prints plain lines anywhere else (redirected output, CI, `TERM=dumb`, a console without
  ANSI support); `plain` always prints plain lines; `tty` draws the steps wherever ANSI codes work.
- `--verbose` (any command): plain lines with every file (`uploaded <path>`, `deleting <path>`) and the build tools'
  whole output.
- The short commands keep their lines, in color on a terminal: `error:` and `warning:`, what a command did (logged in,
  channel set, deleted, ...), release statuses in `releases list`. Nothing changes when the output is redirected.

### Changed

- Plain output no longer has a line per file: `push` prints `Upload files: <n> / <total> files, <size> / <size>` and
  `sync` prints `Download files: <size> / <size>` every 5 seconds instead of `uploaded <path>`, `deleting <path>` and
  `downloaded <n>/<total> bytes` lines (`--verbose` keeps the per-file lines). Every other line, the results on stdout
  and the exit codes are unchanged; in the live view the results (`release <id> version <v>`, `verify`'s file list)
  follow the steps on stdout.
- `ldx push` leaves version control and files that usually hold secrets out of a release, anywhere in the folder or
  zip: `.git` (a folder, or a file in a worktree or submodule), `.svn/`, `.hg/`, `.env` and `.env.*`, and `*.pem` and
  `*.key` files that hold a private key (a CA bundle such as `cacert.pem`, or game data named `.key`, still ships).
  It says what it left out (a folder once). A new `include` list in `ludix.toml` (gitignore-style patterns, like
  `ignore`) ships such files anyway, for example `include = [".git/HEAD"]`; to ship a whole folder, include the
  folder. A `ludix.toml` with `include` needs this ldx or later.
- `ldx login --token-stdin` reads the API token from standard input; prefer it to `--token`, which can show in the
  process list and shell history. The credentials file is written to a new file readable only by its owner and then
  renamed into place.
- The product name (installer, exe and folder names) also drops `$`, `%`, `{`, `}` and backticks from the server
  name; the window title keeps the name as typed.
- An image or media value's file name must end in .png, .jpg, .jpeg, .webp, .mp4, .m4v or .webm. The bytes still
  decide the format (a JPEG named .png is fine).
- `ldx sync` downloads many small files faster (the SDK's new download limits; see the SDK section).
- `ldx push` asks for upload links in batches of up to 100 (one API request for many files instead of one per
  file) where the server offers it; against an older server it asks per file, as before.
- `ldx push` uploads up to 16 files at a time (was 4); files over 1 MiB still go at most 4 at a time, within the
  same memory budget. Large uploads keep connections of their own, apart from the API's and the small uploads'.

### Fixed

- `ldx push` stops at the first upload that fails for good. Before, it went on through every remaining file (requesting
  an upload link and trying each one) and only then reported the first error: with storage that refused everything,
  a push of a few thousand files made thousands of requests before saying why. Now the uploads not yet started never
  start, the ones in flight are cancelled, and that first error comes back at once. Network errors, 429 and 5xx answers
  from the storage are still tried 3 times; a 403 now gets one more try with fresh upload links, in case the first
  ones had expired.
  The second try sends a large file from its first part again, and its progress no longer counts the parts of the
  failed try, so the release's upload progress cannot pass 100%.
- The error says which file the storage refused and keeps the storage's error code for support, without the storage's
  XML: `could not upload <file>: the storage refused the upload (HTTP 403, AccessDenied)`.

## ldx 0.7.0 (2026-12-24)

### Added

- Channel values: `ldx launcher build` and `check-values --games` accept a game's `launchVars` (`[{key, default}]`)
  and check `{channel.<key>}` placeholders in its args against them (`unknown channel value "<key>"`).

- `ldx launcher build` writes the native splash's picture: after the template's `generate.mjs`, the baked
  `splash.image` (png, jpeg or webp) becomes `src-tauri/splash.png`, RGBA, fitted in 1280×800.

### Fixed

- `ldx launcher build`: renaming the server no longer cuts existing installs off. Tauri's installer keys the install
  folder, the uninstall entry, its shortcuts and autostart on the product name (the server name); the identifier,
  URI scheme, update feed and updater key already came from the project id. Every install now records itself under
  `HKCU\Software\Ludix\Launchers\<identifier>`, and the next installer with a new name finds the earlier install
  (by that record, or by the URI scheme's open command for launchers built before it) and installs over it in place:
  games inside the folder stay, the old exe and uninstall entry go, the shortcuts (the per-channel ones too) move to
  the new exe and name, and autostart moves with them.
- The uninstaller removes per-channel desktop shortcuts by their target (`* (*).lnk` aimed at its exe) rather than by
  the current game names, so shortcuts made before a rename go too.

## ldx 0.6.0 (2026-12-15)

### Added

- `ldx push` sends `"private"` with every draft, and `"channel"` when it pushes to `--channel`. A push to a private
  channel (the channel list's `private`) makes a private release. It reads the channel list before the draft and fails
  if it can't, rather than guess "public".
- `ldx push --private` makes a private release without setting a channel (it can't be combined with `--channel`; a
  push to a private channel is private already). In a project with a private channel, a public push says so on stderr:
  "This release is public. Use --private to keep it for testers."
- `ldx channels set` (and `ldx rollback`, and `ldx push --channel`) waits when the server answers 202 (a private release
  set on a public channel is published first): `publishing <release> to <channel> ...`, then `status: done`, polling
  the channel list at the verify wait's pace (every 2 s, up to 30 min). A release's `publish_error` ("Couldn't publish.
  Try again.") stops the wait with that text and a non-zero exit.
- `ldx sync` and `ldx verify` read a private channel with the project's API token: when `ldx` has a token for the
  project, it reads the channel list first, and a channel listed as private is read through the server's player API
  (`/play/v1`) instead of the public CDN, with the manifest still checked against `--public-key`. The token goes only
  to `ldx`'s API URL, never to the CDN or the download URLs. A channel list that can't be read fails the command
  (no fallback to the CDN). Without a token, both read the CDN as before, where a private channel isn't found; so do
  they when the list answers 403 (a token for another game, such as `LUDIX_TOKEN` with `--project` of another game).
- `ldx channels list` shows `private yes|no` for each channel, and the channel's label next to its name when it has
  one. An older server's list (no `private`, no `label`) reads as public channels without labels.
- The server's own sentences are printed as they are, with nothing around them: `channels set` refusals with
  `X-Ludix-Code: publishing` or `release_public` ("Wait until … finishes publishing.", "This release is public. Push
  it again to … to keep it private."; matched on those sentences for a 409 from a server without the header), and 426
  from `push` ("Update ldx to 0.6 or newer to publish to this game."). Other channel errors (`not_published`,
  `no_manifest`, …) keep the usual `failed: HTTP 409: …` form.
- `ldx launcher build` registers the launcher's URI scheme `ludix-<launcher project>` in the installer (tauri
  `plugins.deep-link.desktop.schemes`) and removes it on uninstall, and generates an NSIS hooks file
  (`bundle.windows.nsis.installerHooks`) whose uninstall hook deletes the per-channel desktop shortcuts
  (`<Game> (*).lnk`) the launcher creates. A plain project with its own `installerHooks` keeps them. `ludix-spec`
  gains `names` (`uri_scheme`, `shortcut_file_name`), which the launcher and ldx share.
- Two more `windowSize` choices for templates: `mini`, a fixed 560×480 window (no maximise), and `wide`, 1280×760
  and resizable (at least 1100×650). `WINDOW_SIZES` lists all four.
- `template.json` accepts an optional top-level `features` array of unique, non-empty strings (`"privateChannels"` for
  a template that uses private channels); `ldx launcher check-template` and `checkTemplate()` no longer refuse it.

### Fixed

- `ldx launcher build` on Linux no longer fails at the NSIS step for a template launcher with a non-ASCII name (e.g.
  Hebrew): makensis crashed on the non-ASCII exe path. Such a launcher's exe (`mainBinaryName`) and the installer in
  `--out` are now named after the launcher project's slug (as in its identifier, `gg.ludix.l.<slug>`). Players still
  see the name as written: window title, Start menu shortcut, Add/Remove Programs, install folder. ASCII names are
  unchanged.

## ldx 0.5.0 (2026-12-06)

### Added

- `ldx push` reports its upload progress to the server while it uploads (`POST /v1/projects/{pid}/releases/{rid}/progress`,
  `{"uploaded_bytes": n}` in raw file bytes, at most every 2 seconds and once more before finalize), so the console's
  task manager shows the push to the whole org. Best effort: a failed report never fails the push, and an older
  server (404) just gets no reports.

## ldx 0.4.0 (2026-12-05)

### Added

- `ldx launcher build [DIR]` builds a launcher's Windows installer (NSIS) and `build.json`: a template with a build
  config (`--config`; staged in `<DIR>/.ludix-build/stage/<id>`) or a plain SDK launcher project in place. It checks
  the template and config, runs the core's baked-config check, the frontend build (`ludix:build` if the project's
  `package.json` has it, else `build`) and `tauri build --bundles nsis` with per-customer overrides (name, version,
  identifier, window, icons, CSP, updater endpoint and key). On Linux it cross-compiles with `cargo-xwin`. Exit 2
  invalid input, 3 the template needs another SDK, 4 a step failed. One build at a time per `.ludix-build`.
- `--updater-key` signs the installer for the launcher's self-update (`<installer>.sig`, Tauri's format). The key's
  password comes from `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; a key that does not match `system.updaterPubkey` exits 2.
  `ldx launcher sign <FILE> (--key <file> | --key-stdin)` signs any file the same way. Tauri itself no longer signs.
- `ldx launcher check --config <file> [DIR]` and `ldx launcher check-template [DIR]` (`--json`) run the template and
  build-config checks alone, with the same rules and messages as the templates' `validate.py`.
  `ldx launcher check-values --template <file> --values <file> --images <dir>` checks a look's values without a
  `system` block (the server's save check), and `check-template --file <file>` checks a snapshot file.
- Template projects need a `ludix:build` script when their frontend depends on a workspace package that must be
  built first (such as `@ludix/launcher-kit`): `ldx` runs only the project's own script.
- `ldx launcher check-values --games <file>` checks a look's games (fixed args, registry key, settings targets), and
  `ldx launcher check` / `build` check `system.games` the same way; the template check reports settings-target issues.
- `launcherText` options (`textOverrides`): `ldx launcher check`, `check-template`, `check-values` and `build` accept
  them and check the value with the kit's rules (`ludix-spec`'s `launcher_text_problems`, the shared vectors).

## ldx 0.3.0 (2026-12-05)

### Changed (breaking)

- `ldx login --token <token>` is the whole login: `ldx` asks the API (`GET /v1/token`) which project the token
  belongs to, checks it on the spot and stores both. `--server` and `--project` are gone.
- The API and CDN addresses are build-time constants (`https://api.ludix.gg`, `https://cdn.ludix.gg`; a staging or
  test build sets `LUDIX_API_URL` / `LUDIX_CDN_URL` when compiling). `LUDIX_SERVER` and `ldx sync|verify --cdn` are
  gone. `LUDIX_PROJECT` and `LUDIX_TOKEN` still override the stored credentials (CI).
- Needs a server with `GET /v1/token`.

### Added

- `ldx releases delete <version|rel_id>` deletes a release that isn't live on any channel and isn't pinned. It asks
  first (`--yes` / `-y` skips the question; without a terminal, as in CI, it refuses unless `--yes` is given, before
  sending anything). A version names a published release; a draft or failed release is deleted by its `rel_` id. When
  the server refuses (live on a channel, pinned, still being verified) its reason is printed as is, for example
  `error: can't delete: release 1.2.0 is pinned; unpin it first`. Needs a server with `DELETE /v1/…/releases/{id}`.
- `ldx login` logs in through the browser: it opens the console (`/cli/authorize`), the user ticks one or more
  games and clicks Authorize, and the console sends a one-time code back to `ldx` on `127.0.0.1` (PKCE). `ldx` gets
  one ordinary API token per game, named `ldx on <host>`.
- `ldx login --use-device-code` for machines without a browser: `ldx` prints a console link (`/cli/device`) to
  open on any device and polls until it is approved. `--token` still works and cannot be combined with it.
- Several games at once: `credentials.toml` keeps a token per game and a default (`default = "prj_…"`,
  `[projects.prj_…]`). A file in the old single `{project, token}` form is read as one default game and rewritten
  on the next save. Logging in again to a stored game revokes the token it replaces.
- `ldx projects` lists the stored games (`*` marks the default), `ldx use <name|id>` sets the default, and
  `ldx logout [<name|id>]` revokes and forgets one game's token (every game's without an argument).
- `--project <name|id>` works on every command (it was only on `sync` / `verify`). It beats `LUDIX_PROJECT`, which
  beats the default; `LUDIX_TOKEN` still bypasses the stored tokens (CI).
- The console address is a build-time constant next to the API and CDN (`https://console.ludix.gg`; staging and
  test builds set `LUDIX_CONSOLE_URL`).
- `LUDIX_CONFIG_DIR` moves `credentials.toml` out of the OS config directory (tests, sandboxes; the Windows
  config directory cannot be redirected through the environment). It picks no server.
- Needs a server with `/v1/cli/*` and `DELETE /v1/token`.
- Release notes: `ldx push … --notes <file.md>` sets a release's Markdown notes, and
  `ldx releases notes <version> --file <file.md>` (or `--clear`) edits them later, with no new release.
  `ldx releases list` marks releases that have notes. Needs a server with `PUT /v1/…/releases/{id}/notes`.
- `ldx --version` names the API a non-production build talks to: `ldx 0.3.0 (non-production build for
  https://ludix-api.dev.xpo)`. A production build prints the version alone.
- Downloads: pushing a tag `ldx-v<version>` runs `.gitea/workflows/ldx-release.yml`, which builds `ldx` for Windows
  (x64) and Linux (x64, ARM64; static musl) and publishes it as
  `https://cdn.ludix.gg/ldx/<version>/ldx-<target>.zip|.tar.gz` with a `SHA256SUMS`. The version is only the folder
  (`ldx/0.3.0/ldx-x86_64-pc-windows-gnu.zip`), so `ldx/latest/` has the same file names, and `ldx/latest.json`
  names the newest version. The same tag builds a dev variant with the dev hosts baked in at build time and
  publishes it only to the dev CDN; running the workflow by hand builds just that dev variant.
  `scripts/ldx-dist.sh` builds and lays out the files, `scripts/ldx-publish.sh` uploads them. No macOS build yet.
- ldx has its own version (`crates/cli`, starting at 0.3.0) and its own tags, `ldx-v<version>`; the release
  workflow checks the tag against it. Compatibility with launchers built on another SDK version goes through the
  update format (pointer and manifest `schema` 1, checked by both) and the install's `.ludix/state.json` (now
  stamped `schema` 1; see the SDK section).

## SDK (unreleased)

### Breaking changes at a glance

- `tauri-plugin-ludix`: `ErrorKind` has two new variants, `Damaged` and `Unavailable`, and so does `ErrorKind` in
  `@ludix/sdk`. A `match` without `_`, or a `Record<ErrorKind, ...>`, must add them.

### Fixed

- A game with no release on the server is reported as `Unavailable`, "This game isn't available right now. Try again
  later.", in all four launcher languages. It was `Network`, with the address that wasn't found; that is now only in the
  launcher log. An older `@ludix/sdk` or launcher kit shows the kind as `Invalid`, with the message.
- Without a connection, English launchers showed the web address that couldn't be reached. They now say "Couldn't reach
  the update server.", as the other languages do; the detail is in the launcher log. The kind is still `Network`.
- A damaged download is reported as `Damaged`, "A downloaded file was damaged. Try again.", in all four launcher
  languages. It was `BadSignature`, "The update failed a security check.", which looked like a key problem. The hashes
  are in the launcher log. An older `@ludix/sdk` or launcher kit shows the kind as `Invalid`, with the message.
- A game's own server status address (`statusUrl` inside a template's `perGame` option) was never read in a built
  launcher, so no status showed; only a browser preview showed it. The `server_status` command takes an optional
  `gameId` and reads that game's baked `values.games[<id>].statusUrl` (`NotConfigured` when the game has none; it never
  falls back to the launcher's). In the kit, `core.serverStatus(gameId?)`, and `ServerStatus` with `url` passes its
  `gameId`: a multi-game template must give both. Without `gameId` nothing changes. New
  `BakedConfig::game_status_url` in `ludix-spec`; the build check refuses a bad per-game address like the top-level one.
- The question an invite link asks could name the wrong game in a launcher with several games: it always named the
  first one. It now names the invite's game, and so do the messages when the invite can't be used. A link to a game the
  launcher doesn't have names the launcher instead. Joining already gave access to the right game.

## SDK 0.6.0 (2026-12-26)

Crates: `ludix-spec`, `ludix-core`, `tauri-plugin-ludix`, `ludix-launcher`. Packages: `@ludix/sdk`,
`@ludix/launcher-kit`. ldx stays at 0.8.0. The main addition is customizable launcher languages: a customer picks which
languages the launcher offers, can add their own, and can show flags in the picker. `ludix-core`, `tauri-plugin-ludix`
and `@ludix/sdk` have no changes beyond the version.

### Breaking changes at a glance

For anyone building their own launcher or checking template values with these crates and packages:

- `ludix-spec`: `launcher_text_problems` takes a third argument, `any_language: bool` (pass `false` for the old checks).
- `@ludix/launcher-kit`: `LanguageId` is now `string` (it was `"en" | "he" | "es" | "pt-BR"`), and `TextOverrides` is
  keyed by any language tag. Code that switched over the four ids, or relied on the type to rule out other values, must
  handle any tag.
- `@ludix/launcher-kit`: `Language` gains a required `flag` field (`string | null`), so code that builds a `Language`
  with a literal must add it.
- `@ludix/launcher-kit`: `launcherTextProblems` takes an optional third argument, `{ anyLanguage }`; without it the
  checks are unchanged.
- `@ludix/launcher-kit`: `isLanguageId`, `resolveLanguage`, `languageInfo` and `SettingsLauncher` follow the offered
  languages (`offeredLanguages()`), not the fixed list. Until `configureLanguages` (or `useLauncherLanguage` with a
  `languages` value) is called, the offered languages are the four ready-made ones, so nothing changes.
  `SettingsLauncher` leaves out the language row when only one language is offered.
- The editor preview (`ludix-preview-applied`) carries `languages` when the template has a `languages` option, and its
  `language` must be one of those.

### Added

- A template option type `languages` (key `languages`, no default): which languages the launcher offers, in picker order,
  the fallback, and whether the picker shows flags. A customer's own language needs a name and a direction. In a template
  with it, `textOverrides` takes any language tag, for at most 40 languages. The known languages, flag codes and limits
  are in `spec/languages.json`. `useLauncherLanguage` takes the value as its third argument; without it nothing changes.
- Flags in the language picker, when the value turns them on. The pictures (circle-flags, MIT) are in
  `@ludix/launcher-kit/flags.json`; a page registers the ones it needs with `registerFlags`. The picker is left out when
  only one language is offered.
- Fonts for customers' own languages: when a launcher font lacks a letter the language uses, `applyFont` uses the Windows
  font for all of it while that language is on. `titleStyle(font, title)` does the same for one title, by its own letters
  (`Logo` and `NewsCarousel` take the font as `titleFont`). Letter spacing is off in alphabets with joined letters. The
  letters come from the font files (`pnpm gen:font-coverage`).
- The editor preview takes any offered language as `language`, and `ludix-preview-applied` lists them (`languages`).
- `launcher_text_problems` in `ludix-spec` takes a third argument, `any_language`.

### Fixed

- Kit: text that didn't fit in Spanish and Portuguese. `ServerStatus` wraps its text in a narrow column, and its dot
  is never squeezed (it sits on the first line). `ProgressLine` puts speed and time left on a second line when the
  line is too narrow for them and the amount, instead of cutting the amount short. `Countdown` (tiles) shows the
  seconds tile only when all four tiles fit (a narrow column keeps days, hours and minutes), and its tiles are a
  little narrower (48px minimum, was 56px).
- Kit: in a small window (`mini`), the pickers and text boxes in Settings (the language, a game's launch options) no
  longer cover their label or run past their row. They get shorter when the label needs the room, and a long name ends
  in an ellipsis (the open list shows it whole). Where there is room, nothing changes.

## SDK 0.5.0 (2026-12-25)

### Changed

- "Start with Windows" writes the launcher's path in quotes and only for the current user. At start-up, an entry
  that an earlier version wrote unquoted, or for every user, is rewritten (the machine-wide copy is removed when
  the launcher runs elevated).
- A state file written by a newer client keeps the channels' last accepted `seq`, so an older signed pointer can't
  roll an install back after a newer client synced it. The rest of the file is still ignored and rebuilt.
- ludix-spec: the product-name rule and the image file-name rule above (see ldx).
- An invite link asks the player before the launcher uses it: a native "Join the Beta channel of <game>?" dialog says the
  computer's name is shared with the game's team, with Join and Cancel. Cancel sends nothing and changes nothing; a link
  that isn't a valid invite still fails without asking. The launcher needs the dialog plugin (registered by
  `ludix_launcher::with_plugins`); without it invite links are refused. `CoreOptions::confirm_invite` replaces the
  dialog (for tests). One question at a time: links that come while it is open are ignored. The question is in the
  language the page shows (the kit's `useLauncherLanguage` sends it with the new `set_ui_language` command, granted
  by `ludix-launcher:default`), else the player's stored language, else English. All four launcher languages are
  translated; in Hebrew each line is a right-to-left embedding, as the native dialog lays text out left to right. A long
  channel name is cut short.
- Faster updates with many small files. Downloads run up to 32 at a time (was 8). Files over 1 MiB are also held to
  256 MiB in flight, so large files don't swamp a slow connection or memory; one larger than that still downloads,
  beside the small ones. Large files keep connections of their own, so they never hold the ones small files reuse
  (HTTP/1.1 only: no HTTP/2, which some proxies and antivirus programs break). Retries wait a random extra amount, so parallel downloads
  that failed together don't retry together. `SyncOptions` gains `max_bytes_in_flight`; `Fetcher` gains
  `get_blob(rel, size)` (its default calls `get`).

### Fixed

- `@ludix/launcher-kit` `PlayButton`: a label too long for the button (Spanish "ACTUALIZANDO…" and Portuguese
  "ATUALIZANDO…" overflowed every template's button) shrinks to fit. One text size per language, fitted to the longest
  label the button can show (every state, the ready label, custom texts included), so the size doesn't change between
  states; the button keeps its size. It stops at `PLAY_LABEL_MIN_PX` (12px); a custom text still too long there ends in
  "…", with the whole text as the tooltip and the button's name. Re-fitted when the button resizes and when fonts load.

## SDK 0.4.0 (2026-12-24)

Crates: `ludix-spec`, `ludix-core`, `tauri-plugin-ludix`, `ludix-launcher`. Package: `@ludix/sdk`. `@ludix/launcher-kit`
is still not published, and `ludix-cli` (ldx) ships from the CDN. Every entry below is new since the published 0.3.0.
The main additions are channel values in game args, the native start-up splash on Windows, a launcher log file and no
browser right-click menu in release launchers.

### Breaking changes at a glance

- `ludix-spec`: `settings::fill_args` takes a fourth argument, the channel values (`&ChannelValues`; pass an empty
  map for none). `settings::game_args_issues` and `settings::args_issues` take a last argument, the game's channel
  value keys (`&[&str]`; pass `&[]` for none).
- New public fields, so code that builds these structs with a literal must add them: `ludix-spec`'s
  `BakedConfig.splash` (`None`) and `SystemGame.launch_vars` (`vec![]`), and `ludix-launcher`'s
  `ChannelAccess.launch_values` (an empty map). Parsing is unchanged: all three are optional in JSON.
- Release builds of launchers on `tauri-plugin-ludix` no longer show the webview's right-click menu, except in text
  fields.
- `ludix-launcher`: the window-state plugin no longer restores the main window's visibility (the other saved state,
  size, position and maximised, still is).
- `@ludix/sdk` has no breaking change: `LauncherProgress.installing` is a new optional field.

### Added (channel values and splash)

- Channel values in game args: a baked game may declare `launchVars` (`[{key, default}]`, at most 20), and its fixed
  args may use `{channel.<key>}`. `play` fills each with the channel's value, or the default when there is none or it
  is invalid. Public channels' values come from `{cdn}/p/{project}/launch-values.json` (fetched at Play within 2 s,
  cached in `launch-values.json` next to `prefs.json`; a 404 means none); a private channel's come with its `/access`
  and `/redeem` answer (`ChannelAccess.launch_values`, `launchValues` on the wire) and are kept and deleted with it. Checked at start-up, by
  the build and by the kit (`launchVarsErrors`, `checkConfig`, `checkValues({games})` with `LookGame.launchVars`).
  `settings::fill_args` takes the channel values (`settings::channel_values`); `game_args_issues`/`args_issues` take
  the game's keys. Shared cases in `spec/vectors/targets.json` (`launchVars`, and new `args` and `fill` cases).

- Native start-up splash on Windows (`ludix_launcher::run_with_splash`): the splash picture shows in a borderless,
  see-through window within tens of milliseconds of the start, before WebView2 and the page load (about 0.8 s sooner
  on a fast PC). Styles `floating` (the picture alone) and `window` (on the background colour, the launcher's size),
  from the baked config's new `splash` section (`radius` rounds the `window` style's corners). The window-state plugin
  no longer restores the main window's visibility. The template's main window starts hidden; the core shows it when the
  page calls `app_ready` (the kit's `<Splash>` does, once `ready`), not before `minMs`, or after 15 s, and fades the
  splash out. New core commands `splash_state` and `app_ready` (in `ludix-launcher:default`); kit
  `core.splashState()` and `core.appReady()`. `run` is unchanged.

### Fixed (launcher self-update: tauri-plugin-ludix, @ludix/sdk, launcher-kit)

- Launcher self-update on Windows no longer looks like a crash: the installer ends the process as it starts, so the
  kit's "Restarting the launcher…" never showed and the window just vanished after the progress bar. The plugin now
  sends a last progress event with `installing: true` (new optional field on `LauncherProgress`) and waits about a
  second before starting the installer; `useLauncherUpdate` sets `restarting` on that event, so
  `<LauncherUpdateDialog>` says the launcher is restarting before the window closes.

### Fixed (launch of a just-written game: `tauri-plugin-ludix`)

- On Linux and macOS, `launch` retries for up to about half a second when the game's executable is briefly busy
  (ETXTBSY: another thread forked while the file was open for writing, as when one game updates while another
  starts). Other launch errors fail at once, as before.

### Changed (no browser right-click menu: tauri-plugin-ludix)

- Release launchers no longer show the webview's own right-click menu (Back, Reload, Inspect, …). Text fields, text
  areas and editable content keep it, so players can still paste (an invite code). Debug builds keep it everywhere.
  The plugin installs it as a webview init script (`context_menu::script`), so every launcher on the plugin gets it;
  a page's own `contextmenu` handlers still run.

### Added (launcher log file: tauri-plugin-ludix, ludix-launcher)

- Launchers write `launcher.log` in the app's log folder (`%LOCALAPPDATA%\<identifier>\logs` on Windows): a start
  line (identifier, launcher channel, API and CDN hosts), failed checks/updates/repairs/launches/launcher updates,
  and the private-channel and start-up problems that went to stderr, which a release launcher doesn't have. One
  line each with UTC time, launcher version and area; 1 MB then `launcher.1.log`; query strings, tickets, codes,
  credentials, tokens and device hashes are redacted; a line that can't be written is dropped. `diag::log` for Rust
  code; release builds only (debug builds print on stderr).

## SDK 0.3.0 (2026-12-20)

The first crates.io release since 0.2.1, and the first of `ludix-spec`. Crates: `ludix-spec` (new), `ludix-core`,
`tauri-plugin-ludix`, `ludix-launcher`. Packages: `@ludix/sdk` (now on npm), `@ludix/launcher-kit` (not published).
`ludix-cli` is not on crates.io: ldx ships from the CDN. Every entry below is new
since 0.2.1. The main additions are private channels (invite codes, per-channel installs), template customization
options, launcher widgets and the launcher update dialog.

Corrected 2026-12-24: this section used to list the launcher log file, the blocked right-click menu and the ETXTBSY
launch retry. None of them is in the published 0.3.0 crates (built from bd79ecb); they are in 0.4.0.

### Breaking changes at a glance

- `tauri-plugin-ludix`: the `Ludix` operations (`check`, `update`, `repair`, `verify`, `status`, `cancel`,
  `launch`, `launch_with`, `installed_release`) take `channel: Option<&str>` as their second argument. Pass `None`
  for the default channel, which behaves as before.
- `ludix-launcher`: `BakedConfig` moved to the new `ludix-spec` crate (re-exported at its old path).
  `plugin_config()` is now a method of the `PluginConfig` trait, so add `use ludix_launcher::PluginConfig;`.
- Prefs keep launch-option choices per game: `Prefs.choices` became `Prefs.gameChoices` (old saved prefs are read
  and rewritten).
- The baked config refuses `system.games[].project` / `.channel` outside `^[A-Za-z0-9_-]+$`.
- `ludix-core`: an update in a newer manifest format than the client reads now fails before anything is
  downloaded; `.ludix/state.json` carries a `schema` field.

### Added (launcher update dialog: launcher-kit)

- `useLauncherUpdate({ mode: "prompt" })`: an update found asks the player first (`prompting`) and the game update
  waits until they pick Update now or Later (`later()`, then `deferred`). `mode: "auto"` is the old `autoInstall: true`
  (still accepted; `mode` wins); the default is still `manual`. New fields `restarting`, `prompting`, `deferred` and
  `later` are optional on `LauncherUpdateController`, so hand-made controllers still fit.
- `<LauncherUpdateDialog update busy?>`: a dialog in the page's theme (palette, fonts, accent fill) with the version,
  a big Update now and Later; Esc and a click outside are Later. While the update installs (in every mode) it shows the
  download's progress and then "Restarting the launcher…", and nothing closes it, so the restart doesn't look like a
  crash. `busy` (the game updating or running) disables Update now with a line saying why. A failed install shows a
  plain line with Retry and Later, no technical detail.
- `LauncherUpdateNotice`: after Later, "Launcher 1.5.0 is ready · Update now"; `ProgressLine` disables it (and Retry)
  while the game is running too, and while its new `busy` prop is set (e.g. another game updating on a multi-game page).
- `DialogContent` takes `closable={false}` (no ✕).
- Launcher text: `selfUpdate.title`, `.body`, `.bodyNoVersion`, `.updateNow`, `.later`, `.busy`, `.downloading`, `.restarting`, `.ready`
  in en, he, es and pt-BR (`spec/launcher-text.json`, so customers can override them).
- Browser mock, `launcher-update` scenario: installing downloads for about 2.4 s, the restart takes 1.5 s, and the
  page then carries on up to date (it used to fail the install); setting the scenario again finds the update again.
  Other scenarios still fail it.


### Added (launcher widgets: launcher-kit, ludix-launcher)

- `ServerStatus` without `url` shows the status the owner publishes from the console (`p/<project>/status.json`:
  online, maintenance or offline, an optional message, and the player count their game server pushes); with `url` it
  reads a status endpoint as before. A template that renders `<ServerStatus />` (or `url={undefined}`) now shows the
  published status where it showed nothing; guard it with the template's own option to keep it hidden. New `PlayerCount` (badge or big number, with the maximum), hook `useGameStatus`.
  The core reads the file (new command `game_status`, launcher or per game; 404 or a status it does not know hides the
  widgets).
- `Countdown` to an ISO time (an offset-less time is UTC, so every player counts to the same moment), with an ended
  label or `hideWhenEnded`.
- `Discord`: a Join button for a vetted invite and, with a server id, the server's name and online count. The core reads
  Discord's public `widget.json` (new command `discord_widget`); nothing from Discord loads into the page.
- `Trailer`: YouTube, Vimeo or video links open in the player's browser; nothing remote loads into the page.
- `<Widgets value slot gameId?>` renders one slot of a `widgets` option in list order; `label`s become headings that
  hide with their widget.
- Preview mocks `mockGameStatus`, `mockDiscord`, `mockCountdownTarget`, `mockTrailer`; the browser mock answers
  `game_status` (`content.status`, per game too) and `discord_widget`. Texts in en, he, es and pt-BR.

### Added (customization options: launcher-kit, spec)

- New option types `theme`, `palette`, `font`, `media`, `position`, `sections` and `widgets`, plus a top-level
  `unsupported` list, in `template.schema.json` and `fonts.json` (the catalogue a `font` option picks from).
  `checkTemplate` and `checkValues` apply the same rules, paths and messages as the build (`media` values in a preview
  are `data:` or `blob:` URLs, videos as `video/mp4` or `video/webm`).
- `applyTheme(mode)` sets `data-theme` (dark or light) on `<html>`. `system` follows the computer live, and `useTheme`
  gives the effective theme in React. `applyPalette(option, value, mode)` sets `--lk-<role>` for the effective mode,
  using each role's default where the value leaves it out. `styles.css` has light defaults under
  `[data-theme="light"]`.
- `applyFont("display" | "text", id)` sets `--lk-display` or `--lk-body` (new: the body font, `font-body`) from the
  11-font catalogue (`FONTS`, `fontStack`). All 11 fonts are bundled with their Hebrew fallbacks: 6 new @fontsource
  packages, and their OFL licences ship in `fonts/`. `applyTitleFont` is unchanged.
- The kit's components paint only from theme variables (white and black tints are now foreground and background
  tints), so they read in light mode. Templates' own fixed white/black classes need the same pass.
- `<BackgroundMedia src kind? poster?>` shows a picture, or a video that is muted, looped and inline, with a still for
  reduced motion. `<Splash image background? minMs? ready?>` shows for at least `minMs` and until ready, then fades.
  `splashMs("short" | "normal" | "long")` gives 1, 2 or 3 seconds.

### Added (Play re-checks: launcher-kit)

- `useGame().play()` checks for a newer release first (`check({ timeoutMs: 3000 })`). A newer release is installed
  the normal way (`updating` with progress, `version` set) and the game then starts, in the same `play()`; a failed,
  stale or cancelled update does not start the game and ends like `update()` (error / idle). A failed, timed-out or
  stale check starts the installed version with no error. No `checking` state while Play checks. Private channels
  are checked the same way, through the channel's handle.
- Background checks in `useGame`: while `ready` and not busy, a check when the window regains focus (`focus`, or
  the page becoming visible) and every 15 minutes, at most once per 2 minutes per game and channel (shared by every
  mounted hook), bounded to 10 s. Quiet: no `checking` state and no error (a `ready` hook ignores the plugin's
  `checking` events for work it does not drive). A newer release sets `available` and the state `idle` (Play reads
  UPDATE), for every hook of that game and channel; found while the game runs (or an action is busy), `available` is
  set at once (e.g. Realms' rail flag shows during play) and the button reads UPDATE once the game exits. Listeners
  and the interval stop on unmount and on a channel change.
- `GameController.installed`: true once the hook knows the channel's copy is installed (it was `ready` or `running`,
  or an update finished). `PlayButton` skips `onInstall` for `idle` + `available` only when `installed` is set: a
  check of a channel with nothing installed also reports `available`, and must still ask first.
- Browser mock: an update installs the game's `updates` entry, so the next check is up to date.
- Play waits at most about 3 s in all (the plugin's 3 s limit, plus 250 ms on the page so the plugin decides): with a
  background check in flight it uses that check's answer if it comes in time (no second check), else it launches the installed version and the background check goes on. `update`,
  `repair` and `check` wait for a background check in flight instead of being refused as busy. An action whose
  channel changed meanwhile leaves the new channel's state alone, and Play then does not launch.

- `PlayButton`: reads UPDATING… (with its spinner) instead of STARTING… while Play installs a newer release; in `idle`
  with `game.available` and `game.installed` set it calls `game.update()` even when `onInstall` is given.

### Changed (launch during a check: `tauri-plugin-ludix`)

- `launch` is admitted while the game (or a game sharing its folder) has only a `check` in flight; the state shows
  `running` and stays `running` when the check ends. `update`, `repair` and `verify` in flight still refuse it with
  `Busy` (a launch writes launch-option files a verify could report as changed). (A `check` started while the game
  runs was already allowed; this is the reverse order.)

### Added (bounded check)

- A check that gives up quickly. `tauri-plugin-ludix`: `Ludix::check_within(id, channel, Duration)` and the `check`
  command's optional `timeoutMs`. When the time runs out the check is dropped, the game is free again at once (a
  `launch` right after is not refused as busy), the state returns to idle, and the call fails with a `Network` error
  ("check timed out"). `@ludix/sdk`: `game(id).check({ timeoutMs })`. Without a limit `check` behaves as before.
  Private channels are checked the same way, through their own remote.

### Changed (breaking: private channels, Rust API)

- `tauri-plugin-ludix`: the `Ludix` operations take the channel as their second argument, `channel: Option<&str>`:
  `check`, `update`, `repair`, `verify`, `status`, `cancel`, `launch`, `launch_with` and `installed_release`. Pass
  `None` (or the game's baked channel name) for the default channel, which behaves exactly as before. A Rust host
  calling `app.ludix().update(..)` and the others must add `None`. JS, configs and the default channel's events are
  unchanged.

### Added (private channels: launcher-kit)

- `useChannels(gameId).loaded`: false until the first `access_status` answer (or failure, or null) is applied, then true.
- `PlayButton` prop `onInstall`: called instead of `game.update()` on a press in `idle`.
- Browser mock: `BrowserMockOptions.notice` and `mockNoticeFromUrl()` (`?notice=unlocked | unlock-failed | access-ended`) raise one channel notice in the `invited` scenario.
- `ChannelPicker`'s trigger has a maximum width per size (mini `max-w-32`, compact `max-w-56`, standard `max-w-64`) and truncates a long channel label, so Play stays visible in the Mini window.
- After a successful `core.removeChannel(game, channel)` (Settings → Game, the access-ended notice, or any caller), every `useGame(game, channel)` starts over from `idle` and reads its status again, so Play on a removed channel asks to install (`onInstall`) instead of failing and re-downloading. New export `onChannelRemoved(cb)` for the same signal.

### Added (private channels: `ludix-core`)

- `PlayFetcher` (`ludix_core::play`): reads a private channel through the player API (`{api}/play/v1/...`) with a
  device credential (`with_device`) or a token (`with_token`), `for_channel(project, channel)`. Pointer, manifest,
  signature and notes come from the API; blobs from the short-lived URLs `/urls` hands out, with no credential
  headers. The API client never follows redirects; expired or refused URLs are refreshed in batches. 401 is
  `CoreError::AccessDenied(code)`, another 4xx with a code is `CoreError::Play { status, code, message }`.
- `Fetcher::prepare(rels)` (default: nothing): `sync` calls it once after planning with the blobs it will really
  download, so a `PlayFetcher` asks for their URLs in batches of 500.
- Seeding: `SyncOptions.seed_from` (install folders): files a sibling install already has (same hash in its
  `.ludix/state.json`, unchanged on disk) are copied, checked and renamed into place instead of downloaded. The seed
  is only read. Progress counts the copied bytes first.
- `ludix_core::uninstall::remove_install(dir)`: removes the files an install's `state.json` lists (never through a
  link or outside the folder), then its emptied folders and `.ludix/`, then the folder if nothing is left; reports
  what stayed. `Busy` while the install is locked.

### Added (private channels: `tauri-plugin-ludix`)

- Per-channel operations: `game(id, "beta")` in `@ludix/sdk` and the `channel` argument of the `status`, `cancel`,
  `check`, `verify`, `update`, `repair` and `launch` commands act on that channel's own install, alongside live (each
  channel has its own state; nesting folders conflict like games sharing one). Its events carry `channel`; the default
  channel's never do. A channel's update seeds from live's install.
- `config::channel_dir(live, label)`: a channel's folder is the sibling `<live folder> (<Label>)`; `NeedsChoice` when
  live is a drive root or the label can't name a folder. `Ludix::set_channel_dir`, `channel_install_dir`,
  `set_remote` (a channel's own fetcher), `cdn_fetcher(project)` (the plugin's own CDN fetcher, for a channel made
  public again) and `clear_channel(game, channel)` (its managed files, `{leftFiles}`; never
  the default channel). Channel names other than the baked one must be `^[a-z0-9][a-z0-9-]{0,31}$`.
- `Ludix::set_channels_need_remote(true)`: a channel other than the default one with no remote is refused with
  `AccessEnded` before any request, so a private channel is never read from the public CDN path.
- The `AccessEnded` error kind (also in `@ludix/sdk`'s `ErrorKind`): the server no longer lets this computer get a
  private channel. Inside a channel operation its message is for the player ("Your Beta access has ended.").

### Added (private channels: `ludix-launcher`)

- `system.api` (optional, https or a loopback http URL) turns private channels on. Without it nothing below runs and
  the launcher starts as before.
- The access store: one credential per invite in `access.bin` (DPAPI, current user), the last known access beside it,
  and a per-project device hash (SHA-256 of the MachineGuid and the project id).
- Invite links: the launcher registers `ludix-<launcher project>://` for the current user (under HKCU) at each start and handles
  `unlock?t=&game=&channel=` (nothing else) from its arguments or a second start (`tauri-plugin-single-instance`):
  it redeems the ticket, stores the credential, selects the channel and emits `ludix://unlocked`, else
  `ludix://unlock-failed` with the player text. `--channel <name>` / `--game <id>` open a channel; a locked one opens
  live with `ludix://channel-locked`; an unlocked one sent to a running launcher (a desktop shortcut) selects it and
  emits `ludix://channel-selected` `{game, channel}`. Losing access switches the game to live and emits
  `ludix://access-ended` (`{game, channel, label, installedBytes}`); its files stay. Offline, the last known access
  is used.
- An unlocked channel the studio made public again (`private: false` in `/access` and `/redeem`; a missing flag
  means private) is read from the public CDN like the default channel, without the credential, after the same access
  check.
- The installer doesn't register or remove the scheme yet: that comes from `ldx launcher build` with templates 1.2.0
  (Part E). Until then the scheme exists from the launcher's first start, and uninstalling doesn't remove it
  (ruling R14).
- Technical failures of the channel commands (and of `check`/`update`/`repair`/`verify`/`launch` on a private
  channel) reach the player as "Something went wrong on our side. Try again."; the detail is logged. `Busy`,
  `GameRunning` and `AccessEnded` keep their kinds. A saved `channelDirs` folder that can't be used any more
  (e.g. it now overlaps live) is never swapped for another: the channel needs a folder choice (`needsChoice`).
- `/redeem` gets the computer name trimmed and cut to at most 255 characters; its `invalid_request` is shown as the
  our-fault text.
- Commands (in `ludix-launcher:default`): `access_status`, `set_channel`, `forget_access`, `channel_install_info`,
  `set_channel_dir`, `remove_channel`, `create_channel_shortcut` and `take_channel_notices` (the events raised before
  the page asked). `play` takes an optional `channel`.
- `create_channel_shortcut` puts "<Game> (<Label>).lnk" on the desktop, opening the launcher with `--channel`.
- Prefs: `selectedChannels` and `channelDirs` (optional; `installDirs` stays live's folder; `set_prefs` ignores both).

### Added (private channels: `@ludix/launcher-kit`)

- `useChannels(gameId)`: `{channels, all, current, channel, offline, select, refresh}`. One shared copy: it subscribes
  to the four channel events (and `ludix://channel-selected`, which re-reads the channels), then calls
  `take_channel_notices` once, then reads `access_status`. `channel` is undefined for the default channel, for
  `useGame(id, channel)`. The channel components show `Busy`/`GameRunning` as their kind's text and an ended
  access as "Your <Label> access has ended."
- `useGame(id, channel?)` and `core.play(gameId?, channel?)` act on a channel's copy; a change of channel starts over
  from `idle`.
- `ChannelPicker` (`size`: `standard`, `compact`, `mini`; nothing while only one channel is available),
  `ChannelAccessSection` (in Settings → Game: Add desktop shortcut, Remove Beta from this computer, Leave Beta; no
  input field), `UnlockedNotice`, `ChannelInstallNotice` ("Beta needs 12.4 GB. 80.0 GB free on D:", Install, Change
  folder) and `AccessEndedNotice` (Remove Beta files, Keep for now). Every Remove and Leave asks first in a plain
  dialog ("Removes Aurora Online (Beta) from this computer" / "You'll lose access to Beta on this computer", Cancel
  and the action's own button); `ChannelAccessSection` and `AccessEndedNotice` take an optional `gameName` (else the
  install folder's name); `AccessEndedNotice` also takes `config`. `gameDisplayName(config, gameId)` gives `values.games[id].name`, else `serverName`; `SettingsGame` uses it. Keep for now needs no confirmation.
- `core` binds the channel commands; `ChannelInfo`, `GameAccess`, `ChannelInstallInfo` and `ChannelNotice` types.
- `channels.*` texts in English, Hebrew, Spanish and Portuguese (Brazil), overridable through `launcherText`
  (`launcher-text.json` regenerated).
- The browser mock's `invited` scenario (`?mock=invited`, the editor's `ludix-preview-state`): every game has Live and
  Beta. The other scenarios answer as before.

### Added (`@ludix/launcher-kit`)

- `PREVIEW_WINDOWS` has the `wide` (1280×760) and `mini` (560×480) windows, so the site's preview and the console's
  editor preview show them at their true size.

### Added (config)

- `system.site` (optional): the Ludix site the launcher's "Powered by Ludix" link opens, baked per environment like
  `cdn`. The core reports it as `config().site` (no trailing slash), `https://ludix.gg` when absent; it must be an
  http(s) URL with a host. `@ludix/launcher-kit`'s `SettingsAbout` links there (`poweredByUrl`, falling back to
  https://ludix.gg with an older core).

### Added (`ludix-spec`)

- A Tauri-free crate shared by `ldx` and the launcher: the baked config (`BakedConfig`), launch-option patterns and
  web URL checks (moved from `ludix-launcher`, which re-exports them at their old paths: `ludix_launcher::spec`,
  `::args`, `::web`), plus the template and build-config checks (`template::check_template`, `check_values`,
  `resolve`), including the `gradient` option type.
- `ludix-spec` checks `system.site` too (in `BakedConfig::check` and in `ldx launcher check` / `check-values`), and
  now carries the settings-target rules (`ludix_spec::settings`, re-exported as `ludix_launcher::settings`); the
  launcher keeps the target writer (`targets`).

### Added (launcher core, `ludix-launcher`)

- `release_notes`: a game's channel notes (`p/<project>/notes/<channel>.json` on the baked CDN, 2 MB cap):
  `{updatedAt, channel, releases: [{releaseId, version, publishedAt, markdown}]}`, newest first.
- `unseen_release_notes` / `mark_release_notes_seen`: the installed release's notes until the player has seen them,
  remembered per channel in `release-notes-seen.json`. A fresh install records the installed release and shows
  nothing. All three are in `ludix-launcher:default`, so a template's capability needs no change.
- `tauri-plugin-ludix`: `installed_release(id)` (Rust only) reads the installed release id.

### Added (`@ludix/launcher-kit`: languages)

- The kit's launcher text in English, Hebrew, Spanish and Portuguese (Brazil) (`he`, `es`, `pt-BR` are
  machine-written and await native-speaker review). `LANGUAGES` lists the four as `{id, label, dir, locale}`.
- Which language shows: the player's stored choice, else the first system language (`navigator.languages`) that maps
  to one (`es-MX` → `es`, `iw` → `he`, `pt-PT` → `pt-BR`), else the customer's fallback, else English
  (`resolveLanguage`). A template calls `useLauncherLanguage(fallback)` once at its root; it sets the kit's language
  and `<html lang dir>`. The Settings picker lists "System default (<language>)" first and switches at once.
- `setLanguage` / `getLanguage` / `useLanguage` (re-renders on a switch), `languageInfo`, `applyDocumentLanguage`,
  `ltr(text)` (Unicode isolates around a version or size under a right-to-left language; a no-op otherwise).
- Numbers and dates follow the language with Latin digits (`formatCount`, `formatBytes`, release and news dates).
- Errors: in English the core's message as before; in another language the error kind's text, with the core's message
  as the tooltip (`errorText`). New keys for the carousel's Previous / Next and for Games / Update / Done.
- Right to left: the kit's components use logical CSS and mirror under `dir="rtl"` (carousel direction and arrows,
  progress fills, switch, settings tab keys). `scripts/check-logical-css.mjs <folders>` fails on physical-direction
  styles; templates run it too.
- Hebrew fonts: the Hebrew subsets of Heebo (body, sci-fi, modern) and Frank Ruhl Libre (fantasy), after the Latin
  face in each stack, so Latin text is unchanged (about 40 KB).
- `useLauncherLanguage` applies the language before paint and remembers the fallback, so the picker's "System
  default" agrees with it without a second prop. Stored, system and fallback tags all match loosely (`he-IL` → `he`,
  a template option's `pt-br` → `pt-BR`).
- Previews show a language without saving it: `setPreviewLanguage(id)`. The editor's `ludix-preview-values` takes an
  optional `language` (`en`, `he`, `es`, `pt-BR`; another is `/language` invalid); the site embed takes `?lang=` and
  `language` on its `ludix-preview` message (live, and kept when the embed switches demo game).
  The editor's `ludix-preview-ready` lists the ids it takes as `languages`.
- Changed: `type Language` now comes from the i18n module with `id: LanguageId` (one of the four). A template that
  passed its own `{id: string, label}` list to `SettingsModal`/`SettingsLauncher` should drop the prop (all four are
  offered) or type its ids as `LanguageId`. English sizes are rounded by `Intl` now (`0.15 MB` shows `0.2 MB`, was
  `0.1 MB`).

### Added (text overrides)

- A template option type `launcherText` (key `textOverrides`, no default, not inside `perGame`): the customer's
  replacements for the launcher's own text, `{<language>: {<key>: text}}`. `t()` shows the override in the current
  language, else the built-in text of that language, else English. A template passes the value as
  `useLauncherLanguage(fallback, overrides)` (or calls `setTextOverrides`).
- Rules, shared by every checker: the four language ids, known keys, exactly the built-in English text's `{…}`
  placeholders, at most 120 characters, not empty, no control characters. `launcherTextProblems(value, path)`;
  `checkValues` and `ludix-spec`'s `launcher_text_problems` (used by `ldx`) apply it; the kit ignores a text that
  breaks one (the built-in one shows). `ludix-spec` bundles `launcher-text.json` (`LAUNCHER_TEXT_JSON`).
- `spec/launcher-text.json` (from `launcherTextSpec()`, `pnpm gen:launcher-text` in the kit; a test fails when stale):
  keys, placeholders, the built-in texts in every language, `maxLength`, and `renamed` (old key → new key, for Upgrade).
  Cases in `spec/vectors/launcher-text.json`.
- The editor's `ludix-preview-ready` carries `launcherText` (the same object) when the template has the option.

### Added (`@ludix/launcher-kit`)

- `scripts/ensure-built.mjs --force` always builds the kit. It runs the kit's own `build` in the kit's folder, so it
  works from a folder outside the pnpm workspace, such as the stage `ldx launcher build` makes; a template's `kit`
  script is now `node node_modules/@ludix/launcher-kit/scripts/ensure-built.mjs --force` (`pnpm --filter` matched
  nothing there and exited 0, so a build on a clean checkout failed with the kit's types missing).

- The editor preview takes several games, for a template with a `perGame` option: `ludix-preview-values`
  carries the launcher's `games` (checked, and passed to `checkValues` as `gameIds`), `ludix-preview-content`
  carries each game's own `games: {<id>: {news, welcome, notes}}`, and `ludix-preview-select` opens a game.
  `pageConfig` and `publicConfig` get the game ids as a second argument, and `PreviewEditorOptions.onSelect`
  is new; `editorGameIds` and `cleanGameContent` are exported. A template without a `perGame` option ignores
  all three.

- A `gradient` option type (`template.schema.json`, top level and in a `perGame` item, not in a list item; no
  `default`). Its value is `{angle, stops: [{color, at}]}`: `angle` a whole number 0–359 (CSS degrees), 2 to 4 stops,
  `color` `#rrggbb`, `at` a whole number 0–100 that never goes back. `checkValues` checks it with the build's
  messages; `gradientProblems(v, path)` is the check on its own.
- `applyAccentGradient(g)` paints `<PlayButton>` and the fills of `<ProgressLine>` and `<ProgressBar>` with the
  gradient (`--accent-fill`, on `<html>`), Play's text in black or white by the worst-case contrast over the stops
  (`gradientForeground`). Without a gradient (or with a bad one) it clears them and they go back to the solid accent.
  Also `gradientCss(g)` and `isGradient(v)`.
- `installPreviewEditor({window})`: a template with its own window size (no `windowSize` option, such as Chronicle)
  reports that window in `ludix-preview-ready`, instead of the standard one.
- `useReleaseNotes()`, `<ReleaseNotes>` (newest notes in full, older ones collapsible) and `<WhatsNew>` (a
  one-time "What's new in <version>" dialog; pass `useGame().version`). Outside Tauri both use
  `mockReleaseNotes()`.
- `core.releaseNotes()`, `core.unseenReleaseNotes()`, `core.markReleaseNotesSeen()`; `useContent` and `useCdn`
  are exported for custom content.
- `<ReleaseNotesDialog open onOpenChange>`: every release's notes in a dialog, for `WhatsNew`'s `onShowAll` in a
  template with no notes page.
- `WelcomeNotice` `onDone`: called once the notice is closed, or once it is clear it won't show (seen, empty,
  disabled; after the fetched message loads), so a page can hold `WhatsNew` until then.
- Console editor mode (`installPreviewEditor`): `ludix-preview-content` takes `notes` (the channel's ChannelNotes,
  checked by `cleanNotes`), and `ludix-preview-state` takes `whatsnew` (ready, with "What's new" open on the newest
  notes). Templates ask `previewNoticeOpen("whatsnew")` whether a preview build may open the dialog (its URL flag or
  the editor).
- The browser mock serves release notes: `content.notes` (default `mockReleaseNotes()`, `null` for none); the
  newest is unseen until `markReleaseNotesSeen`.

### Added (`@ludix/launcher-kit`)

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

### Added (per-game launchers)

- Template format: a `perGame` option (`{key: "games", type: "perGame", label, item: [...]}`) gives every game of
  the launcher its own values; `values.games` maps each `system.games` id to that game's values. At most one per
  template; `item` takes every option type except `perGame`, with at most one `launchOptions`, and a template with
  per-game launch options has no top-level `launchOptions` option. `checkTemplate()` checks it.
- Baked config: `gameLaunchOptions` (game id → launch options, at most 10 each). A game's options are its entry, else
  `launchOptions` for the first game. Every game with options accepts the core's argv. `config` returns
  `gameLaunchOptions`; kit `launchOptionsFor(config, gameId)`.
- `news` and `welcome` take an optional `gameId` and then read that game's project
  (`p/<game project>/news.json`, `welcome.json`); without it, the launcher's project as before. An unknown game is
  `NotConfigured`. Kit: `core.news(gameId?)`, `core.welcome(gameId?)`, `useNews({gameId})`, `useWelcome({gameId})`,
  and a `gameId` prop on `NewsCards`, `NewsList`, `NewsCarousel` and `Welcome`. The browser mock takes
  `content.games[<id>].{news, welcome}`.
- `play(gameId)` builds the argv from that game's options and choices; `SettingsGame` shows the options of the game
  it is given.
- `checkValues(template, values, {gameIds?, skipMissingImages?})` checks `values.games` (keys against `gameIds`, each
  entry against `item`, images through `previewImageProblem`); `skipMissingImages` replaces the editor's own filter
  for required images not picked yet, also inside games. The browser mock's `MockContent.games` (also through
  `updateBrowserMock`) serves a game's own news and welcome.

### Added (fixed game args and settings targets)

- Config: `system.games[].args` (fixed arguments, at most 20, with `{option-id}` placeholders; `{{`/`}}` escape)
  and `system.games[].registryKey` (under `HKCU\Software`). Fixed args come before the options' own args.
- Launch options: a checkbox may have `argsOff` and `valueOn`/`valueOff`; a select choice may have `value`; any option
  may have `target` (ini, json or registry), written by `play` just before launch. A text option with a target, or one a fixed arg uses as a placeholder, may
  have an empty `argTemplate`. JSON targets are rewritten with keys sorted.
- Rules and shared cases in `spec/vectors/targets.json`, run by the core, validate.py and the kit
  (`gameArgsErrors`, `registryKeyErrors`, `optionSettingsErrors`, `crossErrors`, `isFilePath`;
  `checkValues(..., {games})` checks a look's game args, registry key and cross rules, and refuses `gameIds` with
  `games`).

### Changed (breaking)

- `ludix-launcher`: `BakedConfig::plugin_config()` is now the `PluginConfig` trait's method (`BakedConfig` moved to
  `ludix-spec`, which has no Tauri types). Code that calls it adds `use ludix_launcher::PluginConfig;`.
- Prefs keep launch-option choices per game: `Prefs.choices` is replaced by `Prefs.gameChoices`
  (`{<gameId>: {<optionId>: choice}}`). A saved `prefs.json`, or a `set_prefs` call, with the old `choices` map is read
  as the first game's choices, and the next save writes the new shape. Page code that read or wrote
  `prefs.choices` must use `prefs.gameChoices[gameId]`; `usePrefs().save({gameChoices})` merges per game and option.
- The baked config refuses a `system.games[].project` or `.channel` outside `^[A-Za-z0-9_-]+$` (both name content
  files on the CDN); `config.schema.json` has the same patterns, also for `system.launcher.project`.

### Changed

- `PlayButton` is a flat button with square corners in the display font (was rounded, system font).
- `ludix-core`: `.ludix/state.json` carries `"schema": 1` (`state::STATE_SCHEMA`). A file without it is schema 1; a
  file from a newer writer (a newer `ldx` or launcher synced the same folder) is ignored instead of trusted, so the
  next sync hashes the install again and rewrites the file in its own format. `model::SCHEMA` is public, and an
  update in a newer format than the client reads fails with "this update uses format version N, but this client
  reads version 1 only; update the launcher (or ldx)" before any game file is downloaded or written.

### Added (news and welcome)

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
