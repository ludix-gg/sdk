import { useCallback, useEffect, useSyncExternalStore } from "react";
import { listen } from "@tauri-apps/api/event";
import { core, type ChannelInfo, type ChannelNotice, type GameAccess } from "../core";

/** One channel of a game, as the kit shows it. */
export type ChannelView = ChannelInfo;

export interface ChannelsController {
  /** The channels the player can pick: the default one first, then the unlocked ones. Empty without private channels. */
  channels: ChannelView[];
  /** Every channel the launcher knows for the game, a channel whose access ended included while its files stay. */
  all: ChannelView[];
  /** The selected channel's name; empty until known (and without private channels). */
  current: string;
  /**
   * The channel to pass to `useGame(id, channel)`: undefined for the default channel (the SDK's default-channel events
   * carry no channel, so naming it would silence `onState` / `onExit`), else the selected channel's name.
   */
  channel: string | undefined;
  /** The launcher couldn't reach the server; the last known access is shown. */
  offline: boolean;
  /** Select a channel (remembered by the launcher). Rejects like `core.setChannel`. */
  select(name: string): Promise<void>;
  /**
   * False until the first `access_status` answer has been applied (also when it failed or an older launcher answered
   * null), then true for good. Wait for it before the start-up `game.update()`, so the saved channel is the one updated.
   */
  loaded: boolean;
  /** Ask the launcher again (after leaving or removing a channel). */
  refresh(): Promise<void>;
}

/** The channel events the launcher sends; it queues them until the page calls `take_channel_notices`. */
const EVENTS = ["unlocked", "access-ended", "unlock-failed", "channel-locked", "game-added", "game-ended"] as const;

/**
 * `{game, channel}`: the launcher selected a channel itself (`--channel` from a desktop shortcut while it was open).
 * Nothing to show: the channels are read again. Not queued: the first read after the page starts has it.
 */
const SELECTED = "ludix://channel-selected";
/** Private games joined or left the launcher (`useLauncherConfig`): so did their channels. */
export const GAMES_CHANGED = "ludix://games-changed";

interface Snapshot {
  /** Game id → its channels; absent until known. */
  access: Readonly<Record<string, GameAccess>>;
  /** Notices not dismissed yet, oldest first. */
  notices: readonly ChannelNotice[];
  /** Game id → channel → installed bytes an access-ended notice reported (for Remove once the access is gone). */
  ended: Readonly<Record<string, Readonly<Record<string, number>>>>;
  /** The first `access_status` answer (or its failure) has been applied. */
  loaded: boolean;
}

const EMPTY: Snapshot = { access: {}, notices: [], ended: {}, loaded: false };
let snap: Snapshot = EMPTY;
let started = false;
let unlisten: (() => void)[] = [];
let generation = 0;
/** Components using the channels now; when it goes from 0 to 1 again (the page was remounted), they are read again. */
let mounted = 0;
const listeners = new Set<() => void>();

function set(next: Partial<Snapshot>): void {
  snap = { ...snap, ...next };
  for (const l of listeners) l();
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

const getSnapshot = () => snap;

/** Ask the launcher for every game's channels; failures (no launcher, an older one) keep what is known. */
async function refresh(): Promise<void> {
  const gen = generation;
  try {
    // null: a launcher (or preview) that doesn't know the command; nothing is unlocked.
    const list = (await core.accessStatus()) ?? [];
    if (gen !== generation) return;
    set(Array.isArray(list) ? { access: Object.fromEntries(list.map((g) => [g.game, g])), loaded: true } : { loaded: true });
  } catch {
    // Nothing to show: the picker and the access section stay hidden.
    if (gen === generation && !snap.loaded) set({ loaded: true });
  }
}

function addNotice(n: ChannelNotice): void {
  const ended =
    n.type === "access-ended" ? { ...snap.ended, [n.game]: { ...snap.ended[n.game], [n.channel]: n.installedBytes } } : snap.ended;
  set({ notices: [...snap.notices, n], ended });
  // A locked --channel put the game back on live.
  if (n.type !== "unlock-failed") void refresh();
}

/** A component using the channels mounted: start once, and read the channels again after a remount of the page. */
function use(): () => void {
  if (mounted++ === 0 && started) void refresh();
  start();
  return () => {
    mounted--;
  };
}

/**
 * Once per page: subscribe to the channel events, then take what the launcher queued before (an invite link that
 * started it), in that order so nothing is lost or shown twice; then read the channels.
 */
function start(): void {
  if (started) return;
  started = true;
  const gen = generation;
  void (async () => {
    const subs = await Promise.all([
      ...EVENTS.map((e) =>
        listen<Record<string, unknown>>(`ludix://${e}`, (ev) => {
          if (gen === generation) addNotice({ ...ev.payload, type: e } as ChannelNotice);
        }).catch(() => undefined),
      ),
      ...[SELECTED, GAMES_CHANGED].map((e) =>
        listen(e, () => {
          if (gen === generation) void refresh();
        }).catch(() => undefined),
      ),
    ]);
    if (gen !== generation) {
      for (const u of subs) u?.();
      return;
    }
    unlisten = subs.filter((u): u is () => void => u !== undefined);
    try {
      const queued = await core.takeChannelNotices();
      if (gen === generation && Array.isArray(queued)) for (const n of queued) addNotice(n);
    } catch {
      // An older launcher: no notices.
    }
    await refresh();
  })();
}

/** The notices waiting to be shown, and a way to drop one once the player closed it. */
export function useChannelNotices(): { notices: readonly ChannelNotice[]; dismiss(n: ChannelNotice): void } {
  const s = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  useEffect(use, []);
  const dismiss = useCallback((n: ChannelNotice) => set({ notices: snap.notices.filter((x) => x !== n) }), []);
  return { notices: s.notices, dismiss };
}

/** Installed bytes an access-ended notice reported for a channel this session, if any. */
export function endedBytes(gameId: string, channel: string): number | undefined {
  return snap.ended[gameId]?.[channel];
}

/**
 * A game's channels (private channels, unlocked with an invite link): the ones to pick, the selected one and `select`.
 * Every component shares one copy, read from the launcher once and again after an unlock, an access that ended, a
 * change of channel, leaving or removing one.
 */
export function useChannels(gameId: string): ChannelsController {
  const s = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  useEffect(use, []);
  const access = s.access[gameId];
  const all = access?.channels ?? [];
  const channels = all.filter((c) => c.unlocked);
  const current = access?.selected ?? "";
  const isDefault = all.find((c) => c.name === current)?.default ?? true;

  const select = useCallback(
    async (name: string) => {
      await core.setChannel(gameId, name);
      const a = snap.access[gameId];
      if (a) set({ access: { ...snap.access, [gameId]: { ...a, selected: name } } });
    },
    [gameId],
  );

  return { channels, all, current, channel: isDefault ? undefined : current, offline: access?.offline ?? false, loaded: s.loaded, select, refresh };
}

/** Forget everything and unsubscribe (tests: a fresh page). */
export function resetChannelsForTests(): void {
  generation++;
  for (const u of unlisten) u();
  unlisten = [];
  started = false;
  mounted = 0;
  snap = EMPTY;
  for (const l of listeners) l();
}
