/**
 * Typed wrappers for the commands of the native launcher core (`ludix-launcher`, Rust crate
 * `crates/ludix-launcher`). Every rejection is a `LudixError`.
 */
import { invoke } from "@tauri-apps/api/core";
import { LudixError, type ErrorKind, type GameInfo } from "@ludix/sdk";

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
  games: { id: string }[];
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
  "FileLocked",
  "DiskFull",
  "Io",
  "Invalid",
  "AccessEnded",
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

export const core = {
  /** Branding values, launch-option definitions, game ids and the launcher version. */
  config: () => call<PublicConfig>("config"),
  /** The player's saved preferences. */
  prefs: () => call<Prefs>("prefs"),
  /** Validate and save; resolves to what was saved. Rejects (`Invalid`) on a bad choice. */
  setPrefs: (prefs: Prefs) => call<Prefs>("set_prefs", { prefs }),
  /**
   * Launch a game (default: the first) with the argv the core builds from that game's launch options and saved
   * choices (`launchOptionsFor`). The page passes no arguments, by design.
   */
  play: (gameId?: string) => call<{ pid: number }>("play", gameId === undefined ? undefined : { gameId }),
  /** Re-point a game at a folder the player chose; remembered across starts. */
  setInstallDir: (gameId: string, path: string) =>
    call<GameInfo>("set_install_dir", { gameId, path }),
  /** Open an http(s) URL in the system browser; the core refuses other schemes (`Invalid`). */
  openUrl: (url: string) => call<void>("open_url", { url }),
  /**
   * The server status, fetched by the core from the baked `values.statusUrl` (the page passes no URL, and
   * the endpoint needs no CORS headers). Rejects `NotConfigured` without a status URL, `Network` when the
   * endpoint cannot be read (5 s timeout, 64 KB cap), `Invalid` for another body shape.
   */
  serverStatus: () => call<ServerStatusDto>("server_status"),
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
};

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

/** What a status endpoint returns: `{"online": true, "players": 42}` (`players` optional). */
export interface ServerStatusDto {
  online: boolean;
  players?: number;
}
