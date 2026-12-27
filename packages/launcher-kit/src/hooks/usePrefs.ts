import { createContext, createElement, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import type { LudixError } from "@ludix/sdk";
import { core, toLudixError, type Prefs } from "../core";
import { localError } from "../i18n/errors";

export interface PrefsController {
  /** Undefined until loaded. */
  prefs?: Prefs;
  /** Loading failed (the controls then stay disabled). */
  loadError?: LudixError;
  /**
   * Save a change through the core's `set_prefs` (merged over the current prefs; `gameChoices` are
   * merged per game and per option). Resolves to `undefined` on success, or the core's error for an inline
   * message; on failure the shown prefs stay as they were.
   */
  save(patch: Partial<Prefs>): Promise<LudixError | undefined>;
}

const PrefsContext = createContext<PrefsController | null>(null);

function usePrefsState(enabled: boolean): PrefsController {
  const [prefs, setPrefs] = useState<Prefs>();
  const [loadError, setLoadError] = useState<LudixError>();
  const current = useRef<Prefs | undefined>(undefined);

  useEffect(() => {
    if (!enabled) return;
    let live = true;
    core.prefs().then(
      (p) => {
        if (!live) return;
        current.current = p;
        setPrefs(p);
      },
      (e) => {
        if (live) setLoadError(toLudixError(e));
      },
    );
    return () => {
      live = false;
    };
  }, [enabled]);

  const save = useCallback(async (patch: Partial<Prefs>) => {
    const base = current.current;
    if (!base) return localError("Invalid", "error.prefsNotLoaded");
    try {
      const gameChoices = { ...base.gameChoices };
      for (const [id, choices] of Object.entries(patch.gameChoices ?? {})) {
        gameChoices[id] = { ...gameChoices[id], ...choices };
      }
      const next = await core.setPrefs({ ...base, ...patch, gameChoices });
      current.current = next;
      setPrefs(next);
      return undefined;
    } catch (e) {
      return toLudixError(e);
    }
  }, []);

  return { prefs, loadError, save };
}

/** Shares one prefs state between everything below it; inside another provider, that one's. */
export function PrefsProvider({ children }: { children: ReactNode }) {
  return createElement(PrefsContext.Provider, { value: usePrefs() }, children);
}

/**
 * The player's saved preferences, read from and written through the native core. Inside a
 * `PrefsProvider` (the settings modal has one) every caller shares the same state.
 */
export function usePrefs(): PrefsController {
  const shared = useContext(PrefsContext);
  const own = usePrefsState(shared === null);
  return shared ?? own;
}
