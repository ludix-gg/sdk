import { call, callWithChannel } from "./ipc.js";
import type { LauncherProgress, LauncherUpdate } from "./types.js";

/** Self-update of the launcher app itself. */
export const launcher = {
  /** Is a newer launcher available on the configured channel? */
  check(): Promise<LauncherUpdate> {
    return call<LauncherUpdate>("launcher_check");
  },

  /**
   * Download, verify the signature and install the update, reporting cumulative progress.
   * Resolves `true` if an update was installed, `false` if none was available (nothing done).
   * Skip `relaunch()` when it is `false`.
   *
   * This does NOT relaunch the app. After it resolves, call `relaunch()` from
   * `@tauri-apps/plugin-process`. On Windows the installer may end the process before this
   * promise resolves: the last progress event (`installing: true`) comes about a second before
   * the installer starts, so show "restarting" when it arrives rather than when this resolves.
   */
  async install(onProgress?: (p: LauncherProgress) => void): Promise<boolean> {
    const r = await callWithChannel<{ installed: boolean }, LauncherProgress>("launcher_install", {}, onProgress);
    return r.installed;
  },
};
