# Template and build-config schemas

- `../template.schema.json` is the schema for a template's `template.json`.
- `../config.schema.json` is the schema for the build `config.json`.
- `valid/` and `invalid/` hold fixtures. Each invalid fixture breaks exactly one rule.

Both schemas are JSON Schema 2020-12 and are the single source of truth. Validate through
`checkTemplate()` and `checkConfig()` from `@ludix/launcher-kit`, which run the schema and then the
extra rules below. Plain schema validation alone is not enough.

## Rules the schema encodes

Ids, keys and semver patterns; the option types and their per-type limits; URL options and defaults are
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
