import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PublicConfig } from "../src/core";
import { core } from "../src/core";
import { installBrowserMock, uninstallBrowserMock } from "../src/mock/browser";
import { BLOCKS } from "../src/blocks";
import { installPreviewEditor, type EditorTemplate } from "../src/mock/editor";
import { PREVIEW_WINDOWS } from "../src/mock/embed";

// The messages of the block editor: changes without a remount, where every block is, sample content.

const BASE: PublicConfig = { template: { id: "blocks", version: "1.0.0" }, values: {}, launchOptions: [], games: [{ id: "main" }], launcherVersion: "1.4.0", cdn: "https://cdn.example.com" };
const TEMPLATE: EditorTemplate = {
  id: "blocks",
  version: "1.0.0",
  options: [
    { key: "serverName", type: "text", label: "Name", required: true },
    { key: "accent", type: "color", label: "Accent", default: "#f2a91c" },
    { key: "page", type: "blocks", label: "Page" },
    { key: "windowSize", type: "select", label: "Window", choices: [{ id: "standard", label: "S" }, { id: "compact", label: "C" }], default: "standard" },
  ],
} as unknown as EditorTemplate;
const page = (more: object = {}) => ({ start: "scratch", blocks: { play: { type: "play" }, ...more }, sizes: { large: { page: { children: [{ id: "play" }] } }, compact: { page: { children: [{ id: "play" }] } } } });

let posted: { type: string; [k: string]: unknown }[];
let mount: ReturnType<typeof vi.fn<() => void>>;
let update: ReturnType<typeof vi.fn<() => void>>;
let config: Record<string, unknown>;
let stop: (() => void) | undefined;
let asked: number[];
const send = (data: unknown) => window.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: window }));
/** Waits longer than `vi.waitFor` does by itself (1 s): a busy CI machine needs more to measure the page twice. */
const until = (check: () => void) => vi.waitFor(check, { timeout: 10_000 });
/** Asks where the blocks are. The answer takes up to 2 s; `afterEach` waits for it, so it can't reach the next test. */
const measure = (id: number) => {
  asked.push(id);
  send({ type: "ludix-preview-measure", id });
};
const ofType = (type: string) => posted.filter((m) => m.type === type);
const values = (more: object = {}, extra: object = {}) => send({ type: "ludix-preview-values", values: { serverName: "Nova", page: page(), ...more }, ...extra });
const rect = (e: Element, x: number, y: number, width: number, height: number) =>
  vi.spyOn(e, "getBoundingClientRect").mockReturnValue({ x, y, width, height, left: x, top: y, right: x + width, bottom: y + height } as DOMRect);

beforeEach(() => {
  posted = [];
  asked = [];
  vi.spyOn(window, "postMessage").mockImplementation((m: unknown) => void posted.push(m as never));
  mount = vi.fn<() => void>();
  update = vi.fn<() => void>();
  config = {};
  installBrowserMock({ config: BASE });
  stop = installPreviewEditor({
    template: TEMPLATE,
    config,
    pageConfig: (v) => ({ serverName: v.serverName, accent: v.accent, page: v.page, windowSize: v.windowSize }),
    publicConfig: () => BASE,
    mount,
    live: { keys: ["page", "accent"], update },
    parent: window,
  });
});
afterEach(async () => {
  try {
    await until(() => expect(ofType("ludix-preview-layout").map((m) => m.id)).toEqual(expect.arrayContaining(asked)));
  } finally {
    stop?.();
    uninstallBrowserMock();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  }
}, 15_000);

describe("changes without a remount", () => {
  it("says it is a page of blocks", () => expect(ofType("ludix-preview-ready")[0]).toMatchObject({ blocks: true }));

  it("applies a changed page or accent in place, and starts again for anything else", () => {
    values();
    expect([mount.mock.calls.length, update.mock.calls.length]).toEqual([1, 0]);
    values({ accent: "#ff0000", page: page({ t: { type: "text" } }) });
    expect(config.accent).toBe("#ff0000");
    expect([mount.mock.calls.length, update.mock.calls.length]).toEqual([1, 1]);
    values({ accent: "#ff0000", page: page(), serverName: "Other" });
    expect(mount).toHaveBeenCalledTimes(2);
    values({ accent: "#ff0000", page: page(), serverName: "Other" }, { language: "he" });
    expect(mount).toHaveBeenCalledTimes(3);
    expect(ofType("ludix-preview-applied")).toHaveLength(4);
  });

  it("starts again after new content, even when the next values are the same", () => {
    values();
    send({ type: "ludix-preview-content" });
    expect(mount).toHaveBeenCalledTimes(2);
    values();
    expect(mount).toHaveBeenCalledTimes(2);
    expect(update).toHaveBeenCalledTimes(1);
  });
});

describe("the owner's window size", { timeout: 60_000 }, () => {
  const sized = (window: object | undefined, windowSize = "standard") => {
    const p = page() as { sizes: Record<string, object> };
    p.sizes.large = { ...p.sizes.large, ...(window ? { window } : {}) };
    values({ page: p, windowSize });
  };
  const windows = () => ofType("ludix-preview-ready").map((m) => m.window);

  it("is the preview's, live, with the usual size for what isn't set", async () => {
    document.body.innerHTML = `<button data-state="play">PLAY</button>`;
    mount.mockImplementation(() => void (document.body.innerHTML = `<button data-state="play">PLAY</button>`));
    posted = [];
    sized({ width: 1200 });
    await until(() => expect(windows()).toEqual([{ width: 1200, height: 688 }]));
    sized({ width: 1200, height: 700 });
    await until(() => expect(windows()).toHaveLength(2));
    expect(windows()[1]).toEqual({ width: 1200, height: 700 });
    sized({ width: 1200, height: 700 });
    measure(1);
    await until(() => expect(ofType("ludix-preview-layout")[0]).toMatchObject({ window: { width: 1200, height: 700 } }));
    expect(windows()).toHaveLength(2);
    sized({ width: 1200, height: 700 }, "compact");
    await until(() => expect(windows()[2]).toEqual({ width: 960, height: 550 }));
    sized(undefined);
    await until(() => expect(windows()[3]).toEqual({ width: 1100, height: 688 }));
  });

  it("each size's limits hold its usual window", () => {
    for (const [id, size] of Object.entries(BLOCKS.windowSizes)) {
      expect(BLOCKS.windowDefaults[id], id).toEqual(PREVIEW_WINDOWS[id as keyof typeof PREVIEW_WINDOWS]);
      const { width, height } = BLOCKS.windows[size]!;
      expect(BLOCKS.windowDefaults[id]!.width).toBeGreaterThanOrEqual(width!.min!);
      expect(BLOCKS.windowDefaults[id]!.width).toBeLessThanOrEqual(width!.max!);
      expect(BLOCKS.windowDefaults[id]!.height).toBeGreaterThanOrEqual(height!.min!);
      expect(BLOCKS.windowDefaults[id]!.height).toBeLessThanOrEqual(height!.max!);
    }
  });
});

describe("where the blocks are", { timeout: 60_000 }, () => {
  const draw = () => {
    document.body.innerHTML = `
      <header><div data-area="titleBar"></div><div data-window-buttons><button aria-label="Close"></button></div></header>
      <div data-area="page">
        <div data-block="c" data-type="container"><div data-block="play" data-type="play"><button>PLAY</button></div><div data-block="n" data-type="news"></div></div>
        <div data-block="gone" data-type="status"><span>Online</span></div>
        <div data-block="t" data-type="text"><p style="overflow: hidden">A long text</p></div>
      </div>`;
    const at = (id: string) => document.querySelector(`[data-block="${id}"]`)!;
    rect(at("c"), 10, 40, 300, 200);
    rect(at("play"), 20, 60, 240, 64);
    rect(at("n"), 0, 0, 0, 0);
    rect(at("gone"), 0, 0, 0, 0);
    rect(at("t"), 400, 60.4, 100, 20);
    rect(document.querySelector("[data-area=page]")!, 0, 36, 1100, 652);
    rect(document.querySelector("[data-window-buttons]")!, 1060, 0, 40, 36);
    const p = document.querySelector("p")!;
    Object.defineProperties(p, { scrollHeight: { value: 60 }, clientHeight: { value: 20 } });
    return at;
  };

  it("answers a measure once, with every placed block, its place and what is wrong with it", async () => {
    values();
    draw();
    measure(7);
    await until(() => expect(ofType("ludix-preview-layout")).toHaveLength(1));
    const m = ofType("ludix-preview-layout")[0]! as unknown as { id: number; blocks: { id: string }[] };
    expect(m).toMatchObject({ id: 7, window: { width: 1100, height: 688 }, buttons: { x: 1060, y: 0, width: 40, height: 36 }, areas: { page: { x: 0, y: 36, width: 1100, height: 652 } } });
    expect(m.blocks).toEqual([
      { id: "c", x: 10, y: 40, width: 300, height: 200, shown: true, empty: false, cut: false },
      { id: "play", x: 20, y: 60, width: 240, height: 64, shown: true, empty: false, cut: false },
      { id: "n", x: 0, y: 0, width: 0, height: 0, shown: false, empty: true, cut: false },
      { id: "gone", x: 0, y: 0, width: 0, height: 0, shown: false, empty: false, cut: false },
      { id: "t", x: 400, y: 60.4, width: 100, height: 20, shown: true, empty: false, cut: true },
    ]);
  });

  it("while editing it tells of every change, and only of changes", async () => {
    values();
    const at = draw();
    send({ type: "ludix-preview-edit", on: true });
    expect(document.documentElement).toHaveAttribute("data-editing");
    await until(() => expect(ofType("ludix-preview-layout")).toHaveLength(1));
    at("t").setAttribute("style", "color: red");
    await new Promise((r) => setTimeout(r, 60));
    expect(ofType("ludix-preview-layout")).toHaveLength(1);
    rect(at("t"), 400, 90, 100, 20);
    at("t").setAttribute("style", "color: blue");
    await until(() => expect(ofType("ludix-preview-layout")).toHaveLength(2));
    send({ type: "ludix-preview-edit", on: false });
    expect(document.documentElement).not.toHaveAttribute("data-editing");
    rect(at("t"), 400, 190, 100, 20);
    at("t").setAttribute("style", "color: green");
    await new Promise((r) => setTimeout(r, 60));
    expect(ofType("ludix-preview-layout")).toHaveLength(2);
  });
});

describe("content that comes and goes", () => {
  it("shows samples, nothing, or the customer's own", async () => {
    send({ type: "ludix-preview-content", news: { posts: [{ id: "1", title: "Mine", date: "d" }] } });
    values();
    await expect(core.welcome()).rejects.toMatchObject({ kind: "NotConfigured" });
    send({ type: "ludix-preview-show", show: { news: true, welcome: true, channels: true } });
    expect((await core.news()).posts.map((p) => p.title)).toEqual(["Mine"]);
    expect((await core.welcome()).markdown).not.toBe("");
    expect(await core.accessStatus()).toMatchObject([{ channels: [{ name: "live" }, { name: "beta" }] }]);
    send({ type: "ludix-preview-show", show: { news: false } });
    await expect(core.news()).rejects.toMatchObject({ kind: "NotConfigured" });
    expect(await core.accessStatus()).toBeNull();
    send({ type: "ludix-preview-show", show: {} });
    expect((await core.news()).posts).toHaveLength(1);
  });

  it("a countdown can be looked at running and ended, without changing its date in the look", () => {
    const at = "2026-01-01T00:00:00Z";
    const countdown = () => (config.page as { blocks: { c: { settings: { at: string } } } }).blocks.c.settings.at;
    const v = { page: page({ c: { type: "countdown", settings: { at, hideWhenEnded: true } } }) };
    values(v);
    expect(countdown()).toBe(at);
    send({ type: "ludix-preview-show", show: { countdown: true } });
    expect(Date.parse(countdown())).toBeGreaterThan(Date.now());
    send({ type: "ludix-preview-show", show: { countdown: false } });
    expect(Date.parse(countdown())).toBeLessThan(Date.now());
    send({ type: "ludix-preview-show", show: {} });
    expect(countdown()).toBe(at);
  });

  it("shows the server offline", async () => {
    values();
    send({ type: "ludix-preview-state", state: "offline" });
    expect(await core.gameStatus()).toMatchObject({ status: "offline" });
    send({ type: "ludix-preview-state", state: "ready" });
    expect(await core.gameStatus()).toMatchObject({ status: "online" });
  });
});

it("says what Play and a link would do", async () => {
  values();
  await core.openUrl("https://nova.example.com");
  await core.play("main");
  expect(ofType("ludix-preview-action")).toEqual([{ type: "ludix-preview-action", action: "open", url: "https://nova.example.com" }, { type: "ludix-preview-action", action: "play" }]);
});

it("keeps showing a page that lost its Play button: the console says so, the customer goes on editing", () => {
  const { play: _gone, ...blocks } = page({ t: { type: "text" } }).blocks as Record<string, unknown>;
  values({ page: { start: "scratch", blocks, sizes: { large: { page: { children: [{ id: "t" }] } } } } });
  expect(ofType("ludix-preview-invalid")).toEqual([]);
  expect(mount).toHaveBeenCalledTimes(1);
  values({ page: { start: "scratch", blocks, sizes: {} } });
  expect(ofType("ludix-preview-invalid")).toHaveLength(1);
});

describe("a launcher of blocks with several games", () => {
  type Look = { name?: string; accent?: string };
  let selected: string[];
  const games = () => config.games as { id: string; look: Look }[];
  const content = () => ({ news: { posts: [{ id: "1", title: "Mine", date: "d" }] } });
  beforeEach(() => {
    stop?.();
    selected = [];
    posted.length = 0;
    const template = { ...TEMPLATE, options: [...TEMPLATE.options, { key: "games", type: "perGame", label: "Games", item: [{ key: "name", type: "text", label: "Name" }, { key: "accent", type: "color", label: "Accent" }] }] } as unknown as EditorTemplate;
    stop = installPreviewEditor({
      template,
      config,
      pageConfig: (v, ids) => ({ page: v.page, windowSize: v.windowSize, games: ids.map((id) => ({ id, look: (v.games as Record<string, Look> | undefined)?.[id] ?? {} })) }),
      publicConfig: (_v, ids) => ({ ...BASE, games: ids.map((id) => ({ id })) }),
      mount,
      onSelect: (id) => void selected.push(id),
      live: { keys: ["page", "accent", "games"], update },
      parent: window,
    });
  });

  it("one game can be seen with samples beside it, which are no part of its look", async () => {
    values({ games: { main: { name: "Mine" } } }, { games: [{ id: "main" }] });
    expect(games().map((g) => g.id)).toEqual(["main"]);
    send({ type: "ludix-preview-show", show: { games: true } });
    expect(games().map((g) => g.id)).toEqual(["main", "sample-2", "sample-3"]);
    expect(games()[0]!.look).toEqual({ name: "Mine" });
    for (const g of games().slice(1)) expect(g.look).toMatchObject({ name: expect.stringMatching(/\S/), accent: expect.stringMatching(/^#[0-9a-f]{6}$/) });
    expect((await core.config()).games).toHaveLength(3);
    send({ type: "ludix-preview-show", show: {} });
    expect(games().map((g) => g.id)).toEqual(["main"]);
  });

  it("a page with one game has that game's news as its own, as the launcher does", async () => {
    send({ type: "ludix-preview-content", games: { main: content(), two: {} } });
    values({ games: { main: {} } }, { games: [{ id: "main" }] });
    expect((await core.news()).posts.map((p) => p.title)).toEqual(["Mine"]);
    values({ games: { main: {}, two: {} } }, { games: [{ id: "main" }, { id: "two" }] });
    expect((await core.news("main")).posts).toHaveLength(1);
    await expect(core.news("two")).rejects.toMatchObject({ kind: "NotConfigured" });
  });

  it("several games can be seen as one: the game shown", async () => {
    values({ games: { main: {}, two: {} } }, { games: [{ id: "main" }, { id: "two" }] });
    send({ type: "ludix-preview-select", gameId: "two" });
    send({ type: "ludix-preview-show", show: { games: false } });
    expect(games().map((g) => g.id)).toEqual(["two"]);
    expect((await core.config()).games).toEqual([{ id: "two" }]);
    send({ type: "ludix-preview-show", show: { games: true } });
    expect(games().map((g) => g.id)).toEqual(["main", "two"]);
  });

  it("a game's details change in place, its games not", () => {
    values({ games: { main: { name: "A" } } }, { games: [{ id: "main" }] });
    values({ games: { main: { name: "B" } } }, { games: [{ id: "main" }] });
    expect([mount.mock.calls.length, update.mock.calls.length]).toEqual([1, 1]);
    values({ games: { main: { name: "B" }, two: {} } }, { games: [{ id: "main" }, { id: "two" }] });
    expect(mount).toHaveBeenCalledTimes(2);
  });

  it("sample posts stand in for a game without any, for each game", async () => {
    values({ games: { main: {}, two: {} } }, { games: [{ id: "main" }, { id: "two" }] });
    send({ type: "ludix-preview-content", games: { main: content() } });
    await expect(core.news("two")).rejects.toMatchObject({ kind: "NotConfigured" });
    send({ type: "ludix-preview-show", show: { news: true } });
    expect((await core.news("main")).posts.map((p) => p.title)).toEqual(["Mine"]);
    expect((await core.news("two")).posts.length).toBeGreaterThan(1);
    send({ type: "ludix-preview-show", show: { news: false } });
    await expect(core.news("main")).rejects.toMatchObject({ kind: "NotConfigured" });
  });
});
