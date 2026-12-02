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

## Not checked here

Whether a config's `values` conform to the template (types, required options, image dimensions, and so
on) is checked by the build script, which knows the template. `config.schema.json` only requires `values`
to be an object. The launch options a customer configures live in `values`; the template's
`launchOptions` option only carries their optional default entries.
