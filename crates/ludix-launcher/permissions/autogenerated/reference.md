## Default Permission

Default permissions for a Ludix launcher's core: read the public config, read and save player preferences, play (argv built natively from the baked launch options and saved choices), change a game's install folder, open http(s) links in the system browser and read the server status from the baked statusUrl, read the launcher news and welcome message from the baked CDN, read a game's release notes and remember which were shown. Grant this instead of `ludix:allow-launch`, which would let page script pass game arguments.

#### This default permission set includes the following:

- `allow-config`
- `allow-prefs`
- `allow-set-prefs`
- `allow-play`
- `allow-set-install-dir`
- `allow-open-url`
- `allow-server-status`
- `allow-news`
- `allow-welcome`
- `allow-release-notes`
- `allow-unseen-release-notes`
- `allow-mark-release-notes-seen`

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

`ludix-launcher:allow-mark-release-notes-seen`

</td>
<td>

Enables the mark_release_notes_seen command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-mark-release-notes-seen`

</td>
<td>

Denies the mark_release_notes_seen command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-news`

</td>
<td>

Enables the news command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-news`

</td>
<td>

Denies the news command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-open-url`

</td>
<td>

Enables the open_url command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-open-url`

</td>
<td>

Denies the open_url command without any pre-configured scope.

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

`ludix-launcher:allow-release-notes`

</td>
<td>

Enables the release_notes command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-release-notes`

</td>
<td>

Denies the release_notes command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-server-status`

</td>
<td>

Enables the server_status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-server-status`

</td>
<td>

Denies the server_status command without any pre-configured scope.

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

<tr>
<td>

`ludix-launcher:allow-unseen-release-notes`

</td>
<td>

Enables the unseen_release_notes command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-unseen-release-notes`

</td>
<td>

Denies the unseen_release_notes command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-welcome`

</td>
<td>

Enables the welcome command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-welcome`

</td>
<td>

Denies the welcome command without any pre-configured scope.

</td>
</tr>
</table>
