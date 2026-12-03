import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import heroLikeJson from "../../../spec/templates/valid/hero-like.json";
import { core, type PublicConfig } from "../src/core";
import { installBrowserMock, uninstallBrowserMock, updateBrowserMock } from "../src/mock/browser";
import { cleanNews, cleanWelcome, installPreviewEditor, previewEditorFromUrl, type EditorTemplate } from "../src/mock/editor";

const heroLike = () => structuredClone(heroLikeJson) as unknown as EditorTemplate;

const CDN = "https://cdn.ludix.gg/public/p/prj_1";
const PNG = "data:image/png;base64,iVBORw0KGgo=";
const BASE: PublicConfig = {
  template: { id: "hero", version: "1.0.0" },
  values: {},
  launchOptions: [],
  games: [{ id: "main" }],
  launcherVersion: "1.4.0",
  cdn: "https://cdn.example.com",
};

// A template with a window size option, like Hero's.
function template(): EditorTemplate {
  const t = heroLike();
  t.options.push({
    key: "windowSize",
    type: "select",
    label: "Window size",
    choices: [
      { id: "standard", label: "Standard" },
      { id: "compact", label: "Compact" },
    ],
    default: "standard",
  });
  return t;
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("updateBrowserMock", () => {
  afterEach(() => uninstallBrowserMock());

  it("is false without the mock", () => {
    expect(updateBrowserMock({ scenario: "error" })).toBe(false);
  });

  it("changes the config, content and scenario the mock answers", async () => {
    installBrowserMock({ config: BASE });
    expect((await core.news()).posts.length).toBeGreaterThan(0); // the built-in demo news
    updateBrowserMock({
      config: { ...BASE, cdn: CDN },
      content: { news: [{ id: "a", title: "A", date: "2026-12-01" }], welcome: "# Hi" },
      scenario: "launcher-update",
    });
    expect((await core.config()).cdn).toBe(CDN);
    expect((await core.news()).posts).toEqual([{ id: "a", title: "A", date: "2026-12-01" }]);
    expect((await core.welcome()).markdown).toBe("# Hi");
    const w = window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string) => Promise<{ available: boolean }> } };
    expect((await w.__TAURI_INTERNALS__.invoke("plugin:ludix|launcher_check")).available).toBe(true);
  });

  it("serves nothing published as NotConfigured, and keeps what an update leaves out", async () => {
    installBrowserMock({ config: BASE, content: { news: null } });
    await expect(core.news()).rejects.toMatchObject({ kind: "NotConfigured" });
    updateBrowserMock({ content: { welcome: null } });
    await expect(core.welcome()).rejects.toMatchObject({ kind: "NotConfigured" });
    await expect(core.news()).rejects.toMatchObject({ kind: "NotConfigured" });
  });
});

describe("previewEditorFromUrl", () => {
  it("is true for editor=1 only", () => {
    expect(previewEditorFromUrl("?editor=1")).toBe(true);
    expect(previewEditorFromUrl("?editor=0")).toBe(false);
    expect(previewEditorFromUrl("")).toBe(false);
  });
});

describe("cleanNews and cleanWelcome (the core's rules)", () => {
  it("keeps good posts and drops bad links and off-CDN images", () => {
    const news = {
      updatedAt: "x",
      posts: [
        { id: "1", title: " Good ", date: "d", url: "https://forum.example.com/t/1", image: `${CDN}/media/a.png` },
        { id: "2", title: "Bad links", date: "d", url: "javascript:alert(1)", image: "https://evil.example/x.png" },
        { id: "3", title: "x".repeat(150), date: "d", image: "https://cdn.ludix.gg/public/p/prj_10/media/a.png" },
        { title: "no id", date: "d" },
        "not an object",
      ],
    };
    expect(cleanNews(news, CDN)).toEqual([
      { id: "1", title: "Good", date: "d", url: "https://forum.example.com/t/1", image: `${CDN}/media/a.png` },
      { id: "2", title: "Bad links", date: "d" },
      { id: "3", title: "x".repeat(100), date: "d" },
    ]);
  });

  it("keeps at most 20 posts; another shape is nothing published", () => {
    const posts = Array.from({ length: 25 }, (_, i) => ({ id: `n${i}`, title: "t", date: "d" }));
    expect(cleanNews({ updatedAt: "x", posts }, CDN)).toHaveLength(20);
    expect(cleanNews(undefined, CDN)).toBeNull();
    expect(cleanNews({ posts: "no" }, CDN)).toBeNull();
    expect(cleanWelcome({ updatedAt: "x", markdown: "# Hi" })).toBe("# Hi");
    expect(cleanWelcome(undefined)).toBeNull();
    expect(cleanWelcome({ markdown: 5 })).toBeNull();
  });
});

describe("installPreviewEditor", () => {
  let posted: unknown[];
  let mount: ReturnType<typeof vi.fn<() => void>>;
  let config: Record<string, unknown>;
  let stop: (() => void) | undefined;

  const send = (data: unknown, init: MessageEventInit = {}) =>
    window.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: window, ...init }));
  const ofType = (type: string) => posted.filter((m) => (m as { type: string }).type === type);
  const good = (extra: Record<string, unknown> = {}) => ({
    type: "ludix-preview-values",
    values: { serverName: "Nova", accent: "#ff3366", ...extra },
    images: { logo: PNG, appIcon: PNG },
  });

  beforeEach(() => {
    posted = [];
    // The test page is its own "parent": the trusted source, and where posts go (captured, not delivered).
    vi.spyOn(window, "postMessage").mockImplementation((m: unknown) => void posted.push(m));
    mount = vi.fn<() => void>();
    config = { serverName: "Demo", logo: "/demo-logo.png", background: "/demo-bg.png", windowSize: "standard" };
    installBrowserMock({ config: BASE });
    stop = installPreviewEditor({
      template: template(),
      config,
      pageConfig: (v) => ({ serverName: v.serverName, accent: v.accent, windowSize: v.windowSize, links: v.links ?? [] }),
      publicConfig: (v) => ({ ...BASE, values: { serverName: v.serverName as string }, launchOptions: v.launchOptions as [] }),
      mount,
      parent: window,
    });
  });

  afterEach(() => {
    stop?.();
    uninstallBrowserMock();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  it("says it is ready at once, with the template's version and default window", () => {
    expect(posted).toEqual([
      { type: "ludix-preview-ready", template: "hero", templateVersion: "1.0.0", editor: true, window: { width: 1100, height: 688 } },
    ]);
  });

  it("starts with nothing published and renders nothing before values", async () => {
    await expect(core.news()).rejects.toMatchObject({ kind: "NotConfigured" });
    send({ type: "ludix-preview-content", welcome: { updatedAt: "x", markdown: "hi" } });
    send({ type: "ludix-preview-state", state: "updating" });
    expect(mount).not.toHaveBeenCalled();
  });

  it("renders good values: page config, images, the mock's config", async () => {
    send(good({ launchOptions: [] }));
    expect(mount).toHaveBeenCalledTimes(1);
    expect(config).toMatchObject({ serverName: "Nova", accent: "#ff3366", windowSize: "standard", logo: PNG, links: [] });
    expect(config).not.toHaveProperty("background"); // no image given: the template's fallback, not the demo art
    expect(config).not.toHaveProperty("appIcon"); // the icon is not part of the page
    expect(ofType("ludix-preview-applied")).toHaveLength(1);
    expect((await core.config()).values).toEqual({ serverName: "Nova" });
  });

  it("allows a missing required image (the page renders without it)", () => {
    send({ type: "ludix-preview-values", values: { serverName: "Nova" } });
    expect(ofType("ludix-preview-invalid")).toEqual([]);
    expect(mount).toHaveBeenCalledTimes(1);
  });

  it("reports bad values and keeps the last good render", () => {
    send(good());
    send({ type: "ludix-preview-values", values: { serverName: "x".repeat(41), accent: "red" }, images: { serverName: PNG } });
    expect(ofType("ludix-preview-invalid")).toEqual([
      {
        type: "ludix-preview-invalid",
        errors: [
          { path: "/images/serverName", message: "not an image option" },
          { path: "/values/serverName", message: "must be a string of at most 40 characters" },
          { path: "/values/accent", message: "must be a #rrggbb colour" },
        ],
      },
    ]);
    expect(mount).toHaveBeenCalledTimes(1);
    expect(config.serverName).toBe("Nova");
  });

  it("takes option images as data: or blob: only, never from the CDN", () => {
    send({ type: "ludix-preview-values", values: { serverName: "Nova" }, images: { logo: "javascript:alert(1)" } });
    send({ type: "ludix-preview-values", values: { serverName: "Nova" }, images: { logo: `${CDN}/media/logo.png` } });
    expect(ofType("ludix-preview-invalid")).toEqual([
      expect.objectContaining({ errors: [expect.objectContaining({ path: "/values/logo" })] }),
      expect.objectContaining({ errors: [expect.objectContaining({ path: "/values/logo" })] }),
    ]);
    send({ type: "ludix-preview-values", values: { serverName: "Nova" }, images: { logo: `blob:${location.origin}/6f1c0b8e` } });
    expect(config.logo).toBe(`blob:${location.origin}/6f1c0b8e`);
  });

  it("ignores messages from another origin or another window", () => {
    send(good(), { origin: "https://evil.example" });
    send(good(), { source: null });
    send({ type: "ludix-preview", game: "vega-rift" });
    expect(mount).not.toHaveBeenCalled();
  });

  it("serves content as the core would and re-renders", async () => {
    send(good());
    send({
      type: "ludix-preview-content",
      cdn: CDN,
      news: { updatedAt: "x", posts: [{ id: "1", title: "T", date: "d", image: `${CDN}/media/a.png`, url: "ftp://x" }] },
    });
    expect(mount).toHaveBeenCalledTimes(2);
    expect((await core.news()).posts).toEqual([{ id: "1", title: "T", date: "d", image: `${CDN}/media/a.png` }]);
    await expect(core.welcome()).rejects.toMatchObject({ kind: "NotConfigured" });
    expect((await core.config()).cdn).toBe(CDN);
  });

  it("switches the update state", async () => {
    send(good());
    send({ type: "ludix-preview-state", state: "launcher-update" });
    send({ type: "ludix-preview-state", state: "settings" }); // not (yet) a state
    expect(mount).toHaveBeenCalledTimes(2);
    const w = window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string) => Promise<{ available: boolean }> } };
    expect((await w.__TAURI_INTERNALS__.invoke("plugin:ludix|launcher_check")).available).toBe(true);
  });

  it("says ready again once a render with another window size is on the page", async () => {
    document.body.innerHTML = '<button data-state="ready">old</button>';
    mount.mockImplementation(() =>
      setTimeout(() => {
        document.body.innerHTML = '<button data-state="ready">new</button>';
      }, 5),
    );
    send(good({ windowSize: "compact" }));
    await flush();
    expect(ofType("ludix-preview-ready")).toHaveLength(1); // the old page's button does not count
    await new Promise((r) => setTimeout(r, 20));
    expect(ofType("ludix-preview-ready")).toEqual([
      expect.objectContaining({ window: { width: 1100, height: 688 } }),
      expect.objectContaining({ templateVersion: "1.0.0", window: { width: 960, height: 550 } }),
    ]);
    send(good({ windowSize: "compact", serverName: "Other" }));
    await new Promise((r) => setTimeout(r, 20));
    expect(ofType("ludix-preview-ready")).toHaveLength(2); // same size: no new ready
  });
});
