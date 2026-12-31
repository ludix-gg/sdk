# Type Alias: SyncOutcome

> **SyncOutcome** = \{ `status`: `"upToDate"`; \} \| \{ `status`: `"updated"`; `releaseId`: `string`; `version`: `string`; \} \| \{ `status`: `"stale"`; `seen`: `number`; `last`: `number`; \} \| [`NoBuild`](../interfaces/NoBuild.md)
