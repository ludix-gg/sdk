# Type Alias: CheckResult

> **CheckResult** = \{ `status`: `"upToDate"`; \} \| \{ `status`: `"updateAvailable"`; `version`: `string`; `downloadFiles`: `number`; `downloadBytes`: `number`; `delete`: `number`; \} \| \{ `status`: `"stale"`; `seen`: `number`; `last`: `number`; \} \| [`NoBuild`](../interfaces/NoBuild.md)
