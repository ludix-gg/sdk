import { useCallback, useEffect, useRef, useState } from "react";
import { launcher, type LauncherProgress, type LauncherUpdate, type LudixError } from "@ludix/sdk";
import { relaunch } from "@tauri-apps/plugin-process";
import { toLudixError } from "../core";

export interface LauncherUpdateController {
  /** Set when a newer launcher is available. */
  available?: LauncherUpdate;
  /** The start-up check finished (found something or not, or failed). */
  checked: boolean;
  installing: boolean;
  /**
   * The start-up check finished and no install is running (nothing found, the check failed, or the
   * install failed): the moment to bring the game up to date. Same as `checked && !installing`.
   */
  settled: boolean;
  /** The last install failed (`error` says why). Not fatal: `install()` retries. */
  installFailed: boolean;
  progress?: LauncherProgress;
  error?: LudixError;
  /** Download and install the update, then relaunch the app. */
  install(): Promise<void>;
}

/**
 * Launcher self-update. Checks once on mount. With `autoInstall`, an update found is installed
 * and the launcher relaunched straight away (the Hero flow: before the game update starts).
 * A failed check or install is not fatal: `settled` turns true with `error` set (and
 * `installFailed` for an install), so the game update can go ahead; `install()` retries.
 */
export function useLauncherUpdate({ autoInstall = false } = {}): LauncherUpdateController {
  const [available, setAvailable] = useState<LauncherUpdate>();
  const [checked, setChecked] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [installFailed, setInstallFailed] = useState(false);
  const [progress, setProgress] = useState<LauncherProgress>();
  const [error, setError] = useState<LudixError>();
  const running = useRef(false);

  const install = useCallback(async () => {
    if (running.current) return;
    running.current = true;
    setInstalling(true);
    setInstallFailed(false);
    setError(undefined);
    try {
      if (await launcher.install(setProgress)) await relaunch();
      else setAvailable(undefined);
    } catch (e) {
      setError(toLudixError(e));
      setInstallFailed(true);
    } finally {
      running.current = false;
      setInstalling(false);
    }
  }, []);

  useEffect(() => {
    let live = true;
    launcher.check().then(
      (u) => {
        if (!live) return;
        if (u.available) {
          setAvailable(u);
          // Before `checked`: install() marks itself installing synchronously, so `settled` never
          // flips true between the check and the install.
          if (autoInstall) void install();
        }
        setChecked(true);
      },
      (e) => {
        if (!live) return;
        setError(toLudixError(e));
        setChecked(true);
      },
    );
    return () => {
      live = false;
    };
  }, [autoInstall, install]);

  const settled = checked && !installing;
  return { available, checked, installing, settled, installFailed, progress, error, install };
}
