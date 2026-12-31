import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { game, LudixError, type GameState, type SyncEvent, type SyncOutcome } from "@ludix/sdk";
import { useGame } from "../src/hooks/useGame";
import { gameErrorText } from "../src/i18n/errors";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@ludix/sdk", async (orig) => ({
  ...(await orig<typeof import("@ludix/sdk")>()),
  game: vi.fn(),
}));

/** A fake SDK game handle whose events the test drives. */
function fakeHandle(initial: GameState = "idle") {
  let stateCb: ((s: GameState) => void) | undefined;
  let exitCb: ((code: number | null) => void) | undefined;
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
    status: vi.fn(async () => initial),
    check: vi.fn(async () => ({ status: "upToDate" as const })),
    update: sync,
    repair: sync,
    verify: vi.fn(),
    cancel: vi.fn(async () => {}),
    launch: vi.fn(),
    onState: vi.fn(async (cb: (s: GameState) => void) => {
      stateCb = cb;
      return () => {};
    }),
    onExit: vi.fn(async (cb: (code: number | null) => void) => {
      exitCb = cb;
      return () => {};
    }),
  };
  return {
    h,
    state: (s: GameState) => act(() => stateCb!(s)),
    exit: () => act(() => exitCb!(0)),
    event: (e: SyncEvent) => act(() => syncCb!(e)),
    finish: (o: SyncOutcome) => act(async () => finish(o)),
    fail: (e: unknown) => act(async () => fail(e)),
  };
}

let fake: ReturnType<typeof fakeHandle>;

function setup(initial: GameState = "idle", id?: string) {
  fake = fakeHandle(initial);
  vi.mocked(game).mockReturnValue(fake.h as never);
  return renderHook(() => useGame(id));
}

beforeEach(() => {
  vi.mocked(invoke).mockReset();
});

describe("useGame state mapping", () => {
  it("starts idle, or from the SDK status", async () => {
    const { result } = setup("idle");
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    expect(result.current.state).toBe("idle");
    expect(game).toHaveBeenCalledWith("main");

    const running = setup("running");
    await waitFor(() => expect(running.result.current.state).toBe("running"));
  });

  it("maps update events to checking, updating with progress, then ready", async () => {
    const { result } = setup();
    let done!: Promise<void>;
    act(() => {
      done = result.current.update();
    });
    fake.event({ event: "checking" });
    expect(result.current.state).toBe("checking");
    fake.event({ event: "planned", data: { downloadFiles: 3, downloadBytes: 1000, delete: 0 } });
    expect(result.current.state).toBe("updating");
    fake.event({ event: "progress", data: { doneBytes: 400, totalBytes: 1000 } });
    expect(result.current.progress).toMatchObject({ phase: "downloading", done: 400, total: 1000 });
    await fake.finish({ status: "updated", releaseId: "r1", version: "2026.11.30" });
    await act(() => done);
    expect(result.current.state).toBe("ready");
    expect(result.current.progress).toBeUndefined();
    expect(result.current.version).toBe("2026.11.30");
  });

  it("maps a failed update to error with the LudixError", async () => {
    const { result } = setup();
    act(() => {
      void result.current.update();
    });
    await fake.fail(new LudixError("Network", "offline"));
    expect(result.current.state).toBe("error");
    expect(result.current.error?.kind).toBe("Network");
  });

  it("maps a stale manifest to error", async () => {
    const { result } = setup();
    act(() => {
      void result.current.update();
    });
    await fake.finish({ status: "stale", seen: 5, last: 4 });
    expect(result.current.state).toBe("error");
  });

  const noBuild = { status: "noBuild", reason: "notOffered", system: "linux", installed: false } as const;

  it("no build for this computer: says so, without a failed update, and Play starts nothing", async () => {
    const { result } = setup();
    act(() => {
      void result.current.update();
    });
    await fake.finish(noBuild);
    expect(result.current.state).toBe("error");
    expect(gameErrorText(result.current.error!)).toBe("This game isn't available for Linux.");

    fake.h.check.mockResolvedValueOnce({ ...noBuild, system: "macos", reason: "needsRosetta" } as never);
    await act(() => result.current.play());
    expect(invoke).not.toHaveBeenCalled();
    expect(gameErrorText(result.current.error!)).toBe("This game needs Rosetta, which isn't on this Mac.");
    expect(gameErrorText(new LudixError("Network", "offline"))).toBe("Update failed: offline");
  });

  it("no build for this computer: a copy from before still plays", async () => {
    const { result } = setup();
    fake.h.check.mockResolvedValue({ ...noBuild, installed: true } as never);
    await act(() => result.current.check());
    expect(result.current.state).toBe("ready");
    await act(() => result.current.play());
    expect(vi.mocked(invoke).mock.calls[0]![0]).toBe("plugin:ludix-launcher|play");
    expect(result.current.error).toBeUndefined();
  });

  it("check: up to date is ready; an available update stays idle with its version", async () => {
    const { result } = setup();
    await act(() => result.current.check());
    expect(result.current.state).toBe("ready");

    fake.h.check.mockResolvedValueOnce({
      status: "updateAvailable",
      version: "2",
      downloadFiles: 1,
      downloadBytes: 10,
      delete: 0,
    } as never);
    await act(() => result.current.check());
    expect(result.current.state).toBe("idle");
    expect(result.current.available).toBe("2");
  });

  it("maps SDK state events: running, then ready after exit", async () => {
    const { result } = setup();
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    fake.state("running");
    expect(result.current.state).toBe("running");
    fake.state("idle");
    fake.exit();
    expect(result.current.state).toBe("ready");
  });

  it("play goes through the core's play with the game id and no arguments", async () => {
    vi.mocked(invoke).mockResolvedValue({ pid: 42 });
    const { result } = setup();
    await waitFor(() => expect(fake.h.status).toHaveBeenCalled());
    fake.h.status.mockResolvedValue("running");
    await act(() => result.current.play());
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|play", { gameId: "main" });
    expect(fake.h.launch).not.toHaveBeenCalled();
    expect(result.current.state).toBe("running");
  });

  it("play launches this hook's game, not the first one", async () => {
    vi.mocked(invoke).mockResolvedValue({ pid: 43 });
    const { result } = setup("idle", "beta");
    await waitFor(() => expect(fake.h.status).toHaveBeenCalled());
    await act(() => result.current.play());
    expect(game).toHaveBeenCalledWith("beta");
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|play", { gameId: "beta" });
  });

  it("play: exit events arriving before play resolves leave the game ready, not RUNNING", async () => {
    const { result } = setup();
    await waitFor(() => expect(fake.h.onExit).toHaveBeenCalled());
    let resolvePlay!: (v: unknown) => void;
    vi.mocked(invoke).mockImplementation(() => new Promise((r) => (resolvePlay = r)));
    let played!: Promise<void>;
    act(() => {
      played = result.current.play();
    });
    // Play re-checks first; the core's play is asked once that is done.
    await waitFor(() => expect(resolvePlay).toBeDefined());
    // The game starts and exits before the core's play() answer reaches the page.
    fake.state("running");
    expect(result.current.state).toBe("running");
    fake.state("idle");
    fake.exit();
    await act(async () => {
      resolvePlay({ pid: 42 });
      await played;
    });
    expect(result.current.state).not.toBe("running");
    expect(result.current.state).toBe("ready");
  });

  it("mount: a late status() answer does not override newer events", async () => {
    let answer!: (s: GameState) => void;
    fake = fakeHandle();
    fake.h.status.mockImplementation(() => new Promise((r) => (answer = r)));
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { result } = renderHook(() => useGame());
    await waitFor(() => expect(fake.h.onExit).toHaveBeenCalled());
    fake.state("running");
    fake.state("idle");
    fake.exit();
    await act(async () => answer("running"));
    expect(result.current.state).not.toBe("running");
  });

  it("a failed play is an error", async () => {
    vi.mocked(invoke).mockRejectedValue({ kind: "Io", message: "exe missing" });
    const { result } = setup();
    await act(() => result.current.play());
    expect(result.current.state).toBe("error");
    expect(result.current.error).toBeInstanceOf(LudixError);
    expect(result.current.error?.message).toBe("exe missing");
  });
});

describe("useGame on a channel", () => {
  it("acts on the channel's copy: its SDK handle and the core's play", async () => {
    vi.mocked(invoke).mockResolvedValue({ pid: 44 });
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { result } = renderHook(() => useGame("main", "beta"));
    await waitFor(() => expect(fake.h.status).toHaveBeenCalled());
    expect(game).toHaveBeenLastCalledWith("main", "beta");
    await act(() => result.current.play());
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|play", { gameId: "main", channel: "beta" });
  });

  it("switching channel starts over: what was known about the other channel is dropped", async () => {
    fake = fakeHandle();
    vi.mocked(game).mockReturnValue(fake.h as never);
    const { result, rerender } = renderHook(({ ch }: { ch?: string }) => useGame("main", ch), { initialProps: {} });
    await waitFor(() => expect(fake.h.onState).toHaveBeenCalled());
    await act(() => result.current.check());
    expect(result.current.state).toBe("ready");
    const beta = fakeHandle();
    vi.mocked(game).mockReturnValue(beta.h as never);
    rerender({ ch: "beta" });
    expect(result.current.state).toBe("idle");
    await waitFor(() => expect(beta.h.status).toHaveBeenCalled());
  });
});
