import { afterEach, describe, expect, it, vi } from "vitest";
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { game, games, LudixError, type SyncEvent } from "../src/index";
import { mockPlugin } from "./helpers";

afterEach(() => clearMocks());

describe("games", () => {
  it("lists configured games", async () => {
    const info = [{ id: "main", project: "p", channel: "stable", installDir: "/g", launchable: true, allowExtraArgs: false }];
    const { calls } = mockPlugin(() => info);
    expect(await games()).toEqual(info);
    expect(calls[0]).toMatchObject({ cmd: "plugin:ludix|games" });
  });
});

describe("game commands", () => {
  it("status", async () => {
    const { calls } = mockPlugin(() => "updating");
    expect(await game("main").status()).toBe("updating");
    expect(calls[0]).toEqual({ cmd: "plugin:ludix|status", args: { gameId: "main" } });
  });

  it("check", async () => {
    const r = { status: "updateAvailable", version: "1.2.0", downloadFiles: 3, downloadBytes: 10, delete: 1 };
    const { calls } = mockPlugin(() => r);
    expect(await game("main").check()).toEqual(r);
    expect(calls[0]).toEqual({ cmd: "plugin:ludix|check", args: { gameId: "main" } });
  });

  it("check with timeoutMs sends it", async () => {
    const { calls } = mockPlugin(() => ({ status: "upToDate" }));
    await game("main", "beta").check({ timeoutMs: 3000 });
    expect(calls[0]).toEqual({ cmd: "plugin:ludix|check", args: { gameId: "main", channel: "beta", timeoutMs: 3000 } });
  });

  it("check with empty options sends the same as check()", async () => {
    const { calls } = mockPlugin(() => ({ status: "upToDate" }));
    await game("main").check({});
    expect(calls[0]).toEqual({ cmd: "plugin:ludix|check", args: { gameId: "main" } });
  });

  it("verify", async () => {
    const r = { status: "verified", releaseId: "r", version: "1", ok: false, missing: ["a"], mismatched: [], extra: [] };
    const { calls } = mockPlugin(() => r);
    expect(await game("main").verify()).toEqual(r);
    expect(calls[0]?.cmd).toBe("plugin:ludix|verify");
  });

  it("cancel", async () => {
    const { calls } = mockPlugin(() => null);
    await expect(game("main").cancel()).resolves.toBeUndefined();
    expect(calls[0]).toEqual({ cmd: "plugin:ludix|cancel", args: { gameId: "main" } });
  });

  it("launch passes extraArgs and drops the pid", async () => {
    const { calls } = mockPlugin(() => ({ pid: 42 }));
    await expect(game("main").launch(["--fast"])).resolves.toBeUndefined();
    expect(calls[0]).toEqual({ cmd: "plugin:ludix|launch", args: { gameId: "main", extraArgs: ["--fast"] } });
  });

  it("launch without args omits extraArgs", async () => {
    const { calls } = mockPlugin(() => ({ pid: 1 }));
    await game("main").launch();
    expect(calls[0]?.args).toEqual({ gameId: "main" });
  });
});

describe.each(["update", "repair"] as const)("%s", (name) => {
  it("streams channel events in order and returns the outcome", async () => {
    const outcome = { status: "updated", releaseId: "r", version: "2" };
    const { calls } = mockPlugin((_cmd, _args, send) => {
      send({ event: "checking" });
      send({ event: "planned", data: { downloadFiles: 1, downloadBytes: 5, delete: 0 } });
      send({ event: "progress", data: { doneBytes: 5, totalBytes: 5 } });
      send({ event: "done", data: { outcome } });
      return outcome;
    });
    const seen: SyncEvent[] = [];
    const r = await game("main")[name]((e) => seen.push(e));
    expect(r).toEqual(outcome);
    expect(seen.map((e) => e.event)).toEqual(["checking", "planned", "progress", "done"]);
    expect(calls[0]?.cmd).toBe(`plugin:ludix|${name}`);
    expect(calls[0]?.args.gameId).toBe("main");
  });

  it("works without a callback", async () => {
    mockPlugin((_c, _a, send) => {
      send({ event: "checking" });
      return { status: "upToDate" };
    });
    expect(await game("main")[name]()).toEqual({ status: "upToDate" });
  });

  it("rejects with LudixError carrying the kind and message", async () => {
    mockPlugin(() => Promise.reject({ kind: "Busy", message: "already updating" }));
    const err = await game("main")[name]().catch((e) => e);
    expect(err).toBeInstanceOf(LudixError);
    expect(err).toBeInstanceOf(Error);
    expect(err.kind).toBe("Busy");
    expect(err.message).toBe("already updating");
  });
});

describe("error mapping", () => {
  const kinds = ["NotConfigured", "GameRunning", "Busy", "Cancelled", "Network", "BadSignature", "Damaged", "FileLocked", "DiskFull", "Io", "Invalid", "AccessEnded", "Unavailable"];
  it.each(kinds)("maps %s", async (kind) => {
    mockPlugin(() => Promise.reject({ kind, message: "m" }));
    const err = await game("x").check().catch((e) => e);
    expect(err).toBeInstanceOf(LudixError);
    expect(err.kind).toBe(kind);
    expect(err.rawKind).toBe(kind);
  });

  it("keeps the original rejection as cause", async () => {
    const raw = { kind: "Io", message: "m" };
    mockPlugin(() => Promise.reject(raw));
    const err = await game("x").status().catch((e) => e);
    expect(err.cause).toBe(raw);
  });

  it("turns unknown shapes into Invalid keeping the message", async () => {
    mockPlugin(() => Promise.reject("command check not allowed"));
    const err = await game("x").check().catch((e) => e);
    expect(err).toBeInstanceOf(LudixError);
    expect(err.kind).toBe("Invalid");
    expect(err.message).toBe("command check not allowed");
    expect(err.cause).toBe("command check not allowed");
  });

  it("turns an unknown kind string into Invalid", async () => {
    mockPlugin(() => Promise.reject({ kind: "Weird", message: "boom" }));
    const err = await game("x").check().catch((e) => e);
    expect(err.kind).toBe("Invalid");
    expect(err.message).toBe("boom");
    expect(err.rawKind).toBe("Weird");
  });

  it("wraps Error instances", async () => {
    const raw = new Error("bad");
    mockPlugin(() => Promise.reject(raw));
    const err = await game("x").check().catch((e) => e);
    expect(err.kind).toBe("Invalid");
    expect(err.message).toBe("bad");
    expect(err.cause).toBe(raw);
  });

  it("maps errors from games() too", async () => {
    mockPlugin(() => Promise.reject({ kind: "Network", message: "n" }));
    const err = await games().catch((e) => e);
    expect(err.kind).toBe("Network");
  });
});

describe("listeners", () => {
  it("onState only delivers events for its game id", async () => {
    mockPlugin(() => null);
    const cb = vi.fn();
    await game("a").onState(cb);
    await emit("ludix://game-state", { gameId: "b", state: "updating" });
    await emit("ludix://game-state", { gameId: "a", state: "checking" });
    expect(cb.mock.calls).toEqual([["checking"]]);
  });

  it("onState unlisten stops delivery", async () => {
    mockPlugin(() => null);
    const cb = vi.fn();
    const un = await game("a").onState(cb);
    un();
    await emit("ludix://game-state", { gameId: "a", state: "idle" });
    expect(cb).not.toHaveBeenCalled();
  });

  it("onExit filters by game id and passes the code", async () => {
    mockPlugin(() => null);
    const cb = vi.fn();
    await game("a").onExit(cb);
    await emit("ludix://game-exited", { gameId: "b", code: 1 });
    await emit("ludix://game-exited", { gameId: "a", code: 3 });
    await emit("ludix://game-exited", { gameId: "a", code: null });
    expect(cb.mock.calls).toEqual([[3], [null]]);
  });
});

describe("channels", () => {
  it("passes the channel to every game command and omits it by default", async () => {
    const { calls } = mockPlugin((cmd, _a, send) => {
      if (cmd.endsWith("update") || cmd.endsWith("repair")) send({ event: "checking" });
      return cmd.endsWith("status") ? "idle" : cmd.endsWith("launch") ? { pid: 1 } : { status: "upToDate" };
    });
    const beta = game("main", "beta");
    expect(beta.id).toBe("main");
    expect(beta.channel).toBe("beta");
    expect(game("main").channel).toBeUndefined();
    await beta.status();
    await beta.check();
    await beta.update();
    await beta.verify();
    await beta.repair();
    await beta.cancel();
    await beta.launch(["-x"]);
    await beta.launch();
    for (const c of calls) expect(c.args).toMatchObject({ gameId: "main", channel: "beta" });
    expect(calls.map((c) => c.cmd.replace("plugin:ludix|", ""))).toEqual([
      "status", "check", "update", "verify", "repair", "cancel", "launch", "launch",
    ]);
    expect(calls[6]?.args.extraArgs).toEqual(["-x"]);
    calls.length = 0;
    await game("main").check();
    expect(calls[0]?.args).toEqual({ gameId: "main" });
  });

  it("listeners tell the default channel and another channel apart", async () => {
    mockPlugin(() => null);
    const live = vi.fn();
    const beta = vi.fn();
    await game("a").onState(live);
    await game("a", "beta").onState(beta);
    await emit("ludix://game-state", { gameId: "a", state: "updating" });
    await emit("ludix://game-state", { gameId: "a", channel: "beta", state: "checking" });
    await emit("ludix://game-state", { gameId: "a", channel: "alpha", state: "idle" });
    expect(live.mock.calls).toEqual([["updating"]]);
    expect(beta.mock.calls).toEqual([["checking"]]);

    const liveExit = vi.fn();
    const betaExit = vi.fn();
    await game("a").onExit(liveExit);
    await game("a", "beta").onExit(betaExit);
    await emit("ludix://game-exited", { gameId: "a", channel: "beta", code: 7 });
    await emit("ludix://game-exited", { gameId: "a", code: 0 });
    expect(liveExit.mock.calls).toEqual([[0]]);
    expect(betaExit.mock.calls).toEqual([[7]]);
  });
});
