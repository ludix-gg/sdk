# Template and build-config schemas

- `../template.schema.json` is the schema for a template's `template.json`.
- `../config.schema.json` is the schema for the build `config.json`.
- `valid/` and `invalid/` hold fixtures. Each invalid fixture breaks exactly one rule.

Both schemas are JSON Schema 2020-12 and are the single source of truth. Validate through
`checkTemplate()` and `checkConfig()` from `@ludix/launcher-kit`, which run the schema and then the
extra rules below. Plain schema validation alone is not enough.

## Rules the schema encodes

Ids, keys and semver patterns; the optional `features` array (unique non-empty strings, each up to 64 characters, at most 20; `privateChannels` is the one known value, others are allowed); the option types and their per-type limits; URL options and defaults are
http/https only; `list` requires `maxItems` (at most 20); launch options are at most 10; a `text` launch
option's `maxLength` is at most 200; its `argTemplate` has exactly one element containing `{value}`
(`contains` with `minContains`/`maxContains` 1) and no element contains `{value}` twice.
`config.schema.json` requires at least one game and game ids matching `^[a-z][a-z0-9-]{0,31}$`.

## Rules JSON Schema cannot express (checked by `checkTemplate()` / `checkConfig()`)

- Option `key`s are unique within `options`, and within a list's `item` fields.
- Launch option `id`s are unique, and choice `id`s are unique within a `select`.
- A `select` option's `default` is one of its `choices`, and a `select` launch option's `default` is one
  of its `choices`.
- A `text` option's `default` is no longer than its `maxLength`.
- A `text` launch option's `pattern` is a valid regex, and its `default` fits `maxLength` and matches
  `pattern`.
- Game ids in a build config are unique.
- A `theme` option's `default` is one of its `modes`; a `position` option's `default` is one of its `positions`.
- A `font` option's `fonts` are ids in `../fonts.json`, and its `default` is one of its `fonts`. Only a font in a `perGame`
  item may have no `default`: a game without one of its own has the launcher's.
- A `palette` option's colour (role) ids and preset ids are unique; each preset sets every declared colour, and no
  other, in both `dark` and `light`.
- A `sections` option's section ids, and a `widgets` option's slot ids, are unique.
- At most one `theme`, `palette`, `sections` and `blocks` option (top level; the schema keeps them out of `perGame` items),
  and at most one `widgets` option per options level (top level, and each `perGame` item).
- `unsupported` features are unique, and a template does not list a feature whose standard option it has (`theme`,
  `palette`, `titleFont`, `bodyFont`, `background`, `logoPosition`, `sections`, `navigation`, `windowShape`,
  `windowSize`, `widgets` by the same key; `splash` by `splashImage`).

Customization fixtures (the contract is `docs/superpowers/specs/2026-12-15-launcher-customization-options-design.md`
in the root repo): `valid/customization.json`; `invalid/theme-*`, `palette-*`, `font-*`, `position-default`,
`sections-*`, `widgets-*`, `unsupported-*` (one rule each) and `invalid/pergame-{theme,palette,sections}.json` (the
schema refuses these).

## Per-game options (`perGame`)

A launcher with several games gives each its own values through one option `{key: "games", type: "perGame", label,
item: [...]}`. Its value is an object whose keys are exactly the ids of `system.games`, each holding that game's
values for `item` (issue paths `/values/games/<id>/<key>`). Rules: at most one, key `games` (schema), no `default` or
`required` on it (schema), no `perGame` inside `item` (schema); item keys unique, at most one `launchOptions` in
`item`, and a template with per-game launch options has no top-level `launchOptions` option. Item options follow
their own rules (defaults, choices, the `links` convention). A per-game `icon` is a picture; the installer icon still
comes from the top-level `icon` option. The build bakes each game's `launchOptions` into the core's
`gameLaunchOptions`.

Fixtures: `valid/realms-like.json`, `invalid/pergame-*.json`.

## Launchers made of blocks (`blocks`)

One top-level option `{key: "page", type: "blocks", label, help?, group?}` makes the launcher out of blocks. It has no
default and always needs a value (`required value missing`). At most one; not inside `perGame` (schema).

```jsonc
{
  "start": "hero",                       // id of the arrangement it started from
  "settings": { "shadeStart": 40 },      // the page's own settings
  "blocks": {                            // every block, placed or not; ids like "b1"
    "b1": { "type": "news", "name": "Big news", "games": ["aurora"], "settings": { "count": 4 } }
  },
  "sizes": {                             // where blocks sit: large, compact, mini
    "large": {
      "window": { "width": 1200 },       // the owner's window, in place of the `windowSize` choice's own
      "behindTitleBar": true,            // the page runs up behind the title bar
      "settings": { "focusX": 65 },      // page settings of this size only
      "titleBar": { "layout": {}, "padding": 0, "children": [] },
      "page": { "layout": { "arrange": "column" }, "padding": 32, "children": [
        { "id": "b1", "width": "fill", "textSize": 24, "settings": { "count": 2 }, "free": { "x": "end", "y": "bottom", "dx": 32 } }
      ] }
    }
  }
}
```

`../blocks.json` is the list of blocks, settings, placement values, limits, labels and defaults; both checkers and the
console's editor read it. A setting left out has its default. Rules in code (`blocksProblems()`, `blocks_problems()`),
with their messages and cases in `../vectors/blocks.json`. A template with this option has a `windowSize` option only
as a select with a default, whose choices are in `windowSizes`.

- **The window** opens at the size of the `windowSize` choice (`windowDefaults`). An arrangement's `window` gives its
  own `width`, `height` or both, within `windows`. Players can't resize it.

- **Colours** are `#rrggbb`, one of the launcher's colours (`colors`), or `{dark, light}` of two of those. **Fonts**
  are ids in `../fonts.json`, or `title` / `body` for the launcher's own. **Sides** are one number or an object with
  every part, in reading direction (`start` is the right side in Hebrew).
- A block is placed at most once in a size. A block that isn't placed in a size is simply not there; it keeps its
  settings. Only containers have `layout` and `children`. Text size and padding belong to the placement, so each size
  has its own.
- **Settings** are the same in every size, except those a placement lists in its own `settings`: any but pictures.
- **The frame** is the block's own outer box; for Play, Button and the channel picker it is the button itself, whose
  colour is `color` (they have no `background`). `auto` is what the block looks like by itself: its `shape`'s corners, a
  card for Discord. `none` or 0 takes that away.
- **`free.dx` and `free.dy`** point inwards from the edge the block is attached to, and towards the end and the bottom
  from the centre.
- The title bar takes only blocks marked `titleBar`, none placed freely.
- `games` shows a block for those games only. Blocks marked `everyGame`, and containers holding one in any size, can't
  have it.
- **The size that is built** follows the `windowSize` value or its default (`windowSizes`; `large` without that
  option). It must be there and hold a Play button, and a Game list when the launcher has several games. The other sizes
  may be missing.
- An unfinished block is not an error: a link without a good address (http or https), a countdown without a date or a
  picture block without a picture is left out of the launcher. The editor warns about it. Whatever draws a link must
  test it with `safeUrl()`: any text is accepted here.
- A `launchOption` block without an `option` shows the chosen game's first list option.
- Pictures (`image`, `media`) are files like any image value; the build gets them as `page/<block>/<setting>`, also those
  of blocks that aren't placed.

Fixtures: `valid/blocks.json`, `invalid/blocks-*.json`.

## Fixed game args and settings targets

- A build config game may have `args` (fixed argv elements, at most 20 of 1-200 characters, no control characters)
  and `registryKey` (the key under `HKCU\Software` its registry targets write to). An arg may contain `{setting-id}`
  placeholders, filled with that launch option's value at launch; `{{` and `}}` are literal braces. The id must be a
  launch option of the same game (top-level options belong to the first game).
- A game may also have `launchVars` (at most 20 `{key, default}`): channel values. An arg may contain
  `{channel.<key>}`, filled at launch with the selected channel's value from the server, or `default` when the channel
  has none or an invalid one. A key is 1-64 letters, digits, underscores or hyphens starting with a letter, unique in the game;
  a default (like a value) is at most 200 characters with no control characters. The key must be one of the game's
  `launchVars` (message `unknown channel value "<key>"`).
- A setting's value: select, the choice's `value` or its id; checkbox, `valueOn`/`valueOff` (both or neither) or
  `1`/`0`; text, the typed value. A checkbox may also have `argsOff`.
- Any launch option may carry `target`: `{kind: "ini", file, section, key}`, `{kind: "json", file, pointer}` or
  `{kind: "registry", name}`. The core writes the value there just before launch. A text option with a target, or one a fixed arg uses as a placeholder, may
  have an empty `argTemplate`.
- Rules in code (`checkTemplate()`, `checkConfig()`, `checkValues()`, validate.py, the core), with their messages
  and cases in `../vectors/targets.json`: `file` is a release-file path (`../vectors/paths.json`) ending in
  `.ini`/`.cfg`/`.conf` (ini) or `.json` (json); section, key, pointer, registry name and value strings have
  character rules (a section has no leading or trailing space); the registry key's first part is not `Classes`, `Microsoft`, `Policies`, `Wow6432Node` or
  `Ludix`; a registry target needs `registryKey`; at most 10 options per game write one file; no two options of a
  game write the same setting.

Fixtures: `valid/settings-targets.json`, `invalid/target-*.json`.

## Not checked here

Whether a config's `values` conform to the template (types, required options, image dimensions, and so
on) is checked by the build script, which knows the template. `config.schema.json` only requires `values`
to be an object. The launch options a customer configures live in `values`; the template's
`launchOptions` option only carries their optional default entries.

## Fix round 1 rules

- **Patterns are full match.** A `text` launch option's `pattern` is always compiled as `^(?:<pattern>)$`
  by every consumer (`checkTemplate()`, the Rust core, the build script). Authors need not anchor it, and
  `abc` does not match `xxabcxx`.
- **List defaults are validated against `item`** by `checkTemplate()`: known keys only, required fields
  present, types and limits satisfied (text within `maxLength`, colours `#rrggbb`, URLs http/https only,
  selects among their choices), and no more entries than `maxItems`.
- **Links convention.** A `list` option with key `links` must have `maxItems` of at most 5 and an `item`
  of exactly `{label: text, url: url}`.
- **One launch-options option.** A template declares at most one `launchOptions` option.
- **For the build script (task 8):** it must enforce the max of 10 customer launch-option entries in
  `values`, and validate the template's `sdk` with a real semver-range parser. The schema only checks
  `sdk` against a loose character pattern.

## Pattern dialect (0.2.1)

A launch-option `pattern` must read the same in the native core (Rust `regex` in ASCII mode, matched on
the value's bytes), Python `re.ASCII` (the build) and JavaScript without the `u` flag (`checkTemplate()`
and the settings field, `compileLaunchPattern()`):

- the pattern is ASCII; `\w`, `\d` and `\s` are ASCII classes;
- no unescaped `[` inside a character class, and no `&&`, `--` or `~~` inside one (Rust reads them as
  nested classes and set operations);
- no repetition count above 1000 (`{n}`, `{n,}`, `{n,m}`);
- lengths (`maxLength`) count code points.

Fixtures: `invalid/pattern-nested-class.json`, `invalid/pattern-class-intersection.json`,
`invalid/pattern-repeat-over-1000.json` and `valid/hostname-pattern.json` (`[\w.-]{1,253}`). The build also
runs the core's own check (`ludix-config-check`) on the generated config, so a pattern the core refuses
never ships.
