import { core, type GameStatusDto } from "../core";
import { mockGameStatus } from "../news/mock";
import { useContent } from "./useContent";

/** How often `status.json` is read again: one minute (the server rewrites it at most once a minute). */
export const STATUS_REFRESH_MS = 60_000;

export interface GameStatusOptions {
  /** A game's own status (its project's file) instead of the launcher's. Loads again when it changes. */
  gameId?: string;
  /** Milliseconds between reads (default 60 000). */
  refreshMs?: number;
}

/**
 * The server status and player count the owner publishes (`core.gameStatus(gameId)`), read again every `refreshMs`;
 * `status` is null while none is set (no `status.json`: the widgets hide). A failed read keeps the last status.
 * `mockGameStatus()` outside Tauri.
 */
export function useGameStatus({ gameId, refreshMs = STATUS_REFRESH_MS }: GameStatusOptions = {}) {
  const { data, loading, error } = useContent<GameStatusDto | null>(
    () => core.gameStatus(gameId),
    () => mockGameStatus(),
    null,
    refreshMs,
    gameId,
  );
  return { status: data, loading, error };
}
