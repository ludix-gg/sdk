/**
 * Wire types. They mirror the DTOs of `tauri-plugin-ludix` (all JSON is camelCase).
 *
 * The discriminated unions are open for extension: later plugin versions may add new event
 * kinds or statuses. Consumers should ignore kinds they do not know (a `switch` with a
 * `default` that does nothing).
 */

/** Stable error categories. Switch on `LudixError.kind`. */
export type ErrorKind =
  | "NotConfigured"
  | "GameRunning"
  | "Busy"
  | "Cancelled"
  | "Network"
  | "BadSignature"
  | "Damaged"
  | "FileLocked"
  | "DiskFull"
  | "Io"
  | "Invalid"
  | "AccessEnded"
  | "Unavailable";

export const ERROR_KINDS: readonly ErrorKind[] = [
  "NotConfigured",
  "GameRunning",
  "Busy",
  "Cancelled",
  "Network",
  "BadSignature",
  "Damaged",
  "FileLocked",
  "DiskFull",
  "Io",
  "Invalid",
  "AccessEnded",
  "Unavailable",
];

/** One configured game, as listed by `games()`. */
export interface GameInfo {
  id: string;
  project: string;
  channel: string;
  installDir: string;
  /** Whether `launch` is available (an executable is configured). */
  launchable: boolean;
  allowExtraArgs: boolean;
}

/** Per-game state. */
export type GameState = "idle" | "checking" | "updating" | "running";

/**
 * The game has no build this computer can run. Nothing was changed. `installed`: a copy from before is there and
 * this computer can run it.
 */
export interface NoBuild {
  status: "noBuild";
  /**
   * `notOffered`: none for this system. `otherProcessor`: one for this system, but for another processor.
   * `needsRosetta`: only an Intel one, and this Mac has no Rosetta.
   */
  reason: "notOffered" | "otherProcessor" | "needsRosetta";
  /** This computer's system; left out for another one. */
  system?: "windows" | "macos" | "linux";
  installed: boolean;
}

export type CheckResult =
  | { status: "upToDate" }
  | { status: "updateAvailable"; version: string; downloadFiles: number; downloadBytes: number; delete: number }
  | { status: "stale"; seen: number; last: number }
  | NoBuild;

export type SyncOutcome =
  | { status: "upToDate" }
  | { status: "updated"; releaseId: string; version: string }
  | { status: "stale"; seen: number; last: number }
  | NoBuild;

export type VerifyReport =
  | {
      status: "verified";
      releaseId: string;
      version: string;
      /** No missing and no mismatched files. */
      ok: boolean;
      missing: string[];
      mismatched: string[];
      /** Files an update would delete. */
      extra: string[];
    }
  | { status: "stale"; seen: number; last: number }
  | NoBuild;

/**
 * Events streamed to the `onEvent` callback of `update`/`repair`. Order: `checking`, then
 * either `done` or `planned`, `progress`*, `deleting`*, `done`. `progress` is throttled
 * (at most 10 per second) and the last one before `done` has `doneBytes === totalBytes`.
 * Failures reject the call instead of sending `done`. Ignore unknown `event` values.
 */
export type SyncEvent =
  | { event: "checking" }
  | { event: "planned"; data: { downloadFiles: number; downloadBytes: number; delete: number } }
  | { event: "progress"; data: { doneBytes: number; totalBytes: number } }
  | { event: "deleting"; data: { path: string } }
  | { event: "done"; data: { outcome: SyncOutcome } };

export interface LauncherUpdate {
  available: boolean;
  version?: string;
  notes?: string;
}

/** Cumulative launcher download progress; `total` is absent if the server sent no length. */
export interface LauncherProgress {
  downloaded: number;
  total?: number;
  /**
   * Set on the last event only: the download is done and the installer starts in about a second. On Windows the
   * installer ends the process, so this is the moment to show that the launcher is restarting.
   */
  installing?: boolean;
}
