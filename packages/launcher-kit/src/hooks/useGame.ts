import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { game as sdkGame, LudixError, type CheckResult, type NoBuild, type SyncEvent, type SyncOutcome } from "@ludix/sdk";
import { core, onChannelRemoved, toLudixError } from "../core";
import { localError, noBuildError } from "../i18n/errors";

/** What the UI shows for a game. `ready` means known up to date; `idle` means not known yet. */
export type GameUiState = "idle" | "checking" | "updating" | "ready" | "running" | "error";

export interface Progress {
  phase: "downloading" | "deleting";
  /** Bytes downloaded so far. */
  done: number;
  /** Bytes to download in this update. */
  total: number;
  /** Recent download speed; 0 until measurable. */
  bytesPerSec: number;
  /** Seconds left at the recent speed; absent until measurable. */
  etaSec?: number;
}

export interface GameController {
  id: string;
  state: GameUiState;
  progress?: Progress;
  error?: LudixError;
  /** Installed version, when this session learned it (after an update). */
  version?: string;
  /** Version of an update `check()` found and that is not installed yet. */
  available?: string;
  /**
   * True once this hook knows this channel's copy is installed: it was `ready` or `running`, or an update finished.
   * Undefined (or false) is "not known": a check of a channel with nothing installed also reports `available`.
   */
  installed?: boolean;
  /** Ask whether an update is available, without downloading. */
  check(): Promise<void>;
  /** Check and download whatever is needed (the normal start-up path; also the retry). */
  update(): Promise<void>;
  /** Re-check every file and fix broken ones. */
  repair(): Promise<void>;
  /**
   * Check for a newer release (3 s at most), update to it if there is one (`updating` with progress; no launch if the
   * update fails), then launch through the core (`play`), which builds the arguments. A failed check launches the
   * installed version, with no error.
   */
  play(): Promise<void>;
}

/** Speed is measured over this window. */
const SPEED_WINDOW_MS = 3000;

/** The plugin gives up Play's own check after this long. */
const PLAY_CHECK_TIMEOUT_MS = 3000;
/**
 * Play waits at most this long in all for a check (its own, or a background one already in flight), then launches the
 * installed version: a little longer than the plugin's limit, so the plugin decides and a last-moment answer counts.
 */
const PLAY_WAIT_MS = PLAY_CHECK_TIMEOUT_MS + 250;
/**
 * A background check gives up after this long. Play does not wait for it beyond its own 3 s: the plugin lets a launch
 * through while a check is in flight, and a late answer still shows (`available`) for next time.
 */
const BACKGROUND_CHECK_TIMEOUT_MS = 10_000;
/** A background check also runs every this often, besides when the window regains focus. */
const BACKGROUND_INTERVAL_MS = 15 * 60_000;
/** At most one background check per game and channel in this window, whatever triggers it and however many hooks. */
const BACKGROUND_THROTTLE_MS = 2 * 60_000;

/**
 * Background checks, shared by every mounted hook of one game and channel (key `id` + NUL + channel): when the last
 * one started (`performance.now()`), the one in flight (its answer, undefined if it failed), and the hooks that take
 * its answer.
 */
interface Background {
  last: number;
  inflight?: Promise<CheckResult | undefined>;
  listeners: Set<(r: CheckResult) => void>;
}
const backgrounds = new Map<string, Background>();

function background(key: string): Background {
  let b = backgrounds.get(key);
  if (!b) {
    b = { last: -Infinity, listeners: new Set() };
    backgrounds.set(key, b);
  }
  return b;
}

/** `p`'s answer, or undefined if it fails or takes longer than `ms`. */
function within<T>(p: Promise<T>, ms: number): Promise<T | undefined> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<undefined>((r) => (timer = setTimeout(() => r(undefined), ms)));
  return Promise.race([p.catch(() => undefined), late]).finally(() => clearTimeout(timer));
}

function staleError(): LudixError {
  return localError("Network", "error.outdatedList");
}

/**
 * Game state, progress and actions for one configured game, from SDK events and status. `channel` is a channel other
 * than the game's default one (`useChannels(id).channel`): every action, and play, then acts on that channel's copy.
 * Leave it undefined for the default channel. A change of channel starts over from `idle`.
 *
 * `play()` first checks for a newer release (giving up after 3 s): if there is one it updates, then launches; if the
 * check fails it launches the installed version, with no error. A game with no build for this computer is `error`,
 * saying so, unless a copy from before is installed: that one is `ready` and plays. While the game is `ready` the hook also checks quietly
 * when the window regains focus and every 15 minutes (at most once per 2 minutes per game and channel, however many
 * hooks are mounted): a newer release makes it `idle` with `available` set, so Play reads UPDATE.
 */
export function useGame(id = "main", channel?: string): GameController {
  const handle = useMemo(() => (channel === undefined ? sdkGame(id) : sdkGame(id, channel)), [id, channel]);
  const key = `${id}\u0000${channel ?? ""}`;
  const [state, setStateRaw] = useState<GameUiState>("idle");
  const [progress, setProgress] = useState<Progress>();
  const [error, setError] = useState<LudixError>();
  const [version, setVersion] = useState<string>();
  const [available, setAvailableRaw] = useState<string>();
  const [installed, setInstalled] = useState(false);
  const stateRef = useRef<GameUiState>("idle");
  const availableRef = useRef<string | undefined>(undefined);
  /** True while this hook drives a check/update/repair/play; its promise sets the final state. */
  const busy = useRef(false);
  /** Actions of this hook waiting for a background check in flight; no background check starts or lands meanwhile. */
  const waiting = useRef(0);
  const samples = useRef<{ t: number; done: number }[]>([]);
  /**
   * Counts SDK state/exit events. A `status()` answer is applied only if no event arrived while
   * it was in flight: events are newer, so a late answer can't undo them (e.g. leave RUNNING
   * stuck after the game already exited).
   */
  const events = useRef(0);

  const setState = useCallback((s: GameUiState) => {
    stateRef.current = s;
    setStateRaw(s);
    if (s === "ready" || s === "running") setInstalled(true);
  }, []);
  const setAvailable = useCallback((v: string | undefined) => {
    availableRef.current = v;
    setAvailableRaw(v);
  }, []);
  /** The game stopped running: UPDATE if a newer release was found meanwhile, else ready. */
  const leaveRunning = useCallback(() => setState(availableRef.current ? "idle" : "ready"), [setState]);

  /** The handle the state belongs to: another one (another channel) starts over. */
  const shown = useRef(handle);
  /** Whether this render's handle is still the one shown: an action of another channel must not touch the state. */
  const mine = useCallback(() => shown.current === handle, [handle]);

  useEffect(() => {
    if (shown.current !== handle) {
      shown.current = handle;
      setProgress(undefined);
      setError(undefined);
      setVersion(undefined);
      setAvailable(undefined);
      setInstalled(false);
      setState("idle");
    }
    let live = true;
    const unlisten: Promise<() => void>[] = [
      handle.onState((s) => {
        if (!live) return;
        events.current++;
        if (s === "running") setState("running");
        else if (s === "idle") {
          if (stateRef.current === "running") leaveRunning();
          else if (!busy.current && (stateRef.current === "checking" || stateRef.current === "updating"))
            setState("idle");
        } else if (!busy.current && !(s === "checking" && stateRef.current === "ready")) {
          // A ready hook shows `checking` only for a check it drives itself: the plugin's event for a quiet check (a
          // background one, Play's) may arrive after its answer, and must not leave the hook on UPDATE for nothing.
          setState(s);
        }
      }),
      handle.onExit(() => {
        if (!live) return;
        events.current++;
        if (stateRef.current === "running") leaveRunning();
      }),
    ];
    const readStatus = () => {
      const seen = events.current;
      handle.status().then(
        (s) => {
          if (live && s !== "idle" && !busy.current && events.current === seen) setState(s);
        },
        () => {},
      );
    };
    readStatus();
    // This channel's files were removed (Settings → Game, an access-ended notice): nothing is installed any more, so
    // start over from `idle` (Play then asks to install) and read the status again.
    const offRemoved = onChannelRemoved((g, c) => {
      if (!live || g !== id || c !== channel || busy.current) return;
      setProgress(undefined);
      setError(undefined);
      setVersion(undefined);
      setAvailable(undefined);
      setInstalled(false);
      setState("idle");
      readStatus();
    });
    return () => {
      live = false;
      offRemoved();
      for (const u of unlisten) u.then((f) => f(), () => {});
    };
  }, [channel, handle, id, leaveRunning, setAvailable, setState]);

  // Background checks: on focus, on becoming visible, and on an interval; only while `ready` and not busy.
  useEffect(() => {
    const b = background(key);
    let live = true;
    const idle = () => live && !busy.current && waiting.current === 0 && stateRef.current === "ready";
    const take = (r: CheckResult) => {
      if (!live || r.status !== "updateAvailable") return;
      if (idle()) {
        setAvailable(r.version);
        setState("idle");
      } else if (busy.current || stateRef.current === "running") {
        // Noted for later: UPDATE once the game exits or the action ends.
        setAvailable(r.version);
      }
    };
    b.listeners.add(take);
    const trigger = () => {
      if (!idle() || b.inflight) return;
      const now = performance.now();
      if (now - b.last < BACKGROUND_THROTTLE_MS) return;
      b.last = now;
      const p = handle.check({ timeoutMs: BACKGROUND_CHECK_TIMEOUT_MS }).then(
        (r) => {
          for (const l of b.listeners) l(r);
          return r;
        },
        // Silent: a failed background check leaves the state as it was.
        () => undefined,
      );
      b.inflight = p;
      void p.finally(() => {
        if (b.inflight === p) b.inflight = undefined;
      });
    };
    const onVisibility = () => {
      if (document.visibilityState === "visible") trigger();
    };
    window.addEventListener("focus", trigger);
    document.addEventListener("visibilitychange", onVisibility);
    const timer = setInterval(trigger, BACKGROUND_INTERVAL_MS);
    return () => {
      live = false;
      b.listeners.delete(take);
      window.removeEventListener("focus", trigger);
      document.removeEventListener("visibilitychange", onVisibility);
      clearInterval(timer);
    };
  }, [handle, key, setAvailable, setState]);

  /**
   * The background check in flight for this game and channel, if any: update, repair and check wait for it instead of
   * being refused as busy.
   */
  const afterBackground = useCallback((): Promise<void> | undefined => {
    const p = background(key).inflight;
    if (!p) return undefined;
    waiting.current++;
    return p.then(() => {
      waiting.current--;
    });
  }, [key]);

  const fail = useCallback(
    (e: unknown) => {
      const err = toLudixError(e);
      setProgress(undefined);
      if (err.kind === "Cancelled") {
        setState("idle");
        return;
      }
      setError(err);
      setState("error");
    },
    [setState],
  );

  /** The game has no build for this computer; true when a copy from before can still be played. */
  const takeNoBuild = useCallback(
    (r: NoBuild): boolean => {
      setAvailable(undefined);
      if (!r.installed) setError(noBuildError(r));
      setState(r.installed ? "ready" : "error");
      return r.installed;
    },
    [setAvailable, setState],
  );

  const onEvent = useCallback(
    (e: SyncEvent) => {
      const now = Date.now();
      switch (e.event) {
        case "checking":
          setState("checking");
          break;
        case "planned":
          samples.current = [{ t: now, done: 0 }];
          setState("updating");
          setProgress({ phase: "downloading", done: 0, total: e.data.downloadBytes, bytesPerSec: 0 });
          break;
        case "progress": {
          const { doneBytes: done, totalBytes: total } = e.data;
          const s = samples.current.filter((x) => now - x.t <= SPEED_WINDOW_MS);
          s.push({ t: now, done });
          samples.current = s;
          const first = s[0]!;
          const dt = (now - first.t) / 1000;
          const bytesPerSec = dt >= 0.5 ? Math.max(0, (done - first.done) / dt) : 0;
          const etaSec = bytesPerSec > 0 ? Math.ceil((total - done) / bytesPerSec) : undefined;
          setState("updating");
          setProgress({ phase: "downloading", done, total, bytesPerSec, etaSec });
          break;
        }
        case "deleting":
          setProgress((p) => (p ? { ...p, phase: "deleting" } : p));
          break;
        default:
          break;
      }
    },
    [setState],
  );

  /**
   * An update or repair with its states and progress; true once up to date. The caller holds `busy`. From Play the
   * state stays as it is until the download starts (Play's button already reads STARTING…): no `checking`. Nothing
   * is shown once the channel changed.
   */
  const runSync = useCallback(
    async (run: (cb: (e: SyncEvent) => void) => Promise<SyncOutcome>, fromPlay = false): Promise<boolean> => {
      setError(undefined);
      setProgress(undefined);
      if (!fromPlay) setState("checking");
      try {
        const out = await run((e) => {
          if (mine() && !(fromPlay && e.event === "checking")) onEvent(e);
        });
        if (!mine()) return false;
        setProgress(undefined);
        if (out.status === "stale") {
          setError(staleError());
          setState("error");
          return false;
        }
        if (out.status === "noBuild") return takeNoBuild(out);
        if (out.status === "updated") setVersion(out.version);
        setAvailable(undefined);
        setState("ready");
        return true;
      } catch (e) {
        if (mine()) fail(e);
        return false;
      }
    },
    [fail, mine, onEvent, setAvailable, setState, takeNoBuild],
  );

  const sync = useCallback(
    async (run: (cb: (e: SyncEvent) => void) => Promise<SyncOutcome>) => {
      if (busy.current) return;
      const bg = afterBackground();
      if (bg) await bg;
      if (busy.current || !mine()) return;
      busy.current = true;
      try {
        await runSync(run);
      } finally {
        busy.current = false;
      }
    },
    [afterBackground, mine, runSync],
  );

  const update = useCallback(() => sync((cb) => handle.update(cb)), [handle, sync]);
  const repair = useCallback(() => sync((cb) => handle.repair(cb)), [handle, sync]);

  const check = useCallback(async () => {
    if (busy.current) return;
    const bg = afterBackground();
    if (bg) await bg;
    if (busy.current || !mine()) return;
    busy.current = true;
    setError(undefined);
    setState("checking");
    try {
      const r = await handle.check();
      if (!mine()) return;
      if (r.status === "upToDate") {
        setAvailable(undefined);
        setState("ready");
      } else if (r.status === "updateAvailable") {
        setAvailable(r.version);
        setState("idle");
      } else if (r.status === "noBuild") {
        takeNoBuild(r);
      } else {
        setError(staleError());
        setState("error");
      }
    } catch (e) {
      if (mine()) fail(e);
    } finally {
      busy.current = false;
    }
  }, [afterBackground, fail, handle, mine, setAvailable, setState, takeNoBuild]);

  const play = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setError(undefined);
    try {
      // A release pushed while the launcher was open: update first. Play waits at most 3 s in all, for a background
      // check already in flight (its answer) or its own; no answer by then launches what is installed, with no error.
      const pending = background(key).inflight;
      const r = await within(pending ?? handle.check({ timeoutMs: PLAY_CHECK_TIMEOUT_MS }), PLAY_WAIT_MS);
      // The channel changed meanwhile: that is not the copy the player asked for any more.
      if (!mine()) return;
      if (r?.status === "updateAvailable" && !(await runSync((cb) => handle.update(cb), true))) return;
      if (!mine()) return;
      if (r?.status === "noBuild" && !takeNoBuild(r)) return;
      await core.play(id, channel);
      // The plugin's state events drive RUNNING (and its end). Confirm with status() only in
      // case they were missed, and only if no event came in meanwhile.
      const seen = events.current;
      const s = await handle.status().catch(() => undefined);
      if (s === "running" && events.current === seen && mine()) setState("running");
    } catch (e) {
      if (mine()) fail(e);
    } finally {
      busy.current = false;
      // A background check that answered late, while Play ran and the game is not running (any more): UPDATE.
      if (mine() && stateRef.current === "ready" && availableRef.current) setState("idle");
    }
  }, [channel, fail, handle, id, key, mine, runSync, setState, takeNoBuild]);

  return { id, state, progress, error, version, available, installed, check, update, repair, play };
}
