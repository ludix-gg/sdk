# Interface: NoBuild

The game has no build this computer can run. Nothing was changed. `installed`: a copy from before is there and
this computer can run it.

## Properties

### status

> **status**: `"noBuild"`

***

### reason

> **reason**: `"notOffered"` \| `"otherProcessor"` \| `"needsRosetta"`

`notOffered`: none for this system. `otherProcessor`: one for this system, but for another processor.
`needsRosetta`: only an Intel one, and this Mac has no Rosetta.

***

### system?

> `optional` **system?**: `"windows"` \| `"macos"` \| `"linux"`

This computer's system; left out for another one.

***

### installed

> **installed**: `boolean`
