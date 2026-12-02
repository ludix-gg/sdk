## Default Permission

Default permissions for a Ludix launcher's core: read the public config, read and save player preferences, play (argv built natively from the baked launch options and saved choices) and change a game's install folder. Grant this instead of `ludix:allow-launch`, which would let page script pass game arguments.

#### This default permission set includes the following:

- `allow-config`
- `allow-prefs`
- `allow-set-prefs`
- `allow-play`
- `allow-set-install-dir`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`ludix-launcher:allow-config`

</td>
<td>

Enables the config command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-config`

</td>
<td>

Denies the config command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-play`

</td>
<td>

Enables the play command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-play`

</td>
<td>

Denies the play command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-prefs`

</td>
<td>

Enables the prefs command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-prefs`

</td>
<td>

Denies the prefs command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-set-install-dir`

</td>
<td>

Enables the set_install_dir command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-set-install-dir`

</td>
<td>

Denies the set_install_dir command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-set-prefs`

</td>
<td>

Enables the set_prefs command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-set-prefs`

</td>
<td>

Denies the set_prefs command without any pre-configured scope.

</td>
</tr>
</table>
