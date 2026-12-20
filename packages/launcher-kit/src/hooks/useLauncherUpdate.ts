import { useCallback, useEffect, useRef, useState } from "react";
import { launcher, type LauncherProgress, type LauncherUpdate, type LudixError } from "@ludix/sdk";
import { relaunch } from "@tauri-apps/plugin-process";
import { toLudixError } from "../core";

/**
 * What happens when a newer launcher is found:
 * - `auto`: install it and restart straight away (before the game update starts).
 * - `prompt`: ask the player first (`prompting`; render `<LauncherUpdateDialog>`). The game update waits until they
 *   pick Update now or Later.
 * - `manual`: only report it (`available`); the page calls `install()` itself.
 */
export type LauncherUpdateMode = "auto" | "prompt" | "manual";

export interface LauncherUpdateOptions {
  /** Default `manual` (or `auto` with `autoInstall`). */
  mode?: LauncherUpdateMode;
  /** The older spelling of `mode: "auto"`. `mode` wins when both are given. */
  autoInstall?: boolean;
}

/** The new fields (`restarting`, `prompting`, `deferred`, `later`) are optional so hand-made controllers (tests)
 * from before them still fit; the hook always sets them. */
export interface LauncherUpdateController {
  /** Set when a newer launcher is available. */
  available?: LauncherUpdate;
  /** The start-up check finished (found something or not, or failed). */
  checked: boolean;
  installing: boolean;
  /** The update is downloaded and the launcher is installing it and restarting (`installing` stays true). Set from
   * the plugin's `installing` event, before the Windows installer closes the window, so the restart doesn't look like
   * a crash. */
  restarting?: boolean;
  /**
   * Prompt mode: an update was found and the player hasn't picked Later; the dialog asks (and stays up through the
   * install, and after a failed one with Retry). False in the other modes.
   */
  prompting?: boolean;
  /** Prompt mode: the player picked Later. The update is still `available`; `install()` installs it. */
  deferred?: boolean;
  /**
   * The start-up check finished, no install is running and the player isn't being asked: the moment to bring the
   * game up to date. Same as `checked && !installing && !prompting`.
   */
  settled: boolean;
  /** The last install failed (`error` says why). Not fatal: `install()` retries. */
  installFailed: boolean;
  progress?: LauncherProgress;
  error?: LudixError;
  /** Download and install the update, then relaunch the app. */
  install(): Promise<void>;
  /** Prompt mode: not now. Closes the dialog and lets the game update go ahead. */
  later?(): void;
}

/**
 * Launcher self-update. Checks once on mount; `mode` says what happens with an update found (see
 * `LauncherUpdateMode`). A failed check or install is not fatal: `settled` turns true with `error` set (and
 * `installFailed` for an install), so the game update can go ahead; `install()` retries. In prompt mode a failed
 * install keeps asking (Retry or Later) until the player picks Later.
 */
export function useLauncherUpdate({ mode, autoInstall = false }: LauncherUpdateOptions = {}): LauncherUpdateController {
  const effective: LauncherUpdateMode = mode ?? (autoInstall ? "auto" : "manual");
  const [available, setAvailable] = useState<LauncherUpdate>();
  const [checked, setChecked] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [deferred, setDeferred] = useState(false);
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
    setProgress(undefined);
    try {
      const onProgress = (p: LauncherProgress) => {
        setProgress(p);
        // The installer starts in about a second, and on Windows it closes the launcher: say so now.
        if (p.installing) setRestarting(true);
      };
      if (await launcher.install(onProgress)) {
        setRestarting(true);
        await relaunch();
        // Still here: the restart didn't take this process down (the browser preview). Carry on as up to date.
      }
      setRestarting(false);
      setAvailable(undefined);
    } catch (e) {
      setRestarting(false);
      setError(toLudixError(e));
      setInstallFailed(true);
    } finally {
      running.current = false;
      setInstalling(false);
    }
  }, []);

  const later = useCallback(() => setDeferred(true), []);

  useEffect(() => {
    let live = true;
    launcher.check().then(
      (u) => {
        if (!live) return;
        if (u.available) {
          setAvailable(u);
          // Before `checked`: install() marks itself installing synchronously, so `settled` never
          // flips true between the check and the install.
          if (effective === "auto") void install();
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
  }, [effective, install]);

  const prompting = effective === "prompt" && available !== undefined && !deferred;
  const settled = checked && !installing && !prompting;
  return {
    available,
    checked,
    installing,
    restarting,
    prompting,
    deferred,
    settled,
    installFailed,
    progress,
    error,
    install,
    later,
  };
}
