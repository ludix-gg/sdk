import { afterEach, describe, expect, it } from "vitest";
import { clearMocks } from "@tauri-apps/api/mocks";
import { launcher, LudixError } from "../src/index";
import { mockPlugin } from "./helpers";

afterEach(() => clearMocks());

describe("launcher", () => {
  it("check returns the update info", async () => {
    const { calls } = mockPlugin(() => ({ available: true, version: "1.4.0", notes: "n" }));
    expect(await launcher.check()).toEqual({ available: true, version: "1.4.0", notes: "n" });
    expect(calls[0]?.cmd).toBe("plugin:ludix|launcher_check");
  });

  it("check with nothing available", async () => {
    mockPlugin(() => ({ available: false }));
    expect(await launcher.check()).toEqual({ available: false });
  });

  it("install forwards progress and resolves true", async () => {
    const { calls } = mockPlugin((_c, _a, send) => {
      send({ downloaded: 10, total: 100 });
      send({ downloaded: 100 });
      return { installed: true };
    });
    const seen: unknown[] = [];
    await expect(launcher.install((p) => seen.push(p))).resolves.toBe(true);
    expect(seen).toEqual([{ downloaded: 10, total: 100 }, { downloaded: 100 }]);
    expect(calls[0]?.cmd).toBe("plugin:ludix|launcher_install");
  });

  it("install without a callback resolves false when no update", async () => {
    mockPlugin(() => ({ installed: false }));
    await expect(launcher.install()).resolves.toBe(false);
  });

  it("errors become LudixError", async () => {
    mockPlugin(() => Promise.reject({ kind: "BadSignature", message: "sig" }));
    const e1 = await launcher.check().catch((e) => e);
    const e2 = await launcher.install().catch((e) => e);
    expect(e1).toBeInstanceOf(LudixError);
    expect(e1.kind).toBe("BadSignature");
    expect(e2.kind).toBe("BadSignature");
  });
});
