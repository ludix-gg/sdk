import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { game, LudixError, type CheckResult, type GameState, type SyncEvent, type SyncOutcome } from "@ludix/sdk";
import { useGame, type GameController } from "../src/hooks/useGame";
import { PlayButton } from "../src/components/PlayButton";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
// The private-channel test uses the real SDK handle, whose listeners go through `listen`.
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@ludix/sdk", async (orig) => ({
  ...(await orig<typeof import("@ludix/sdk")>()),
  game: vi.fn(),
}));

const UP_TO_DATE: CheckResult = { status: "upToDate" } as CheckResult;
const AVAILABLE: CheckResult = {
  status: "updateAvailable",
  version: "2",
  downloadFiles: 1,
  downloadBytes: 1000,
  delete: 0,
} as CheckResult;

/** A fake SDK game handle whose events the test drives. */
function fakeHandle() {
  let stateCb: ((s: GameState) => void) | undefined;
  let syncCb: ((e: SyncEvent) => void) | undefined;
  let finish!: (o: SyncOutcome) => void;
  let fail!: (e: unknown) => void;
  const sync = vi.fn((onEvent?: (e: SyncEvent) => void) => {
    syncCb = onEvent;
    return new Promise<SyncOutcome>((res, rej) => {
      finish = res;
      fail = rej;
    });
  });
  const h = {
    id: "main",
    status: vi.fn(async (): Promise<GameState> => "idle"),
    check: vi.fn(async (_o?: { timeoutMs?: number }): Promise<CheckResult> => UP_TO_DATE),
    update: sync,
    repair: sync,
    verify: vi.fn(),
    cancel: vi.fn(async () => {}),
    launch: vi.fn(),
    onState: vi.fn(async (cb: (s: GameState) => void) => {
      stateCb = cb;
      return () => {};
    }),
    onExit: vi.fn(async () => () => {}),
  };
  return {
    h,
    state: (s: GameState) => act(() => stateCb!(s)),
    event: (e: SyncEvent) => act(() => syncCb!(e)),
    finish: (o: SyncOutcome) => act(async () => finish(o)),
    fail: (e: unknown) => act(async () => fail(e)),
  };
}

let fake: ReturnType<typeof fakeHandle>;
/** Each test uses its own game id: the background-check throttle is shared by every hook of a game and channel. */
let n = 0;
const nextId = () => `g${++n}`;

const played = () => vi.mocked(invoke).mock.calls.filter(([c]) => c === "plugin:ludix-launcher|play");

/** A mounted useGame brought to `ready` by an up-to-date check; the check mock is cleared after. */
async function readyGame(id = nextId(), channel?: string) {
  fake = fakeHandle();
  vi.mocked(game).mockReturnValue(fake.h as never);
  const hook = renderHook(() => useGame(id, channel));
  await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
  await act(() => hook.result.current.check());
  expect(hook.result.current.state).toBe("ready");
  fake.h.check.mockClear();
  return hook;
}

/** Deferred promise for a check the test resolves. */
function pendingCheck() {
  let resolve!: (r: CheckResult) => void;
  let reject!: (e: unknown) => void;
  const p = new Promise<CheckResult>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  fake.h.check.mockImplementationOnce(() => p);
  return { resolve: (r: CheckResult) => act(async () => resolve(r)), reject: (e: unknown) => act(async () => reject(e)) };
}

const focus = () => act(() => void window.dispatchEvent(new Event("focus")));

beforeEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockResolvedValue({ pid: 1 });
});

describe("Play re-checks first", () => {
  it("up to date: re-checks with a 3 s bound, then launches, no update", async () => {
    const { result } = await readyGame();
    await act(() => result.current.play());
    expect(fake.h.check).toHaveBeenCalledWith({ timeoutMs: 3000 });
    expect(fake.h.update).not.toHaveBeenCalled();
    expect(played()).toHaveLength(1);
  });

  it("update available: updates (UPDATING… with progress), then launches", async () => {
    const id = nextId();
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    let ctl!: GameController;
    function View() {
      ctl = useGame(id);
      return <PlayButton game={ctl} />;
    }
    render(<View />);
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    await act(() => ctl.check());
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    const states: string[] = [];
    act(() => screen.getByRole("button", { name: "PLAY" }).click());
    await waitFor(() => expect(fake.h.update).toHaveBeenCalled());
    states.push(ctl.state);
    fake.event({ event: "checking" });
    states.push(ctl.state);
    fake.event({ event: "planned", data: { downloadFiles: 1, downloadBytes: 1000, delete: 0 } });
    fake.event({ event: "progress", data: { doneBytes: 400, totalBytes: 1000 } });
    expect(ctl.state).toBe("updating");
    expect(ctl.progress).toMatchObject({ done: 400, total: 1000 });
    expect(screen.getByRole("button", { name: "UPDATING…" })).toBeDisabled();
    expect(played()).toHaveLength(0);
    await fake.finish({ status: "updated", releaseId: "r2", version: "2" });
    await waitFor(() => expect(played()).toHaveLength(1));
    expect(states).not.toContain("checking");
    expect(ctl.version).toBe("2");
    expect(ctl.available).toBeUndefined();
  });

  it.each([
    ["rejects", () => fake.h.check.mockRejectedValueOnce(new LudixError("Network", "offline"))],
    ["times out", () => fake.h.check.mockRejectedValueOnce(new LudixError("Network", "check timed out"))],
    ["is stale", () => fake.h.check.mockResolvedValueOnce({ status: "stale", seen: 5, last: 4 } as CheckResult)],
  ])("check %s: launches the installed version, no error", async (_, arrange) => {
    const { result } = await readyGame();
    arrange();
    const seen: string[] = [];
    await act(() => result.current.play());
    seen.push(result.current.state);
    expect(played()).toHaveLength(1);
    expect(fake.h.update).not.toHaveBeenCalled();
    expect(seen).not.toContain("error");
    expect(result.current.error).toBeUndefined();
  });

  it("does not show `checking` while the re-check runs", async () => {
    const { result } = await readyGame();
    const c = pendingCheck();
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    // The plugin's own state events for the check.
    fake.state("checking");
    expect(result.current.state).toBe("ready");
    await c.resolve(UP_TO_DATE);
    fake.state("idle");
    await act(() => done);
    expect(result.current.state).toBe("ready");
    expect(played()).toHaveLength(1);
  });

  it("the update fails: no launch, error state", async () => {
    const { result } = await readyGame();
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    await waitFor(() => expect(fake.h.update).toHaveBeenCalled());
    await fake.fail(new LudixError("Network", "dropped"));
    await act(() => done);
    expect(result.current.state).toBe("error");
    expect(result.current.error?.kind).toBe("Network");
    expect(played()).toHaveLength(0);
  });

  it("the update ends stale: no launch, error state; cancelled: idle, no launch", async () => {
    const { result } = await readyGame();
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    await waitFor(() => expect(fake.h.update).toHaveBeenCalled());
    await fake.finish({ status: "stale", seen: 5, last: 4 });
    await act(() => done);
    expect(result.current.state).toBe("error");
    expect(played()).toHaveLength(0);

    const again = await readyGame();
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    act(() => {
      done = again.result.current.play();
    });
    await waitFor(() => expect(fake.h.update).toHaveBeenCalled());
    await fake.fail(new LudixError("Cancelled", "cancelled"));
    await act(() => done);
    expect(again.result.current.state).toBe("idle");
    expect(played()).toHaveLength(0);
  });
});

describe("background checks", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "performance"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("focus checks in ready (10 s bound); again only after 2 minutes", async () => {
    await readyGame();
    await focus();
    await waitFor(() => expect(fake.h.check).toHaveBeenCalledOnce());
    expect(fake.h.check).toHaveBeenCalledWith({ timeoutMs: 10_000 });
    await focus();
    act(() => vi.advanceTimersByTime(119_000));
    await focus();
    await act(async () => {});
    expect(fake.h.check).toHaveBeenCalledOnce();
    act(() => vi.advanceTimersByTime(2_000));
    await focus();
    await waitFor(() => expect(fake.h.check).toHaveBeenCalledTimes(2));
  });

  it("a page made visible again checks", async () => {
    await readyGame();
    await act(() => void document.dispatchEvent(new Event("visibilitychange")));
    await waitFor(() => expect(fake.h.check).toHaveBeenCalledOnce());
  });

  it("the 15-minute interval checks", async () => {
    await readyGame();
    act(() => vi.advanceTimersByTime(14 * 60_000));
    expect(fake.h.check).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(60_000));
    await waitFor(() => expect(fake.h.check).toHaveBeenCalledOnce());
  });

  it("the throttle is shared by hooks of the same game and channel", async () => {
    const id = nextId();
    await readyGame(id);
    const first = fake;
    await readyGame(id);
    await focus();
    await act(async () => {});
    expect(first.h.check.mock.calls.length + fake.h.check.mock.calls.length).toBe(1);
  });

  it("no check while idle, error, updating or running", async () => {
    const id = nextId();
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { result } = renderHook(() => useGame(id));
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    // idle
    await focus();
    // updating
    act(() => void result.current.update());
    fake.event({ event: "planned", data: { downloadFiles: 1, downloadBytes: 1000, delete: 0 } });
    expect(result.current.state).toBe("updating");
    await focus();
    // error
    await fake.fail(new LudixError("Network", "dropped"));
    expect(result.current.state).toBe("error");
    await focus();
    // running
    fake.state("running");
    await focus();
    act(() => vi.advanceTimersByTime(15 * 60_000));
    await act(async () => {});
    expect(fake.h.check).not.toHaveBeenCalled();
  });

  it("a found update: available and idle (UPDATE)", async () => {
    const { result } = await readyGame();
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    await focus();
    await waitFor(() => expect(result.current.available).toBe("2"));
    expect(result.current.state).toBe("idle");
  });

  it("a failed check stays ready silently; the plugin's checking/idle events don't move the state", async () => {
    const { result } = await readyGame();
    const c = pendingCheck();
    await focus();
    await waitFor(() => expect(fake.h.check).toHaveBeenCalledOnce());
    fake.state("checking");
    expect(result.current.state).toBe("ready");
    await c.reject(new LudixError("Network", "offline"));
    fake.state("idle");
    expect(result.current.state).toBe("ready");
    expect(result.current.error).toBeUndefined();
  });

  it("the plugin's `checking` event after the check settled does not move a ready hook", async () => {
    const { result } = await readyGame();
    fake.h.check.mockRejectedValueOnce(new LudixError("Network", "offline"));
    await focus();
    await act(async () => {});
    expect(fake.h.check).toHaveBeenCalledOnce();
    // The plugin sends its events from its own thread: here they arrive after the reply.
    fake.state("checking");
    fake.state("idle");
    expect(result.current.state).toBe("ready");
    expect(result.current.available).toBeUndefined();
  });

  it("Play during an in-flight background check uses its answer: no second check", async () => {
    const { result } = await readyGame();
    const c = pendingCheck();
    await focus();
    await waitFor(() => expect(fake.h.check).toHaveBeenCalledOnce());
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    await act(async () => {});
    expect(played()).toHaveLength(0);
    await c.resolve(UP_TO_DATE);
    await act(() => done);
    expect(fake.h.check).toHaveBeenCalledOnce();
    expect(played()).toHaveLength(1);
    expect(result.current.error).toBeUndefined();
  });

  it("Play reuses an in-flight background check that finds an update: updates, then launches", async () => {
    const { result } = await readyGame();
    const c = pendingCheck();
    await focus();
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    await c.resolve(AVAILABLE);
    await waitFor(() => expect(fake.h.update).toHaveBeenCalled());
    expect(fake.h.check).toHaveBeenCalledOnce();
    expect(result.current.state).not.toBe("idle");
    await fake.finish({ status: "updated", releaseId: "r2", version: "2" });
    await act(() => done);
    expect(played()).toHaveLength(1);
  });

  it("stops on unmount and on a channel change", async () => {
    const id = nextId();
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { result, rerender, unmount } = renderHook(({ ch }: { ch?: string }) => useGame(id, ch), {
      initialProps: {},
    });
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    await act(() => result.current.check());
    const main = fake;
    main.h.check.mockClear();
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    rerender({ ch: "beta" });
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    // Beta is ready too, so a listener or timer left from main would have something to check.
    await act(() => result.current.check());
    expect(result.current.state).toBe("ready");
    fake.h.check.mockClear();
    await focus();
    await act(async () => {});
    expect(fake.h.check).toHaveBeenCalledOnce();
    act(() => vi.advanceTimersByTime(15 * 60_000));
    await act(async () => {});
    expect(fake.h.check).toHaveBeenCalledTimes(2);
    // Only beta's listener and interval are left.
    expect(main.h.check).not.toHaveBeenCalled();
    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("Play's 3 s budget", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("a slow background check: Play launches by 3 s; its late answer shows once the game exits", async () => {
    const { result } = await readyGame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "performance"] });
    const c = pendingCheck();
    await focus();
    expect(fake.h.check).toHaveBeenCalledOnce();
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    // The plugin's own 3 s limit decides; the page gives it a 250 ms grace.
    await act(() => vi.advanceTimersByTimeAsync(3_200));
    expect(played()).toHaveLength(0);
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(played()).toHaveLength(1);
    await act(() => done);
    // No second check, no error.
    expect(fake.h.check).toHaveBeenCalledOnce();
    expect(result.current.error).toBeUndefined();
    fake.state("running");
    // The background check answers late, while the game runs: noted, the state stays.
    await c.resolve(AVAILABLE);
    expect(result.current.state).toBe("running");
    expect(result.current.available).toBe("2");
    // The game exits: UPDATE.
    fake.state("idle");
    expect(result.current.state).toBe("idle");
  });

  it("a background check failing within the budget launches at once, no error", async () => {
    const { result } = await readyGame();
    const c = pendingCheck();
    await focus();
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    await c.reject(new LudixError("Network", "offline"));
    await act(() => done);
    expect(fake.h.check).toHaveBeenCalledOnce();
    expect(played()).toHaveLength(1);
    expect(result.current.error).toBeUndefined();
  });
});

describe("PlayButton's install confirmation", () => {
  function mount(id: string) {
    let ctl!: GameController;
    const onInstall = vi.fn();
    function View() {
      ctl = useGame(id, "beta");
      return <PlayButton game={ctl} onInstall={onInstall} />;
    }
    render(<View />);
    return { onInstall, ctl: () => ctl };
  }

  it("nothing installed: a check finds the release, the button still asks first (onInstall)", async () => {
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { onInstall, ctl } = mount(nextId());
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    // The core's check on an empty folder: everything is to download.
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    await act(() => ctl().check());
    expect(ctl().available).toBe("2");
    expect(ctl().installed).toBeFalsy();
    await act(async () => screen.getByRole("button", { name: "UPDATE" }).click());
    expect(onInstall).toHaveBeenCalledOnce();
    expect(fake.h.update).not.toHaveBeenCalled();
  });

  it("installed: a background check finds a newer release, the button updates", async () => {
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { onInstall, ctl } = mount(nextId());
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    await act(() => ctl().check());
    expect(ctl().installed).toBe(true);
    fake.h.check.mockResolvedValueOnce(AVAILABLE);
    await focus();
    await waitFor(() => expect(ctl().available).toBe("2"));
    act(() => screen.getByRole("button", { name: "UPDATE" }).click());
    await waitFor(() => expect(fake.h.update).toHaveBeenCalledOnce());
    expect(onInstall).not.toHaveBeenCalled();
  });
});

describe("a channel change during Play", () => {
  it("leaves the new channel's state alone and does not launch the old one", async () => {
    const id = nextId();
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { result, rerender } = renderHook(({ ch }: { ch?: string }) => useGame(id, ch), { initialProps: {} });
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    await act(() => result.current.check());
    const main = fake;
    const c = pendingCheck();
    let done!: Promise<void>;
    act(() => {
      done = result.current.play();
    });
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    rerender({ ch: "beta" });
    expect(result.current.state).toBe("idle");
    await c.resolve(AVAILABLE);
    await act(() => done);
    expect(main.h.update).not.toHaveBeenCalled();
    expect(played()).toHaveLength(0);
    expect(result.current.state).toBe("idle");
    expect(result.current.error).toBeUndefined();
  });
});

describe("Play on a private channel", () => {
  it("re-checks that channel's copy", async () => {
    vi.mocked(game).mockImplementation(
      (await vi.importActual<typeof import("@ludix/sdk")>("@ludix/sdk")).game as never,
    );
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "plugin:ludix|check") return UP_TO_DATE;
      if (cmd === "plugin:ludix|status") return "idle";
      return { pid: 1 };
    });
    const { result } = renderHook(() => useGame("main", "beta"));
    await act(() => result.current.play());
    expect(invoke).toHaveBeenCalledWith("plugin:ludix|check", { gameId: "main", channel: "beta", timeoutMs: 3000 });
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|play", { gameId: "main", channel: "beta" });
  });
});
