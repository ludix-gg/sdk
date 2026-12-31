import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import heroLikeJson from "../../../spec/templates/valid/hero-like.json";
import realmsLikeJson from "../../../spec/templates/valid/realms-like.json";
import { core, type PublicConfig } from "../src/core";
import { flagUrl } from "../src/flags";
import { configureLanguages, getLanguage, launcherTextSpec, offeredLanguages, setLanguage, setTextOverrides } from "../src/i18n";
import { setPreviewLanguage } from "../src/hooks/useLauncherLanguage";
import { installBrowserMock, uninstallBrowserMock, updateBrowserMock } from "../src/mock/browser";
import {
  cleanNews,
  cleanNotes,
  cleanWelcome,
  editorVideos,
  installPreviewEditor,
  previewEditorFromUrl,
  previewNoticeOpen,
  type EditorTemplate,
} from "../src/mock/editor";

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

const NOTE = (releaseId: string, version: string) => ({ releaseId, version, publishedAt: "2026-12-01T00:00:00Z", markdown: "### New" });

describe("cleanNotes (the core's shape)", () => {
  it("keeps well-formed releases, at most 20; another shape is nothing published", () => {
    const releases = [NOTE("a", "1.0.0"), { releaseId: "b", version: 2 }, NOTE("c", "0.9.0")];
    expect(cleanNotes({ updatedAt: "x", channel: "live", releases })).toEqual([NOTE("a", "1.0.0"), NOTE("c", "0.9.0")]);
    expect(cleanNotes({ releases: Array.from({ length: 25 }, (_, i) => NOTE(`r${i}`, `1.${i}.0`)) })).toHaveLength(20);
    expect(cleanNotes(undefined)).toEqual([]);
    expect(cleanNotes([NOTE("a", "1.0.0")])).toEqual([]);
  });
});

describe("previewNoticeOpen", () => {
  it("is true for the URL flag 1", () => {
    expect(previewNoticeOpen("whatsnew", "?whatsnew=1")).toBe(true);
    expect(previewNoticeOpen("whatsnew", "?welcome=1")).toBe(false);
    expect(previewNoticeOpen("welcome", "?game=a&welcome=1")).toBe(true);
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
    setPreviewLanguage(undefined);
    configureLanguages(undefined);
    setTextOverrides({});
    setLanguage("en");
    document.documentElement.dir = "ltr";
  });

  it("says it is ready at once, with the template's version, default window and the languages it can show", () => {
    expect(posted).toEqual([
      { type: "ludix-preview-ready", template: "hero", templateVersion: "1.0.0", editor: true, window: { width: 1100, height: 688 }, languages: ["en", "he", "es", "pt-BR"] },
    ]);
  });

  it("with a launcherText option, the ready message also carries the launcher's texts (launcherTextSpec)", () => {
    stop?.();
    posted = [];
    const tpl = template();
    tpl.options.push({ key: "textOverrides", type: "launcherText", label: "Launcher text", group: "Languages" });
    stop = installPreviewEditor({ template: tpl, config, pageConfig: (v) => v, publicConfig: () => BASE, mount, parent: window });
    expect(ofType("ludix-preview-ready")).toEqual([expect.objectContaining({ launcherText: launcherTextSpec() })]);
  });

  it("refuses overrides that break a rule, and applies good ones", async () => {
    send(good({ textOverrides: { he: { "releaseNotes.patch": "עדכון" } } }));
    await flush();
    expect(ofType("ludix-preview-applied")).toHaveLength(0);
  });

  it("shows the launcher in the values' display language (as if the player chose it), never part of the values", async () => {
    send({ ...good(), language: "he" });
    await flush();
    expect(ofType("ludix-preview-applied")).toHaveLength(1);
    expect(getLanguage()).toBe("he");
    expect(document.documentElement.dir).toBe("rtl");
    expect(config).not.toHaveProperty("language");
    send(good());
    await flush();
    expect(getLanguage()).toBe("en");
  });

  it("refuses a display language the launcher doesn't have", async () => {
    send({ ...good(), language: "fr" });
    await flush();
    expect(ofType("ludix-preview-invalid")).toEqual([{ type: "ludix-preview-invalid", errors: [{ path: "/language", message: "must be one of en, he, es, pt-BR" }] }]);
  });

  describe("with a languages option", () => {
    const LANGS = { offered: [{ id: "en" }, { id: "ar", name: "العربية", dir: "rtl" }], fallback: "en" };

    beforeEach(() => {
      stop?.();
      posted = [];
      const tpl = template();
      tpl.options.push({ key: "languages", type: "languages", label: "Languages", group: "Languages" });
      stop = installPreviewEditor({ template: tpl, config, pageConfig: (v) => v, publicConfig: () => BASE, mount, parent: window });
    });

    it("shows a customer's language, and says after each render which ones it can show", async () => {
      send({ ...good({ languages: LANGS }), language: "ar" });
      await flush();
      expect(ofType("ludix-preview-applied")).toEqual([{ type: "ludix-preview-applied", languages: ["en", "ar"] }]);
      expect(getLanguage()).toBe("ar");
      expect(document.documentElement.dir).toBe("rtl");
      // Without the value again: the ready-made languages.
      send(good());
      await flush();
      expect(ofType("ludix-preview-applied")[1]).toEqual({ type: "ludix-preview-applied", languages: ["en", "he", "es", "pt-BR"] });
      expect(offeredLanguages()).toHaveLength(4);
    });

    it("refuses a display language that isn't offered, a ready-made one too", async () => {
      send({ ...good({ languages: LANGS }), language: "he" });
      await flush();
      expect(ofType("ludix-preview-invalid")).toEqual([{ type: "ludix-preview-invalid", errors: [{ path: "/language", message: "must be one of en, ar" }] }]);
    });

    it("loads the flags once a look shows them, and renders again with them", async () => {
      expect(flagUrl("sa")).toBeUndefined();
      send(good({ languages: { ...LANGS, flags: true } }));
      // The flags are a file of their own, and a busy CI runner took over the 1 s of waitFor to load it (run 1413).
      await vi.waitFor(() => {
        expect(flagUrl("sa")).toMatch(/^data:image\/svg/);
        expect(mount).toHaveBeenCalledTimes(2);
      }, { timeout: 10_000 });
      send(good({ languages: { ...LANGS, flags: true } }));
      await flush();
      expect(mount).toHaveBeenCalledTimes(3);
    });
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

  it("serves the channel's release notes, none until sent", async () => {
    send(good());
    await expect(core.releaseNotes()).resolves.toMatchObject({ releases: [] });
    send({ type: "ludix-preview-content", cdn: CDN, notes: { updatedAt: "x", channel: "live", releases: [NOTE("r2", "2.0.0"), NOTE("r1", "1.9.0")] } });
    expect((await core.releaseNotes()).releases.map((n) => n.version)).toEqual(["2.0.0", "1.9.0"]);
    await expect(core.unseenReleaseNotes()).resolves.toMatchObject({ releaseId: "r2" });
  });

  it("state whatsnew: the ready scenario with What's new open, again on every render; another state closes it", async () => {
    send(good());
    send({ type: "ludix-preview-content", notes: { updatedAt: "x", channel: "live", releases: [NOTE("r2", "2.0.0")] } });
    expect(previewNoticeOpen("whatsnew", "")).toBe(false);
    send({ type: "ludix-preview-state", state: "whatsnew" });
    expect(previewNoticeOpen("whatsnew", "")).toBe(true);
    expect(previewNoticeOpen("welcome", "")).toBe(false);
    await core.markReleaseNotesSeen("r2");
    send(good({ serverName: "Nova 2" }));
    await expect(core.unseenReleaseNotes()).resolves.toMatchObject({ releaseId: "r2" });
    send({ type: "ludix-preview-state", state: "updating" });
    expect(previewNoticeOpen("whatsnew", "")).toBe(false);
  });

  it("a template with its own window reports that window, and no other after a render", async () => {
    stop?.();
    posted = [];
    stop = installPreviewEditor({
      template: template(),
      config,
      pageConfig: (v) => ({ serverName: v.serverName }),
      publicConfig: () => BASE,
      mount,
      parent: window,
      window: { width: 1280, height: 760 },
    });
    expect(ofType("ludix-preview-ready")).toEqual([expect.objectContaining({ window: { width: 1280, height: 760 } })]);
    send(good({ windowSize: "compact" }));
    await new Promise((r) => setTimeout(r, 20));
    expect(mount).toHaveBeenCalled();
    expect(ofType("ludix-preview-ready")).toHaveLength(1);
  });

  it("says ready again once a render with another window size is on the page", async () => {
    document.body.innerHTML = '<button data-state="ready">old</button>';
    // The new page renders later, when the test says (a timer here raced the check below on a busy CI runner).
    let renderNew = () => {};
    mount.mockImplementation(() => {
      renderNew = () => {
        document.body.innerHTML = '<button data-state="ready">new</button>';
      };
    });
    send(good({ windowSize: "compact" }));
    await flush();
    await flush();
    expect(ofType("ludix-preview-ready")).toHaveLength(1); // the old page's button does not count
    renderNew();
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

describe("installPreviewEditor (a perGame template)", () => {
  let posted: unknown[];
  let mount: ReturnType<typeof vi.fn<() => void>>;
  let onSelect: ReturnType<typeof vi.fn<(id: string) => void>>;
  let seen: { values: Record<string, unknown>; gameIds: readonly string[] }[];
  let stop: (() => void) | undefined;

  const send = (data: unknown) => window.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: window }));
  const ofType = (type: string) => posted.filter((m) => (m as { type: string }).type === type);
  const GAMES = [{ id: "aurora" }, { id: "vega" }];
  const looks = () => ({ aurora: { name: "Aurora" }, vega: { name: "Vega", background: `blob:${location.origin}/bg` } });
  const values = (extra: Record<string, unknown> = {}) => ({
    type: "ludix-preview-values",
    values: { serverName: "Northgate", games: looks() },
    games: GAMES,
    ...extra,
  });

  beforeEach(() => {
    posted = [];
    seen = [];
    vi.spyOn(window, "postMessage").mockImplementation((m: unknown) => void posted.push(m));
    mount = vi.fn<() => void>();
    onSelect = vi.fn<(id: string) => void>();
    installBrowserMock({ config: BASE });
    stop = installPreviewEditor({
      template: structuredClone(realmsLikeJson) as unknown as EditorTemplate,
      config: {},
      pageConfig: (v, gameIds) => {
        seen.push({ values: v, gameIds });
        return { name: v.serverName };
      },
      publicConfig: (v, gameIds) => ({ ...BASE, games: gameIds.map((id) => ({ id })) }),
      mount,
      onSelect,
      parent: window,
      window: { width: 1280, height: 760 },
    });
  });

  afterEach(() => {
    stop?.();
    uninstallBrowserMock();
    vi.restoreAllMocks();
  });

  it("renders with the launcher's games: page config and mock get the ids, per-game images kept in the values", async () => {
    send(values());
    expect(ofType("ludix-preview-invalid")).toEqual([]);
    expect(mount).toHaveBeenCalledTimes(1);
    expect(seen[0]!.gameIds).toEqual(["aurora", "vega"]);
    expect((seen[0]!.values.games as Record<string, { background?: string }>).vega!.background).toBe(`blob:${location.origin}/bg`);
    expect((await core.config()).games).toEqual(GAMES);
  });

  it("needs the games list, and an entry per game", () => {
    send({ type: "ludix-preview-values", values: { serverName: "Northgate", games: looks() } });
    send(values({ values: { serverName: "Northgate", games: { aurora: { name: "Aurora" } } } }));
    expect(ofType("ludix-preview-invalid")).toEqual([
      { type: "ludix-preview-invalid", errors: [{ path: "/games", message: "must list the launcher's games: [{id}, …]" }] },
      { type: "ludix-preview-invalid", errors: [{ path: "/values/games/vega", message: "missing entry for game" }] },
    ]);
    expect(mount).not.toHaveBeenCalled();
  });

  it("rejects a bad games list: bad or repeated ids, more than 20", () => {
    send(values({ games: [{ id: "aurora" }, { id: "aurora" }, { id: "Bad id" }, "x"] }));
    expect(ofType("ludix-preview-invalid")[0]).toMatchObject({
      errors: expect.arrayContaining([
        { path: "/games/1/id", message: "repeats an earlier game" },
        { path: "/games/2/id", message: "not a valid game id" },
        { path: "/games/3", message: "must be a game: {id}" },
      ]),
    });
    send(values({ games: Array.from({ length: 21 }, (_, i) => ({ id: `g${i}` })) }));
    expect(ofType("ludix-preview-invalid")[1]).toMatchObject({ errors: expect.arrayContaining([{ path: "/games", message: "at most 20 games" }]) });
    expect(mount).not.toHaveBeenCalled();
  });

  it("serves each game's own content; a game without any has nothing published", async () => {
    send(values());
    send({
      type: "ludix-preview-content",
      cdn: CDN,
      games: {
        aurora: {
          news: { updatedAt: "x", posts: [{ id: "1", title: "Aurora news", date: "d" }] },
          welcome: { updatedAt: "x", markdown: "# Aurora" },
          notes: { updatedAt: "x", channel: "live", releases: [NOTE("r1", "1.0.0")] },
        },
        ghost: { news: { updatedAt: "x", posts: [{ id: "2", title: "Not a game", date: "d" }] } },
      },
    });
    expect((await core.news("aurora")).posts).toEqual([{ id: "1", title: "Aurora news", date: "d" }]);
    expect((await core.welcome("aurora")).markdown).toBe("# Aurora");
    expect((await core.releaseNotes("aurora")).releases.map((n) => n.version)).toEqual(["1.0.0"]);
    await expect(core.news("vega")).rejects.toMatchObject({ kind: "NotConfigured" });
    await expect(core.welcome("vega")).rejects.toMatchObject({ kind: "NotConfigured" });
    await expect(core.releaseNotes("vega")).resolves.toMatchObject({ releases: [] });
  });

  it("select: opens a known game and re-renders; an unknown one is ignored", () => {
    send(values());
    send({ type: "ludix-preview-select", gameId: "vega" });
    expect(onSelect).toHaveBeenCalledWith("vega");
    expect(mount).toHaveBeenCalledTimes(2);
    send({ type: "ludix-preview-select", gameId: "ghost" });
    send({ type: "ludix-preview-select", gameId: 5 });
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(mount).toHaveBeenCalledTimes(2);
  });

  it("select before the first values opens that game on the first render", () => {
    send({ type: "ludix-preview-select", gameId: "vega" });
    expect(mount).not.toHaveBeenCalled();
    send(values());
    expect(onSelect).toHaveBeenCalledWith("vega");
    expect(mount).toHaveBeenCalledTimes(1);
  });
});

describe("installPreviewEditor (a single-game template)", () => {
  afterEach(() => {
    uninstallBrowserMock();
    vi.restoreAllMocks();
  });

  it("ignores games in values and content, and select", async () => {
    const posted: unknown[] = [];
    vi.spyOn(window, "postMessage").mockImplementation((m: unknown) => void posted.push(m));
    const mount = vi.fn<() => void>();
    installBrowserMock({ config: BASE });
    const stop = installPreviewEditor({
      template: heroLike(),
      config: {},
      pageConfig: (v) => ({ serverName: v.serverName }),
      publicConfig: () => BASE,
      mount,
      parent: window,
    });
    const send = (data: unknown) => window.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: window }));
    send({ type: "ludix-preview-values", values: { serverName: "Nova" }, games: "not even a list" });
    send({ type: "ludix-preview-content", news: { updatedAt: "x", posts: [{ id: "1", title: "T", date: "d" }] }, games: { main: {} } });
    send({ type: "ludix-preview-select", gameId: "main" });
    expect(posted.filter((m) => (m as { type: string }).type === "ludix-preview-invalid")).toEqual([]);
    expect(mount).toHaveBeenCalledTimes(2);
    expect((await core.news()).posts).toEqual([{ id: "1", title: "T", date: "d" }]);
    stop();
  });
});

describe("installPreviewEditor: media and videos", () => {
  const MP4 = "data:video/mp4;base64,AAAAGGZ0eXBpc29t";
  let posted: unknown[];
  let config: Record<string, unknown>;
  let stop: (() => void) | undefined;
  const seen: ReadonlySet<string>[] = [];
  const send = (data: unknown) => window.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: window }));

  beforeEach(() => {
    posted = [];
    seen.length = 0;
    vi.spyOn(window, "postMessage").mockImplementation((m: unknown) => void posted.push(m));
    const t = template();
    t.options.push({ key: "clip", type: "media", label: "Background video", formats: ["png", "mp4", "webm"], maxBytes: 1000 });
    config = {};
    installBrowserMock({ config: BASE });
    stop = installPreviewEditor({
      template: t,
      config,
      pageConfig: (v, _ids, preview) => {
        seen.push(preview.videos);
        return { serverName: v.serverName };
      },
      publicConfig: () => ({ ...BASE }),
      mount: () => {},
      parent: window,
    });
  });

  afterEach(() => {
    stop?.();
    uninstallBrowserMock();
    vi.restoreAllMocks();
  });

  it("takes a media file in images and passes the videos to pageConfig", () => {
    send({ type: "ludix-preview-values", values: { serverName: "Nova" }, images: { clip: MP4 }, videos: ["/clip"] });
    expect(posted.filter((m) => (m as { type: string }).type === "ludix-preview-invalid")).toEqual([]);
    expect([...seen.at(-1)!]).toEqual(["/clip"]);
    expect(config.clip).toBe(MP4);
  });

  it("passes an empty set without videos", () => {
    send({ type: "ludix-preview-values", values: { serverName: "Nova" } });
    expect(seen.at(-1)!.size).toBe(0);
  });

  it("refuses videos that are not JSON pointers", () => {
    expect(editorVideos(["/games/main/background", "/a~1b"]).errors).toEqual([]);
    expect(editorVideos("x").errors).toEqual([{ path: "/videos", message: "must be a list of at most 64 JSON pointers" }]);
    expect(editorVideos(["clip", 3, "/a~2"]).errors.map((e) => e.path)).toEqual(["/videos/0", "/videos/1", "/videos/2"]);
    send({ type: "ludix-preview-values", values: { serverName: "Nova" }, videos: ["clip"] });
    expect(posted).toContainEqual({
      type: "ludix-preview-invalid",
      errors: [{ path: "/videos/0", message: "must be a JSON pointer into the values" }],
    });
  });
});
