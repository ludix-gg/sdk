# Type Alias: SyncEvent

> **SyncEvent** = \{ `event`: `"checking"`; \} \| \{ `event`: `"planned"`; `data`: \{ `downloadFiles`: `number`; `downloadBytes`: `number`; `delete`: `number`; \}; \} \| \{ `event`: `"progress"`; `data`: \{ `doneBytes`: `number`; `totalBytes`: `number`; \}; \} \| \{ `event`: `"deleting"`; `data`: \{ `path`: `string`; \}; \} \| \{ `event`: `"done"`; `data`: \{ `outcome`: [`SyncOutcome`](SyncOutcome.md); \}; \}

Events streamed to the `onEvent` callback of `update`/`repair`. Order: `checking`, then
either `done` or `planned`, `progress`*, `deleting`*, `done`. `progress` is throttled
(at most 10 per second) and the last one before `done` has `doneBytes === totalBytes`.
Failures reject the call instead of sending `done`. Ignore unknown `event` values.
