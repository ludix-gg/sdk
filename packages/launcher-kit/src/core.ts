/**
 * Typed wrappers for the commands of the native launcher core (`ludix-launcher`, Rust crate
 * `crates/ludix-launcher`). Every rejection is a `LudixError`.
 */
import { invoke } from "@tauri-apps/api/core";
import { LudixError, type ErrorKind, type GameInfo, type NoBuild } from "@ludix/sdk";

export interface TemplateRef {
  id: string;
  version: string;
}

export interface SelectChoice {
  id: string;
  label: string;
  args: string[];
  /** The setting's value for this choice (fixed-args placeholders, targets); default: the id. */
  value?: string;
}

/**
 * Where the core also writes a launch option's value just before launch: a key in an INI or JSON file inside the
 * game's install folder, or a value under the game's `HKCU\Software\<registryKey>`. Only in the baked config and
 * template/config files: `config()` never returns it.
 */
export type SettingsTarget =
  | { kind: "ini"; file: string; section: string; key: string }
  | { kind: "json"; file: string; pointer: string }
  | { kind: "registry"; name: string };

/** One customer-defined launch option, shown to players under Settings → Game. */
export type LaunchOption =
  | {
      kind: "checkbox";
      id: string;
      label: string;
      argsOn: string[];
      /** Args when not ticked. */
      argsOff?: string[];
      default: boolean;
      /** The setting's value when ticked / not (both or neither; default `1` / `0`). */
      valueOn?: string;
      valueOff?: string;
      target?: SettingsTarget;
    }
  | { kind: "select"; id: string; label: string; choices: SelectChoice[]; default: string; target?: SettingsTarget }
  | {
      kind: "text";
      id: string;
      label: string;
      /** Exactly one element contains `{value}`; empty only with a target. */
      argTemplate: string[];
      target?: SettingsTarget;
      /** Matches the whole value (the core compiles it as `^(?:pattern)$`). */
      pattern: string;
      /** In characters (code points). */
      maxLength: number;
      default: string;
    };

/** The non-secret part of the baked config. */
export interface PublicConfig {
  template: TemplateRef | null;
  /** Template option key → value. */
  values: Record<string, unknown>;
  /** Launch options of the first game (single-game templates). */
  launchOptions: LaunchOption[];
  /** Game id → launch options, for templates with per-game options (absent from older cores). */
  gameLaunchOptions?: Record<string, LaunchOption[]>;
  games: {
    id: string;
    /** Only invited players have it: it came with an invite link and can leave the launcher while it runs. */
    private?: boolean;
    /** A private game's page of blocks as seen with it chosen, when its launcher has such a page. */
    page?: unknown;
  }[];
  launcherVersion: string;
  /** The baked CDN URL, no trailing slash and no query: news images and welcome images must be under it. */
  cdn: string;
  /**
   * The Ludix site "Powered by Ludix" opens (the baked `system.site`, no trailing slash; https://ludix.gg when not
   * baked). Absent from older cores.
   */
  site?: string;
}

/** Launch-option id → the player's choice (bool for checkbox, choice id or text). */
export type Choices = Record<string, boolean | string>;

/**
 * The launch options of a game, as the core picks them: its `gameLaunchOptions` entry, else `launchOptions` for the
 * first game, else none.
 */
export function launchOptionsFor(config: PublicConfig, gameId: string): LaunchOption[] {
  const own = config.gameLaunchOptions?.[gameId];
  if (own) return own;
  return config.games[0]?.id === gameId ? config.launchOptions : [];
}

/**
 * The game's display name for a confirmation: `values.games[gameId].name` (multi-game templates), else the
 * template's `serverName`; undefined when neither is a non-empty string.
 */
export function gameDisplayName(config: PublicConfig, gameId: string): string | undefined {
  const games = config.values.games as Record<string, { name?: unknown } | undefined> | undefined;
  const own = games?.[gameId]?.name;
  if (typeof own === "string" && own) return own;
  const server = config.values.serverName;
  return typeof server === "string" && server ? server : undefined;
}

export interface Prefs {
  /** Game id → that game's launch-option choices. */
  gameChoices: Record<string, Choices>;
  closeOnPlay: boolean;
  /** Empty means the template's default language. */
  language: string;
  autostart: boolean;
  /** Game id → folder the player chose. Ignored by `setPrefs` (use `setInstallDir`). */
  installDirs: Record<string, string>;
}

const KINDS: readonly string[] = [
  "NotConfigured",
  "GameRunning",
  "Busy",
  "Cancelled",
  "Network",
  "BadSignature",
  "Damaged",
  "FileLocked",
  "DiskFull",
  "Io",
  "Invalid",
  "AccessEnded",
  "Unavailable",
] satisfies ErrorKind[];

/** Whatever a command rejected with, as a `LudixError` (same rules as `@ludix/sdk`). */
export function toLudixError(raw: unknown): LudixError {
  if (raw instanceof LudixError) return raw;
  if (typeof raw === "object" && raw !== null) {
    const { kind, message } = raw as { kind?: unknown; message?: unknown };
    if (typeof message === "string") {
      const known = typeof kind === "string" && KINDS.includes(kind);
      return new LudixError(known ? (kind as ErrorKind) : "Invalid", message, {
        cause: raw,
        rawKind: typeof kind === "string" ? kind : undefined,
      });
    }
    if (raw instanceof Error) return new LudixError("Invalid", raw.message, { cause: raw });
  }
  return new LudixError("Invalid", String(raw), { cause: raw });
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined
      ? invoke<T>(`plugin:ludix-launcher|${cmd}`)
      : invoke<T>(`plugin:ludix-launcher|${cmd}`, args));
  } catch (e) {
    throw toLudixError(e);
  }
}

const removedListeners = new Set<(gameId: string, channel: string) => void>();

/**
 * Calls `cb(gameId, channel)` after each successful `core.removeChannel` (whoever called it), so a `useGame` on that
 * channel can read its status again; returns the unsubscribe.
 */
export function onChannelRemoved(cb: (gameId: string, channel: string) => void): () => void {
  removedListeners.add(cb);
  return () => {
    removedListeners.delete(cb);
  };
}

export const core = {
  /** Branding values, launch-option definitions, game ids and the launcher version. */
  config: () => call<PublicConfig>("config"),
  /** The player's saved preferences. */
  prefs: () => call<Prefs>("prefs"),
  /** Validate and save; resolves to what was saved. Rejects (`Invalid`) on a bad choice. */
  setPrefs: (prefs: Prefs) => call<Prefs>("set_prefs", { prefs }),
  /**
   * Launch a game (default: the first) with the argv the core builds from that game's launch options and saved
   * choices (`launchOptionsFor`). The page passes no arguments, by design. With `channel` (a channel other than the
   * default one) that channel's copy starts, only while it is unlocked (`AccessEnded` once its access ended).
   */
  play: (gameId?: string, channel?: string) =>
    call<{ pid: number }>(
      "play",
      gameId === undefined && channel === undefined
        ? undefined
        : { ...(gameId === undefined ? {} : { gameId }), ...(channel === undefined ? {} : { channel }) },
    ),
  /** Re-point a game at a folder the player chose; remembered across starts. */
  setInstallDir: (gameId: string, path: string) =>
    call<GameInfo>("set_install_dir", { gameId, path }),
  /** Open an http(s) URL in the system browser; the core refuses other schemes (`Invalid`). */
  openUrl: (url: string) => call<void>("open_url", { url }),
  /**
   * The server status, fetched by the core from the baked `values.statusUrl`, or with `gameId` from that game's own
   * `values.games[gameId].statusUrl` (the page passes no URL, and the endpoint needs no CORS headers). Rejects
   * `NotConfigured` without a status URL (a game never falls back to the launcher's), `Network` when the endpoint
   * cannot be read (5 s timeout, 64 KB cap), `Invalid` for another body shape.
   */
  serverStatus: (gameId?: string) =>
    gameId === undefined ? call<ServerStatusDto>("server_status") : call<ServerStatusDto>("server_status", { gameId }),
  /**
   * A Discord server's public widget, read by the core (the page loads nothing from Discord): its name, how many
   * members are online and the widget's invite. `guildId` is the server id (17–20 digits). Rejects `NotConfigured`
   * when the server's widget is off, `Network` when Discord cannot be reached, `Invalid` for another id.
   */
  discordWidget: (guildId: string) => call<DiscordWidgetDto>("discord_widget", { guildId }),
  /**
   * The news, fetched by the core from the CDN (5 s timeout, 64 KB cap) and cleaned: at most 20 posts, image URLs
   * only from the baked CDN. Without `gameId` the launcher's news, with it that game's (its project's). Rejects
   * `NotConfigured` when nothing is published or the game is unknown, `Network` when it cannot be read, `Invalid`
   * for another body shape.
   */
  news: (gameId?: string) => call<NewsDto>("news", gameId === undefined ? undefined : { gameId }),
  /** The welcome message (Markdown, 128 KB cap): the launcher's, or with `gameId` that game's. Same errors as `news`. */
  welcome: (gameId?: string) => call<WelcomeDto>("welcome", gameId === undefined ? undefined : { gameId }),
  /**
   * The server status and player count the owner publishes (`status.json`, 16 KB cap): the launcher's, or with
   * `gameId` that game's. Rejects `NotConfigured` when no status is set (the widgets hide), `Network` when it cannot
   * be read, `Invalid` for another shape or version.
   */
  gameStatus: (gameId?: string) => call<GameStatusDto>("game_status", gameId === undefined ? undefined : { gameId }),
  /**
   * The release notes of a game's channel (default: the first game), fetched by the core from the CDN (5 s
   * timeout, 2 MiB cap): the recent releases that have notes, newest first. Rejects `NotConfigured` when
   * nothing is published, `Network` when it cannot be read, `Invalid` for another body shape.
   */
  releaseNotes: (gameId?: string) =>
    call<ReleaseNotesDto>("release_notes", gameId === undefined ? undefined : { gameId }),
  /**
   * The installed release's notes when the player hasn't seen them yet, else `null` (nothing installed, the
   * installed release has no notes, or they were seen; the first check ever records the installed release as
   * seen). Nothing published resolves `null`; other failures reject like `releaseNotes` (`Network`, `Invalid`).
   */
  unseenReleaseNotes: (gameId?: string) =>
    call<ReleaseNoteDto | null>("unseen_release_notes", gameId === undefined ? undefined : { gameId }),
  /** Remember `releaseId` as the last notes seen on the game's channel. Rejects `Invalid` on a bad id. */
  markReleaseNotesSeen: (releaseId: string, gameId?: string) =>
    call<void>("mark_release_notes_seen", gameId === undefined ? { releaseId } : { releaseId, gameId }),

  // Private channels (launchers with `system.api`; without it `accessStatus` resolves `[]` and the others reject
  // `NotConfigured`). Channels are passed by name.

  /** Every game's channels after a fresh access check (the last known ones offline). */
  accessStatus: () => call<GameAccess[]>("access_status"),
  /** Select the game's channel (remembered): the default one, or an unlocked one (else `Invalid`). */
  setChannel: (gameId: string, channel: string) => call<void>("set_channel", { gameId, channel }),
  /** "Leave Beta": this computer gives up its invite(s) to the channel; its files stay. */
  forgetAccess: (gameId: string, channel: string) => call<void>("forget_access", { gameId, channel }),
  /** "Leave Vega Rift": this computer gives up its invites to a private game, which leaves the launcher; its files stay. */
  leaveGame: (gameId: string) => call<void>("leave_game", { gameId }),
  /** Private games that are no longer in the launcher but still have files on this computer. */
  keptFiles: () => call<KeptFiles[]>("kept_files"),
  /** Remove those files, never the player's own; `leftFiles` counts what stayed. */
  removeKeptFiles: (gameId: string) => call<{ leftFiles: number }>("remove_kept_files", { gameId }),
  /** A channel's folder, whether it is installed, the download it needs and the free space on its drive. */
  channelInstallInfo: (gameId: string, channel: string) =>
    call<ChannelInstallInfo>("channel_install_info", { gameId, channel }),
  /** The player's folder for a channel other than the default one (remembered); resolves to the folder as shown. */
  setChannelDir: (gameId: string, channel: string, dir: string) =>
    call<{ dir: string }>("set_channel_dir", { gameId, channel, dir }),
  /** "Remove Beta from this computer": its managed files, never live's; `leftFiles` counts what stayed. */
  removeChannel: async (gameId: string, channel: string) => {
    const out = await call<{ leftFiles: number }>("remove_channel", { gameId, channel });
    for (const cb of [...removedListeners]) cb(gameId, channel);
    return out;
  },
  /** "<Game> (<Label>).lnk" on the desktop, opening the launcher on that channel; resolves to its path. */
  createChannelShortcut: (gameId: string, channel: string) =>
    call<string>("create_channel_shortcut", { gameId, channel }),
  /**
   * The channel notices raised before the page asked (an invite link that started the launcher, a locked
   * `--channel`); from then on they come only as events. `useChannels` calls it once, after subscribing.
   */
  takeChannelNotices: () => call<ChannelNotice[]>("take_channel_notices"),
  /**
   * Whether the core's native start-up splash is showing (Windows, templates that pass one). `<Splash>` asks, then
   * renders nothing itself and calls `appReady` once the launcher is ready.
   */
  splashState: () => call<{ native: boolean } | null>("splash_state"),
  /** The page is ready: the core shows the (hidden) main window and fades its native splash out. Harmless otherwise. */
  appReady: () => call<void>("app_ready"),
  /** The language the page shows: the core's own questions (an invite link's dialog) use it. `useLauncherLanguage` sends it. */
  setUiLanguage: (language: string) => call<void>("set_ui_language", { language }),
};

/** One channel of a game, as `core.accessStatus()` lists it. The default channel comes first. */
export interface ChannelInfo {
  name: string;
  /** The studio's label ("Closed Beta"); the capitalised name for the default channel and a channel whose access ended. */
  label: string;
  default: boolean;
  /** The default channel, or a channel this computer has access to. */
  unlocked: boolean;
  installed: boolean;
}

/** One game's channels, as `core.accessStatus()` returns them. */
export interface GameAccess {
  game: string;
  /** The selected channel's name: the default one unless an unlocked one is selected. */
  selected: string;
  /** The access check couldn't reach the server; the last known access is shown. */
  offline: boolean;
  channels: ChannelInfo[];
}

/** What `core.channelInstallInfo()` resolves to. */
export interface ChannelInstallInfo {
  /** The channel's folder; `null` when the player has to choose one (`needsChoice`). */
  dir: string | null;
  needsChoice: boolean;
  installed: boolean;
  installedBytes: number;
  /** What the next update downloads; `null` when it can't be told now (offline, busy). */
  neededBytes: number | null;
  /** The channel has no build this computer can run; absent when it has one. */
  noBuild?: NoBuild;
  /** Free space on the folder's drive; `null` when unknown. */
  freeBytes: number | null;
  /** `"D:"`; `null` when not known. */
  drive: string | null;
}

/** `ludix://unlocked`: an invite link unlocked a channel, which is now selected. */
export interface UnlockedPayload {
  game: string;
  channel: string;
  label: string;
}

/** `ludix://unlock-failed`: an invite link could not be used; `message` is the player text. */
export interface UnlockFailedPayload {
  message: string;
}

/** `ludix://access-ended`: the game is back on its default channel; `installedBytes` is 0 when nothing is installed. */
export interface AccessEndedPayload {
  game: string;
  channel: string;
  label: string;
  installedBytes: number;
}

/** `ludix://channel-locked`: `--channel` named a channel that isn't unlocked; the game opened on its default channel. */
export interface ChannelLockedPayload {
  game: string;
  channel: string;
  message: string;
}

/** One of `core.keptFiles()`. */
export interface KeptFiles {
  game: string;
  name: string;
  installedBytes: number;
}

/** `ludix://game-added`: an invite link brought a private game into the launcher; `channel` when it isn't the default one. */
export interface GameAddedPayload {
  game: string;
  name: string;
  channel?: string;
}

/** `ludix://game-ended`: a private game left the launcher; `installedBytes` is 0 when nothing is installed. */
export interface GameEndedPayload {
  game: string;
  name: string;
  installedBytes: number;
  /** The studio took the game out of the launcher; else the player's access ended. */
  removed: boolean;
}

/** A channel event as `core.takeChannelNotices()` returns it: its payload plus `type`. */
export type ChannelNotice =
  | ({ type: "unlocked" } & UnlockedPayload)
  | ({ type: "unlock-failed" } & UnlockFailedPayload)
  | ({ type: "access-ended" } & AccessEndedPayload)
  | ({ type: "channel-locked" } & ChannelLockedPayload)
  | ({ type: "game-added" } & GameAddedPayload)
  | ({ type: "game-ended" } & GameEndedPayload);

/** One release's notes. `publishedAt` is RFC 3339; render `markdown` with `SafeMarkdown` / `ReleaseNotes`. */
export interface ReleaseNoteDto {
  releaseId: string;
  version: string;
  publishedAt: string;
  markdown: string;
}

/** What `core.releaseNotes()` resolves to: the channel's releases with notes, newest first. */
export interface ReleaseNotesDto {
  updatedAt: string;
  channel: string;
  releases: ReleaseNoteDto[];
}

/** One post of `news.json`. `date` is RFC 3339; `image` is on the baked CDN. */
export interface NewsPostDto {
  id: string;
  title: string;
  date: string;
  url?: string;
  image?: string;
}

/** What `core.news()` resolves to. */
export interface NewsDto {
  updatedAt: string;
  posts: NewsPostDto[];
}

/** What `core.welcome()` resolves to; render `markdown` with `SafeMarkdown` / `Welcome`. */
export interface WelcomeDto {
  updatedAt: string;
  markdown: string;
}

/** What the server is doing, as the owner set it in the console. */
export type GameState = "online" | "maintenance" | "offline";

/** What `core.gameStatus()` resolves to (`status.json` without its `version`). */
export interface GameStatusDto {
  updatedAt: string;
  status: GameState;
  /** One line of plain text from the owner. */
  message?: string;
  /** Players online as the game server last pushed them; absent when none were pushed or the count went stale. */
  players?: { online: number; max?: number; updatedAt: string };
}

/** What `core.discordWidget()` resolves to; `instantInvite` is a vetted `https://discord.com/invite/<code>`. */
export interface DiscordWidgetDto {
  name: string;
  presenceCount: number;
  instantInvite?: string;
}

/** What a status endpoint returns: `{"online": true, "players": 42}` (`players` optional). */
export interface ServerStatusDto {
  online: boolean;
  players?: number;
}
