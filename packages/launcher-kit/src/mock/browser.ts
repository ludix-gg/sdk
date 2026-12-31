import { isTauri } from "@tauri-apps/api/core";
import { gameDisplayName, type GameStatusDto, type PublicConfig, type ReleaseNoteDto } from "../core";
import { mockDiscord, mockGameStatus, mockNews, mockReleaseNotes, mockWelcome, type NewsItem } from "../news/mock";

/**
 * Browser preview of a launcher page: outside Tauri, answer the IPC the page makes (the kit's `core`, the SDK's
 * game and launcher calls, window and event plugins) with demo data, so `pnpm dev` and preview builds show a
 * working launcher instead of "Cannot read properties of undefined (reading 'invoke')".
 *
 * Templates install it only in dev or `--mode preview` builds, and it refuses to install inside Tauri.
 */

/**
 * What the mocked game does when the page updates it. `invited`: ready, for a player who unlocked a private channel
 * with an invite link: every game has Live and Beta (not installed yet), so the channel picker and Settings → Game show
 * them. `launcher-update`: a newer launcher (1.5.0) is found; installing it downloads for a few seconds, then the
 * "restart" takes a moment and the page carries on up to date (`LauncherUpdateDialog` shows each step). In the other
 * scenarios nothing is unlocked and the launcher answers the channel commands as before.
 */
export type MockScenario = "ready" | "updating" | "error" | "launcher-update" | "invited";

export const MOCK_SCENARIOS: readonly MockScenario[] = ["ready", "updating", "error", "launcher-update", "invited"];

/** Set on `window` while the mock is installed; a production bundle must not contain this string. */
export const BROWSER_MOCK_MARKER = "ludix-browser-mock";

/**
 * The news and welcome the mock serves. Absent: the built-in `mockNews()` / `mockWelcome()` (at install).
 * `null`: nothing published, so the core's call rejects `NotConfigured` and the page shows none.
 */
export interface MockContent {
  news?: NewsItem[] | null;
  welcome?: string | null;
  /**
   * A game's own news, welcome and release notes, served when the page asks with that `gameId` (`core.news(gameId)`). A game
   * without an entry, or an entry without `news` / `welcome` / `notes`, gets the launcher-level one; `null` is nothing
   * published for that game.
   */
  games?: Record<string, { news?: NewsItem[] | null; welcome?: string | null; notes?: ReleaseNoteDto[] | null; status?: GameStatusDto | null }>;
  /**
   * The release notes, newest first (default `mockReleaseNotes()`; `null`: none published). The newest is
   * "unseen" (`WhatsNew` shows it) until `markReleaseNotesSeen` is called for it.
   */
  notes?: ReleaseNoteDto[] | null;
  /** The server status (`status.json`; default `mockGameStatus()`; `null`: none set, so the status widgets hide). */
  status?: GameStatusDto | null;
}

/** A channel notice the `invited` scenario raises once, so a preview can show its dialog. */
export type MockNotice = "unlocked" | "unlock-failed" | "access-ended" | "game-added" | "game-ended";

const MOCK_NOTICES: readonly MockNotice[] = ["unlocked", "unlock-failed", "access-ended", "game-added", "game-ended"];

export interface BrowserMockOptions {
  config: PublicConfig;
  scenario?: MockScenario;
  /** `invited` only: the first `take_channel_notices` returns this notice (default `mockNoticeFromUrl()`). */
  notice?: MockNotice;
  content?: MockContent;
  /** Game id → the version `check()` reports as available; other games are up to date. */
  updates?: Record<string, string>;
}

/** What `updateBrowserMock` changes; a field left out keeps its value. */
export interface BrowserMockUpdate {
  config?: PublicConfig;
  /** Each of `news` and `welcome` that is present replaces the served one (`null`: nothing published). */
  content?: MockContent;
  scenario?: MockScenario;
  /** The server is down, or up again. */
  offline?: boolean;
  /** The player has a private channel, whatever the scenario (`invited` always has one). */
  invited?: boolean;
  /** Told when the page starts the game or opens a link; nothing really happens. */
  onAction?: (action: MockAction) => void;
}

export type MockAction = { action: "play" } | { action: "open"; url: string };

/** The scenario named by `?mock=` (default `ready`). */
export function mockScenarioFromUrl(search: string = typeof location === "undefined" ? "" : location.search): MockScenario {
  const v = new URLSearchParams(search).get("mock");
  return MOCK_SCENARIOS.includes(v as MockScenario) ? (v as MockScenario) : "ready";
}

/** The notice named by `?notice=`; undefined when absent or unknown. */
export function mockNoticeFromUrl(search: string = typeof location === "undefined" ? "" : location.search): MockNotice | undefined {
  const v = new URLSearchParams(search).get("notice");
  return MOCK_NOTICES.includes(v as MockNotice) ? (v as MockNotice) : undefined;
}

/**
 * A 4.2 GB patch at a steady 14 MiB/s, about 59% done four seconds in: once the hook's 3 s speed window has
 * passed, the line reads like a real update ("2.6 / 4.5 GB · 14.7 MB/s · 2 min left"), the numbers the marketing
 * shots show.
 */
const UPDATING = { totalBytes: 4_509_715_660, bytesPerSec: 14_680_064, tickMs: 250 };
const UPDATING_START = Math.round(UPDATING.totalBytes * 0.59) - 4 * UPDATING.bytesPerSec;
/** The `launcher-update` scenario's install: an 18 MB download over about 2.4 s, then a 1.5 s restart. */
const LAUNCHER_UPDATE = { totalBytes: 18_874_368, ticks: 12, tickMs: 200, restartMs: 1500 };

type Post = { id: string; title: string; date: string; url?: string; image?: string };

interface MockState {
  config: PublicConfig;
  scenario: MockScenario;
  posts: Post[] | null;
  welcome: string | null;
  games: Record<string, { posts?: Post[] | null; welcome?: string | null; notes?: ReleaseNoteDto[]; status?: GameStatusDto | null }>;
  status: GameStatusDto | null;
  notes: ReleaseNoteDto[];
  seenNotes: Set<string>;
  /** The server is down. */
  offline: boolean;
  /** The player has a private channel, in any scenario. */
  invited: boolean;
  onAction?: (action: MockAction) => void;
  /** `launcher-update`: installed and "restarted", so later checks find nothing (until the scenario is set again). */
  launcherUpdated: boolean;
  /** The invited player's channels per game: selected channel, Beta still unlocked, Beta installed. */
  channels: Record<string, { selected: string; unlocked: boolean; installed: boolean }>;
}

type Win = Record<string, unknown>;
const KEYS = ["__TAURI_INTERNALS__", "__TAURI_EVENT_PLUGIN_INTERNALS__", "isTauri", BROWSER_MOCK_MARKER] as const;
let saved: Partial<Record<(typeof KEYS)[number], unknown>> | null = null;
let state: MockState | null = null;
const timers = new Set<ReturnType<typeof setInterval>>();
/** The launcher install's download and restart: apart from `timers`, so a game update doesn't cut them short. */
const launcherTimers = new Set<ReturnType<typeof setInterval>>();

const NOT_PUBLISHED = { kind: "NotConfigured", message: "Nothing is published." };
/** The invited player's Beta: 12.4 GB to download, 80 GB free on D:. */
const BETA = { name: "beta", label: "Beta", bytes: 12_400_000_000, free: 80_000_000_000 };

/** news.json and welcome.json carry an `updatedAt`; the page does not show it. */
const UPDATED_AT = "2026-01-01T00:00:00Z";

function toGames(games: MockContent["games"]): MockState["games"] {
  const out: MockState["games"] = {};
  for (const [id, g] of Object.entries(games ?? {})) {
    out[id] = {
      ...(g.news !== undefined ? { posts: toPosts(g.news) } : {}),
      ...(g.welcome !== undefined ? { welcome: g.welcome } : {}),
      ...(g.notes !== undefined ? { notes: g.notes ?? [] } : {}),
      ...(g.status !== undefined ? { status: g.status } : {}),
    };
  }
  return out;
}

function toPosts(news: NewsItem[] | null): Post[] | null {
  return news === null
    ? null
    : news.map(({ id, title, date, url, image }) => ({ id, title, date, ...(url ? { url } : {}), ...(image ? { image } : {}) }));
}

/** Install the mock; false (and nothing changed) inside Tauri or when already installed. */
export function installBrowserMock({ config, scenario = "ready", content, updates: given = {}, notice }: BrowserMockOptions): boolean {
  // Updates still to install: a finished update installs its game's (the caller's object is left as given).
  const updates: Record<string, string> = { ...given };
  if (isTauri() || saved) return false;
  const w = window as unknown as Win;
  saved = Object.fromEntries(KEYS.map((k) => [k, w[k]]));
  const st: MockState = (state = {
    config,
    scenario,
    posts: toPosts(content?.news === undefined ? mockNews() : content.news),
    welcome: content?.welcome === undefined ? mockWelcome() : content.welcome,
    games: toGames(content?.games),
    notes: content?.notes === undefined ? mockReleaseNotes() : (content.notes ?? []),
    status: content?.status === undefined ? mockGameStatus() : content.status,
    seenNotes: new Set(),
    launcherUpdated: false,
    offline: false,
    invited: false,
    channels: {},
  });
  const game = (args?: Record<string, unknown>) => (typeof args?.gameId === "string" ? st.games[args.gameId] : undefined);
  /** A game's own notes, else the launcher-level ones. */
  const notesOf = (args?: Record<string, unknown>) => game(args)?.notes ?? st.notes;

  const callbacks = new Map<number, (m: unknown) => void>();
  let nextId = 1;
  const send = (channel: unknown, index: number, message: unknown) => {
    const id = (channel as { id?: number } | undefined)?.id;
    if (id !== undefined) callbacks.get(id)?.({ index, message });
  };
  const end = (channel: unknown, index: number) => {
    const id = (channel as { id?: number } | undefined)?.id;
    if (id !== undefined) callbacks.get(id)?.({ index, end: true });
  };

  /** The invited player's state of a game, made on first use. */
  const betaOf = (gameId: unknown) => {
    const id = String(gameId);
    return (st.channels[id] ??= { selected: "live", unlocked: true, installed: false });
  };
  const invited = () => st.scenario === "invited" || st.invited;
  /** The notice the first `take_channel_notices` returns (invited scenario), once. */
  let pendingNotice: MockNotice | undefined = notice ?? mockNoticeFromUrl();
  const takeNotices = (): unknown[] | null => {
    if (!invited()) return null;
    const n = pendingNotice;
    pendingNotice = undefined;
    const first = st.config.games[0]?.id;
    if (!n || first === undefined) return [];
    if (n === "unlocked") return [{ type: "unlocked", game: first, channel: BETA.name, label: BETA.label }];
    if (n === "unlock-failed") {
      return [{ type: "unlock-failed", message: "This invite link was already used. Press the button on the invite page again." }];
    }
    if (n === "game-added") return [{ type: "game-added", game: first, name: gameDisplayName(st.config, first) ?? first }];
    if (n === "game-ended") {
      return [{ type: "game-ended", game: "vega", name: "Vega Rift", installedBytes: 12_400_000_000, removed: false }];
    }
    const c = betaOf(first);
    c.unlocked = false;
    c.selected = "live";
    return [{ type: "access-ended", game: first, channel: BETA.name, label: BETA.label, installedBytes: 12_400_000_000 }];
  };
  const channelsOf = (id: string) => {
    const c = betaOf(id);
    return {
      game: id,
      selected: c.unlocked ? c.selected : "live",
      offline: false,
      channels: [
        { name: "live", label: "Live", default: true, unlocked: true, installed: true },
        ...(c.unlocked || c.installed ? [{ name: BETA.name, label: BETA.label, default: false, unlocked: c.unlocked, installed: c.installed }] : []),
      ],
    };
  };

  let prefs = { gameChoices: {}, closeOnPlay: false, language: "", autostart: false, installDirs: {} };

  const sync = async (args: Record<string, unknown> | undefined) => {
    if (invited() && args?.channel === BETA.name) betaOf(args.gameId).installed = true;
    const ch = args?.onEvent;
    // One update runs at a time: a remounted page's update replaces the ticking of the one before.
    for (const t of timers) clearInterval(t);
    timers.clear();
    if (st.scenario === "error") throw { kind: "Network", message: "Could not reach the update server." };
    if (st.scenario === "updating") {
      let i = 0;
      send(ch, i++, { event: "checking" });
      send(ch, i++, { event: "planned", data: { downloadFiles: 42, downloadBytes: UPDATING.totalBytes, delete: 0 } });
      let done = UPDATING_START;
      const progress = () => send(ch, i++, { event: "progress", data: { doneBytes: done, totalBytes: UPDATING.totalBytes } });
      progress();
      const t = setInterval(() => {
        done = Math.min(UPDATING.totalBytes - 1, done + (UPDATING.bytesPerSec * UPDATING.tickMs) / 1000);
        progress();
      }, UPDATING.tickMs);
      timers.add(t);
      return new Promise<never>(() => {});
    }
    delete updates[String(args?.gameId)];
    let i = 0;
    send(ch, i++, { event: "checking" });
    send(ch, i++, { event: "done", data: { outcome: { status: "upToDate" } } });
    end(ch, i);
    return { status: "upToDate" };
  };

  const handlers: Record<string, (args?: Record<string, unknown>) => unknown> = {
    "plugin:ludix-launcher|config": () => st.config,
    "plugin:ludix-launcher|prefs": () => prefs,
    "plugin:ludix-launcher|set_prefs": (a) => (prefs = (a?.prefs as typeof prefs) ?? prefs),
    "plugin:ludix-launcher|server_status": () => (st.offline ? { online: false } : { online: true, players: 1284 }),
    "plugin:ludix-launcher|news": (a) => {
      const own = game(a);
      const posts = own && own.posts !== undefined ? own.posts : st.posts;
      if (posts === null) throw NOT_PUBLISHED;
      return { updatedAt: UPDATED_AT, posts };
    },
    "plugin:ludix-launcher|welcome": (a) => {
      const own = game(a);
      const welcome = own && own.welcome !== undefined ? own.welcome : st.welcome;
      if (welcome === null) throw NOT_PUBLISHED;
      return { updatedAt: UPDATED_AT, markdown: welcome };
    },
    "plugin:ludix-launcher|game_status": (a) => {
      const own = game(a);
      const status = own && own.status !== undefined ? own.status : st.status;
      if (status === null) throw NOT_PUBLISHED;
      return st.offline ? { updatedAt: status.updatedAt, status: "offline" } : status;
    },
    "plugin:ludix-launcher|release_notes": (a) => ({ updatedAt: UPDATED_AT, channel: "live", releases: notesOf(a) }),
    "plugin:ludix-launcher|unseen_release_notes": (a) => {
      const newest = notesOf(a)[0];
      return newest && !st.seenNotes.has(newest.releaseId) ? newest : null;
    },
    "plugin:ludix-launcher|mark_release_notes_seen": (a) => {
      st.seenNotes.add(String(a?.releaseId));
      return null;
    },
    "plugin:ludix-launcher|open_url": (a) => {
      st.onAction?.({ action: "open", url: String(a?.url) });
      return null;
    },
    "plugin:ludix-launcher|discord_widget": () => mockDiscord(),
    "plugin:ludix-launcher|play": () => {
      st.onAction?.({ action: "play" });
      return { pid: 1 };
    },
    // Private channels: only the invited player has any; otherwise these answer as an unknown command (null).
    "plugin:ludix-launcher|access_status": () => (invited() ? st.config.games.map((g) => channelsOf(g.id)) : null),
    "plugin:ludix-launcher|take_channel_notices": () => takeNotices(),
    "plugin:ludix-launcher|set_channel": (a) => {
      if (invited()) betaOf(a?.gameId).selected = String(a?.channel);
      return null;
    },
    "plugin:ludix-launcher|channel_install_info": (a) => {
      if (!invited()) return null;
      const c = betaOf(a?.gameId);
      return {
        dir: "D:\\Games\\Beta",
        needsChoice: false,
        installed: c.installed,
        installedBytes: c.installed ? BETA.bytes : 0,
        neededBytes: c.installed ? 0 : BETA.bytes,
        freeBytes: BETA.free,
        drive: "D:",
      };
    },
    "plugin:ludix-launcher|set_channel_dir": (a) => (invited() ? { dir: String(a?.dir) } : null),
    "plugin:ludix-launcher|remove_channel": (a) => {
      if (!invited()) return null;
      betaOf(a?.gameId).installed = false;
      return { leftFiles: 0 };
    },
    "plugin:ludix-launcher|forget_access": (a) => {
      if (!invited()) return null;
      const c = betaOf(a?.gameId);
      c.unlocked = false;
      c.selected = "live";
      return null;
    },
    "plugin:ludix-launcher|create_channel_shortcut": (a) =>
      invited() ? `C:\\Users\\Player\\Desktop\\${String(a?.gameId)} (${BETA.label}).lnk` : null,
    "plugin:ludix|launcher_check": () =>
      st.scenario === "launcher-update" && !st.launcherUpdated ? { available: true, version: "1.5.0" } : { available: false },
    "plugin:ludix|launcher_install": (a) => {
      if (st.scenario !== "launcher-update") throw { kind: "Network", message: "Could not download the launcher update." };
      const ch = a?.onEvent;
      let i = 0;
      let downloaded = 0;
      send(ch, i++, { downloaded, total: LAUNCHER_UPDATE.totalBytes });
      return new Promise<{ installed: boolean }>((resolve) => {
        const t = setInterval(() => {
          downloaded = Math.min(LAUNCHER_UPDATE.totalBytes, downloaded + LAUNCHER_UPDATE.totalBytes / LAUNCHER_UPDATE.ticks);
          send(ch, i++, { downloaded, total: LAUNCHER_UPDATE.totalBytes });
          if (downloaded < LAUNCHER_UPDATE.totalBytes) return;
          clearInterval(t);
          launcherTimers.delete(t);
          send(ch, i++, { downloaded, total: LAUNCHER_UPDATE.totalBytes, installing: true });
          end(ch, i);
          resolve({ installed: true });
        }, LAUNCHER_UPDATE.tickMs);
        launcherTimers.add(t);
      });
    },
    // The restart: a moment of "Restarting the launcher…", then the page carries on as the new version.
    "plugin:process|restart": () =>
      new Promise<null>((resolve) => {
        const t = setTimeout(() => {
          launcherTimers.delete(t);
          st.launcherUpdated = true;
          resolve(null);
        }, LAUNCHER_UPDATE.restartMs);
        launcherTimers.add(t);
      }),
    "plugin:ludix|status": () => "idle",
    "plugin:ludix|check": (a) => {
      const v = Object.hasOwn(updates, String(a?.gameId)) ? updates[String(a?.gameId)] : undefined;
      return v
        ? { status: "updateAvailable", version: v, downloadFiles: 12, downloadBytes: 1_288_490_189, delete: 0 }
        : { status: "upToDate" };
    },
    "plugin:ludix|update": sync,
    "plugin:ludix|repair": sync,
    "plugin:ludix|launch": () => null,
    "plugin:event|listen": () => nextId++,
  };

  w.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (cb?: (m: unknown) => void, once = false) => {
      const id = nextId++;
      callbacks.set(id, (m) => {
        if (once) callbacks.delete(id);
        cb?.(m);
      });
      return id;
    },
    unregisterCallback: (id: number) => callbacks.delete(id),
    convertFileSrc: (p: string) => p,
    invoke: async (cmd: string, args?: Record<string, unknown>) => {
      const h = handlers[cmd];
      return h ? h(args) : null;
    },
  };
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  w.isTauri = true;
  w[BROWSER_MOCK_MARKER] = true;
  return true;
}

/**
 * Change what the installed mock answers from now on: the core's config, the news and welcome, the update
 * scenario. The page sees it on its next calls; remount it to run its start-up (config, update) again. False when
 * the mock is not installed.
 */
export function updateBrowserMock({ config, content, scenario, offline, invited, onAction }: BrowserMockUpdate): boolean {
  if (!state) return false;
  if (config) state.config = config;
  if (offline !== undefined) state.offline = offline;
  if (invited !== undefined) state.invited = invited;
  if (onAction) state.onAction = onAction;
  if (scenario && MOCK_SCENARIOS.includes(scenario)) {
    state.scenario = scenario;
    state.launcherUpdated = false; // picking the scenario again finds the launcher update again
  }
  if (content && Object.hasOwn(content, "news")) state.posts = toPosts(content.news ?? null);
  if (content && Object.hasOwn(content, "welcome")) state.welcome = content.welcome ?? null;
  if (content && Object.hasOwn(content, "games")) state.games = toGames(content.games);
  if (content && Object.hasOwn(content, "status")) state.status = content.status ?? null;
  if (content && Object.hasOwn(content, "notes")) {
    state.notes = content.notes ?? [];
    state.seenNotes.clear(); // new notes are unseen
  }
  return true;
}

/** Remove the mock and restore what was there (for tests). */
export function uninstallBrowserMock(): void {
  if (!saved) return;
  for (const t of [...timers, ...launcherTimers]) clearInterval(t);
  timers.clear();
  launcherTimers.clear();
  const w = window as unknown as Win;
  for (const k of KEYS) {
    if (saved[k] === undefined) delete w[k];
    else w[k] = saved[k];
  }
  saved = null;
  state = null;
}
