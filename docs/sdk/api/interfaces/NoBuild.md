# Interface: NoBuild

The game has no build this computer can run. Nothing was changed. `installed`: a copy from before is there and can
still be started.

## Properties

### status

> **status**: `"noBuild"`

***

### reason

> **reason**: `"notOffered"` \| `"needsRosetta"`

`notOffered`: none for this kind of computer. `needsRosetta`: only an Intel one, and this Mac has no Rosetta.

***

### system?

> `optional` **system?**: `"windows"` \| `"macos"` \| `"linux"`

This computer's system; left out for another one.

***

### installed

> **installed**: `boolean`
