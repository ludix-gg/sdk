# Class: LudixError

Every rejection from the SDK is a `LudixError`. Switch on `kind`.

## Extends

- `Error`

## Constructors

### Constructor

> **new LudixError**(`kind`, `message`, `options?`): `LudixError`

#### Parameters

##### kind

[`ErrorKind`](../type-aliases/ErrorKind.md)

##### message

`string`

##### options?

###### cause?

`unknown`

###### rawKind?

`string`

#### Returns

`LudixError`

#### Overrides

`Error.constructor`

## Properties

### kind

> `readonly` **kind**: [`ErrorKind`](../type-aliases/ErrorKind.md)

The error kind; `"Invalid"` when Rust sent a kind this SDK version does not know.

***

### rawKind

> `readonly` **rawKind**: `string`

The kind string exactly as received from Rust (equal to `kind` for known kinds).

***

### cause?

> `optional` **cause?**: `unknown`

#### Inherited from

`Error.cause`

***

### name

> **name**: `string`

#### Inherited from

`Error.name`

***

### message

> **message**: `string`

#### Inherited from

`Error.message`

***

### stack?

> `optional` **stack?**: `string`

#### Inherited from

`Error.stack`
