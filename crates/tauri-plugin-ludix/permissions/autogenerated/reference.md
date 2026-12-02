## Default Permission

Default permissions for the Ludix plugin: list, check, update, verify, repair, cancel and list, check, update, verify, repair and cancel configured games, and check/install launcher updates. Launching from page script (allow-launch) and runtime game registration (allow-register) are deliberately not included: grant allow-launch explicitly only if the page should start games and pass extra args.

#### This default permission set includes the following:

- `allow-games`
- `allow-status`
- `allow-check`
- `allow-update`
- `allow-verify`
- `allow-repair`
- `allow-cancel`
- `allow-launcher-check`
- `allow-launcher-install`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`ludix:allow-cancel`

</td>
<td>

Enables the cancel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-cancel`

</td>
<td>

Denies the cancel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-check`

</td>
<td>

Enables the check command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-check`

</td>
<td>

Denies the check command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-games`

</td>
<td>

Enables the games command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-games`

</td>
<td>

Denies the games command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-launch`

</td>
<td>

Enables the launch command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-launch`

</td>
<td>

Denies the launch command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-launcher-check`

</td>
<td>

Enables the launcher_check command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-launcher-check`

</td>
<td>

Denies the launcher_check command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-launcher-install`

</td>
<td>

Enables the launcher_install command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-launcher-install`

</td>
<td>

Denies the launcher_install command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-register`

</td>
<td>

Enables the register command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-register`

</td>
<td>

Denies the register command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-repair`

</td>
<td>

Enables the repair command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-repair`

</td>
<td>

Denies the repair command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-status`

</td>
<td>

Enables the status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-status`

</td>
<td>

Denies the status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-update`

</td>
<td>

Enables the update command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-update`

</td>
<td>

Denies the update command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:allow-verify`

</td>
<td>

Enables the verify command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix:deny-verify`

</td>
<td>

Denies the verify command without any pre-configured scope.

</td>
</tr>
</table>
