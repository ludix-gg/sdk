# Function: game()

> **game**(`id`, `channel?`): [`Game`](../interfaces/Game.md)

Pass `channel` only for a channel other than the game's default one: the default channel's events
carry no `channel`, so `game(id, <default channel name>)` would act on the right folder but its
`onState`/`onExit` would see nothing.

## Parameters

### id

`string`

### channel?

`string`

## Returns

[`Game`](../interfaces/Game.md)
