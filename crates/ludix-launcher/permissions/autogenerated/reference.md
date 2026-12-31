## Default Permission

Default permissions for a Ludix launcher's core: read the public config, read and save player preferences, play (argv built natively from the baked launch options and saved choices), change a game's install folder, open http(s) links in the system browser and read the server status from the baked statusUrl, read a Discord server's public widget (name, online count, invite), read the launcher news, welcome message and server status (`status.json`) from the baked CDN, read a game's release notes and remember which were shown, and private channels: see what this computer has unlocked, select a channel, leave one, see, set and remove a channel's folder, add a desktop shortcut for a channel and read channel notices (unlock links are handled natively; there is no code entry), say when the page is ready so the native start-up splash hands over to the window, and say which language the page shows (for the core's own questions), and private games: leave one, and list or remove the files an ended one left. Grant this instead of `ludix:allow-launch`, which would let page script pass game arguments.

#### This default permission set includes the following:

- `allow-config`
- `allow-prefs`
- `allow-set-prefs`
- `allow-play`
- `allow-set-install-dir`
- `allow-open-url`
- `allow-server-status`
- `allow-discord-widget`
- `allow-news`
- `allow-welcome`
- `allow-game-status`
- `allow-release-notes`
- `allow-unseen-release-notes`
- `allow-mark-release-notes-seen`
- `allow-access-status`
- `allow-forget-access`
- `allow-set-channel`
- `allow-channel-install-info`
- `allow-set-channel-dir`
- `allow-remove-channel`
- `allow-create-channel-shortcut`
- `allow-take-channel-notices`
- `allow-splash-state`
- `allow-app-ready`
- `allow-set-ui-language`
- `allow-leave-game`
- `allow-kept-files`
- `allow-remove-kept-files`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`ludix-launcher:allow-access-status`

</td>
<td>

Enables the access_status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-access-status`

</td>
<td>

Denies the access_status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-app-ready`

</td>
<td>

Enables the app_ready command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-app-ready`

</td>
<td>

Denies the app_ready command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-channel-install-info`

</td>
<td>

Enables the channel_install_info command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-channel-install-info`

</td>
<td>

Denies the channel_install_info command without any pre-configured scope.

</td>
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

`ludix-launcher:allow-create-channel-shortcut`

</td>
<td>

Enables the create_channel_shortcut command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-create-channel-shortcut`

</td>
<td>

Denies the create_channel_shortcut command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-discord-widget`

</td>
<td>

Enables the discord_widget command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-discord-widget`

</td>
<td>

Denies the discord_widget command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-forget-access`

</td>
<td>

Enables the forget_access command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-forget-access`

</td>
<td>

Denies the forget_access command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-game-status`

</td>
<td>

Enables the game_status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-game-status`

</td>
<td>

Denies the game_status command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-kept-files`

</td>
<td>

Enables the kept_files command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-kept-files`

</td>
<td>

Denies the kept_files command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-leave-game`

</td>
<td>

Enables the leave_game command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-leave-game`

</td>
<td>

Denies the leave_game command without any pre-configured scope.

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

`ludix-launcher:allow-remove-channel`

</td>
<td>

Enables the remove_channel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-remove-channel`

</td>
<td>

Denies the remove_channel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-remove-kept-files`

</td>
<td>

Enables the remove_kept_files command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-remove-kept-files`

</td>
<td>

Denies the remove_kept_files command without any pre-configured scope.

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

`ludix-launcher:allow-set-channel`

</td>
<td>

Enables the set_channel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-set-channel`

</td>
<td>

Denies the set_channel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-set-channel-dir`

</td>
<td>

Enables the set_channel_dir command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-set-channel-dir`

</td>
<td>

Denies the set_channel_dir command without any pre-configured scope.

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

`ludix-launcher:allow-set-ui-language`

</td>
<td>

Enables the set_ui_language command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-set-ui-language`

</td>
<td>

Denies the set_ui_language command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-splash-state`

</td>
<td>

Enables the splash_state command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-splash-state`

</td>
<td>

Denies the splash_state command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:allow-take-channel-notices`

</td>
<td>

Enables the take_channel_notices command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`ludix-launcher:deny-take-channel-notices`

</td>
<td>

Denies the take_channel_notices command without any pre-configured scope.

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
