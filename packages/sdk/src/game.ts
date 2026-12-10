import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { call, callWithChannel } from "./ipc.js";
import type { CheckResult, GameInfo, GameState, SyncEvent, SyncOutcome, VerifyReport } from "./types.js";

/**
 * Handle for one configured game, on one of its channels. Without a channel it acts on the game's
 * default (baked) channel and its install folder, as always; with one (e.g. `"beta"`) every command
 * acts on that channel's own folder, and the listeners only see that channel's events.
 */
export interface Game {
  readonly id: string;
  /** The channel passed to `game()`; undefined for the default channel. */
  readonly channel?: string;
  status(): Promise<GameState>;
  /**
   * What `update()` would do, without downloading anything. With `timeoutMs` the check gives up after
   * that long and rejects with a `Network` error; the game's slot is released at once, so `launch()`
   * right after is not refused as busy. Without it the check has no limit of its own.
   */
  check(options?: { timeoutMs?: number }): Promise<CheckResult>;
  update(onEvent?: (e: SyncEvent) => void): Promise<SyncOutcome>;
  verify(): Promise<VerifyReport>;
  repair(onEvent?: (e: SyncEvent) => void): Promise<SyncOutcome>;
  cancel(): Promise<void>;
  /**
   * Spawn the game. Resolves once the process has started. The plugin also returns the pid,
   * which is available from Rust (`Ludix::launch`); the JS API drops it.
   */
  launch(extraArgs?: string[]): Promise<void>;
  /** Called on every state change of this game. */
  onState(cb: (s: GameState) => void): Promise<UnlistenFn>;
  /** Called when a launched process of this game ends; `code` is null if killed by a signal. */
  onExit(cb: (code: number | null) => void): Promise<UnlistenFn>;
}

/** The games configured in the host app. */
export function games(): Promise<GameInfo[]> {
  return call<GameInfo[]>("games");
}

/**
 * Pass `channel` only for a channel other than the game's default one: the default channel's events
 * carry no `channel`, so `game(id, <default channel name>)` would act on the right folder but its
 * `onState`/`onExit` would see nothing.
 */
export function game(id: string, channel?: string): Game {
  const args: Record<string, unknown> = channel === undefined ? { gameId: id } : { gameId: id, channel };
  const mine = (p: { gameId: string; channel?: string | null }) =>
    p.gameId === id && (p.channel ?? undefined) === channel;
  return {
    id,
    ...(channel === undefined ? {} : { channel }),
    status: () => call<GameState>("status", args),
    check: (options) =>
      call<CheckResult>("check", options?.timeoutMs === undefined ? args : { ...args, timeoutMs: options.timeoutMs }),
    update: (onEvent) => callWithChannel<SyncOutcome, SyncEvent>("update", args, onEvent),
    verify: () => call<VerifyReport>("verify", args),
    repair: (onEvent) => callWithChannel<SyncOutcome, SyncEvent>("repair", args, onEvent),
    cancel: async () => {
      await call("cancel", args);
    },
    launch: async (extraArgs) => {
      await call("launch", extraArgs === undefined ? args : { ...args, extraArgs });
    },
    onState: (cb) =>
      listen<{ gameId: string; channel?: string; state: GameState }>("ludix://game-state", (e) => {
        if (mine(e.payload)) cb(e.payload.state);
      }),
    onExit: (cb) =>
      listen<{ gameId: string; channel?: string; code: number | null }>("ludix://game-exited", (e) => {
        if (mine(e.payload)) cb(e.payload.code);
      }),
  };
}
