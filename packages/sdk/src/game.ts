import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { call, callWithChannel } from "./ipc.js";
import type { CheckResult, GameInfo, GameState, SyncEvent, SyncOutcome, VerifyReport } from "./types.js";

/** Handle for one configured game. */
export interface Game {
  readonly id: string;
  status(): Promise<GameState>;
  check(): Promise<CheckResult>;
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

export function game(id: string): Game {
  const args = { gameId: id };
  return {
    id,
    status: () => call<GameState>("status", args),
    check: () => call<CheckResult>("check", args),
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
      listen<{ gameId: string; state: GameState }>("ludix://game-state", (e) => {
        if (e.payload.gameId === id) cb(e.payload.state);
      }),
    onExit: (cb) =>
      listen<{ gameId: string; code: number | null }>("ludix://game-exited", (e) => {
        if (e.payload.gameId === id) cb(e.payload.code);
      }),
  };
}
