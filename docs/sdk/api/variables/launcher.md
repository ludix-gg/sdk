# Variable: launcher

> `const` **launcher**: `object`

Self-update of the launcher app itself.

## Type Declaration

### check()

> **check**(): `Promise`\<[`LauncherUpdate`](../interfaces/LauncherUpdate.md)\>

Is a newer launcher available on the configured channel?

#### Returns

`Promise`\<[`LauncherUpdate`](../interfaces/LauncherUpdate.md)\>

### install()

> **install**(`onProgress?`): `Promise`\<`boolean`\>

Download, verify the signature and install the update, reporting cumulative progress.
Resolves `true` if an update was installed, `false` if none was available (nothing done).
Skip `relaunch()` when it is `false`.

This does NOT relaunch the app. After it resolves, call `relaunch()` from
`@tauri-apps/plugin-process`. On Windows the installer may end the process before this
promise resolves: the last progress event (`installing: true`) comes about a second before
the installer starts, so show "restarting" when it arrives rather than when this resolves.

#### Parameters

##### onProgress?

(`p`) => `void`

#### Returns

`Promise`\<`boolean`\>
