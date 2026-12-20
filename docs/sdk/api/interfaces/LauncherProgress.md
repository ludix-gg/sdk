# Interface: LauncherProgress

Cumulative launcher download progress; `total` is absent if the server sent no length.

## Properties

### downloaded

> **downloaded**: `number`

***

### total?

> `optional` **total?**: `number`

***

### installing?

> `optional` **installing?**: `boolean`

Set on the last event only: the download is done and the installer starts in about a second. On Windows the
installer ends the process, so this is the moment to show that the launcher is restarting.
