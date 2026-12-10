# Interface: Game

Handle for one configured game, on one of its channels. Without a channel it acts on the game's
default (baked) channel and its install folder, as always; with one (e.g. `"beta"`) every command
acts on that channel's own folder, and the listeners only see that channel's events.

## Properties

### id

> `readonly` **id**: `string`

***

### channel?

> `readonly` `optional` **channel?**: `string`

The channel passed to `game()`; undefined for the default channel.

## Methods

### status()

> **status**(): `Promise`\<[`GameState`](../type-aliases/GameState.md)\>

#### Returns

`Promise`\<[`GameState`](../type-aliases/GameState.md)\>

***

### check()

> **check**(`options?`): `Promise`\<[`CheckResult`](../type-aliases/CheckResult.md)\>

What `update()` would do, without downloading anything. With `timeoutMs` the check gives up after
that long and rejects with a `Network` error; the game's slot is released at once, so `launch()`
right after is not refused as busy. Without it the check has no limit of its own.

#### Parameters

##### options?

###### timeoutMs?

`number`

#### Returns

`Promise`\<[`CheckResult`](../type-aliases/CheckResult.md)\>

***

### update()

> **update**(`onEvent?`): `Promise`\<[`SyncOutcome`](../type-aliases/SyncOutcome.md)\>

#### Parameters

##### onEvent?

(`e`) => `void`

#### Returns

`Promise`\<[`SyncOutcome`](../type-aliases/SyncOutcome.md)\>

***

### verify()

> **verify**(): `Promise`\<[`VerifyReport`](../type-aliases/VerifyReport.md)\>

#### Returns

`Promise`\<[`VerifyReport`](../type-aliases/VerifyReport.md)\>

***

### repair()

> **repair**(`onEvent?`): `Promise`\<[`SyncOutcome`](../type-aliases/SyncOutcome.md)\>

#### Parameters

##### onEvent?

(`e`) => `void`

#### Returns

`Promise`\<[`SyncOutcome`](../type-aliases/SyncOutcome.md)\>

***

### cancel()

> **cancel**(): `Promise`\<`void`\>

#### Returns

`Promise`\<`void`\>

***

### launch()

> **launch**(`extraArgs?`): `Promise`\<`void`\>

Spawn the game. Resolves once the process has started. The plugin also returns the pid,
which is available from Rust (`Ludix::launch`); the JS API drops it.

#### Parameters

##### extraArgs?

`string`[]

#### Returns

`Promise`\<`void`\>

***

### onState()

> **onState**(`cb`): `Promise`\<[`UnlistenFn`](../type-aliases/UnlistenFn.md)\>

Called on every state change of this game.

#### Parameters

##### cb

(`s`) => `void`

#### Returns

`Promise`\<[`UnlistenFn`](../type-aliases/UnlistenFn.md)\>

***

### onExit()

> **onExit**(`cb`): `Promise`\<[`UnlistenFn`](../type-aliases/UnlistenFn.md)\>

Called when a launched process of this game ends; `code` is null if killed by a signal.

#### Parameters

##### cb

(`code`) => `void`

#### Returns

`Promise`\<[`UnlistenFn`](../type-aliases/UnlistenFn.md)\>
