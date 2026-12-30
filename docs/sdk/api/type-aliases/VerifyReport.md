# Type Alias: VerifyReport

> **VerifyReport** = \{ `status`: `"verified"`; `releaseId`: `string`; `version`: `string`; `ok`: `boolean`; `missing`: `string`[]; `mismatched`: `string`[]; `extra`: `string`[]; \} \| \{ `status`: `"stale"`; `seen`: `number`; `last`: `number`; \} \| [`NoBuild`](../interfaces/NoBuild.md)

## Union Members

### Type Literal

\{ `status`: `"verified"`; `releaseId`: `string`; `version`: `string`; `ok`: `boolean`; `missing`: `string`[]; `mismatched`: `string`[]; `extra`: `string`[]; \}

#### status

> **status**: `"verified"`

#### releaseId

> **releaseId**: `string`

#### version

> **version**: `string`

#### ok

> **ok**: `boolean`

No missing and no mismatched files.

#### missing

> **missing**: `string`[]

#### mismatched

> **mismatched**: `string`[]

#### extra

> **extra**: `string`[]

Files an update would delete.

***

### Type Literal

\{ `status`: `"stale"`; `seen`: `number`; `last`: `number`; \}

***

[`NoBuild`](../interfaces/NoBuild.md)
