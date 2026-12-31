import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { core, toLudixError, type PublicConfig } from "../core";
import type { LudixError } from "@ludix/sdk";
import { GAMES_CHANGED } from "./useChannels";

export interface LauncherConfig {
  /** Undefined until read. */
  config?: PublicConfig;
  /** Why it couldn't be read; the last config read stays. */
  error?: LudixError;
}

/**
 * The launcher's config (`core.config()`), read again when private games join or leave the launcher while it runs: its
 * `games` are the ones the launcher has right now.
 */
export function useLauncherConfig(): LauncherConfig {
  const [state, setState] = useState<LauncherConfig>({});
  useEffect(() => {
    let live = true;
    let latest = 0;
    let stop: (() => void) | undefined;
    const read = () => {
      const turn = ++latest;
      core.config().then(
        (config) => live && turn === latest && setState({ config }),
        (e) => live && turn === latest && setState((s) => ({ ...s, error: toLudixError(e) })),
      );
    };
    // Listening first, then reading: a game that joins in between is not missed.
    listen(GAMES_CHANGED, read)
      .then(
        (u) => (live ? (stop = u) : u()),
        () => {},
      )
      .then(() => live && read());
    return () => {
      live = false;
      stop?.();
    };
  }, []);
  return state;
}
