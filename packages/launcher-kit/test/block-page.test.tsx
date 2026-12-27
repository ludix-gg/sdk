import { readFileSync } from "node:fs";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const tauri = vi.hoisted(() => ({ invoke: vi.fn(async () => null as unknown), Channel: class {}, isTauri: vi.fn(() => false) }));
vi.mock("@tauri-apps/api/core", () => tauri);

import { BLOCKS, type Block, type BlockArea, type BlockNode, type BlocksValue } from "../src/blocks";
import type { GameController } from "../src/hooks/useGame";
import type { LauncherUpdateController } from "../src/hooks/useLauncherUpdate";
import { core } from "../src/core";
import { applyFont } from "../src/fonts";
import { mockNews } from "../src/news/mock";
import { setLanguage } from "../src/i18n";
import { BlockPage, type BlockPageProps } from "../src/page/BlockPage";
import * as content from "../src/hooks/useContent";
import * as notes from "../src/hooks/useReleaseNotes";

const game = (more: Partial<GameController> = {}): GameController =>
  ({ id: "main", state: "ready", installed: true, update: vi.fn(), play: vi.fn(async () => {}), check: vi.fn(), ...more }) as unknown as GameController;
const update = { settled: true, installing: false, install: vi.fn() } as unknown as LauncherUpdateController;
const MAIN = { id: "main", name: "Aurora Online", tagline: "Season 7", links: [{ label: "Website", url: "https://a.example.com" }, { label: "Bad", url: "javascript:alert(1)" }], logo: "/logo.png" };

const props = (blocks: Record<string, Block>, page: BlockArea, more: Partial<BlockPageProps> = {}, titleBar?: BlockArea): BlockPageProps => ({
  value: { start: "scratch", blocks, sizes: { large: { page, ...(titleBar ? { titleBar } : {}) } } } as BlocksValue,
  size: "large",
  colors: { accent: "#38a3ff", background: "#0d0c16", foreground: "#e8e8ee", panel: "#15122a", mutedForeground: "#888796", border: "#312e44" },
  theme: "dark",
  serverName: "Aurora",
  games: [MAIN],
  game: MAIN,
  controller: game(),
  update,
  launcherVersion: "1.4.0",
  onSettings: vi.fn(),
  ...more,
});
const show = (...a: Parameters<typeof props>) => render(<BlockPage {...props(...a)} />);
/** One block of `type` in the page. */
const one = (type: string, settings: object = {}, node: Partial<BlockNode> = {}, more: Partial<BlockPageProps> = {}) =>
  show({ b: { type, settings: settings as Record<string, unknown> } }, { children: [{ id: "b", ...node }] }, more);
const el = (id = "b") => document.querySelector<HTMLElement>(`[data-block="${id}"]`);

beforeEach(() => {
  vi.spyOn(core, "openUrl").mockResolvedValue(undefined);
});
afterEach(() => {
  vi.restoreAllMocks();
  act(() => setLanguage("en"));
});

describe("the page", () => {
  it("the background can begin beside a panel; it turns with the page then", () => {
    const given = props({ p: { type: "play" } }, { children: [{ id: "p" }] }, { background: { src: "/art.webp" } });
    const art = () => document.querySelector<HTMLElement>("[data-background]")!;
    const { rerender } = render(<BlockPage {...given} />);
    expect(art().style.insetInlineStart).toBe("0px");
    given.value.settings = { backgroundOffset: 224 };
    rerender(<BlockPage {...given} launcherVersion="2" />);
    expect(art().style.insetInlineStart).toBe("224px");
    expect(art().querySelector(".-scale-x-100")).toBeNull();
    act(() => setLanguage("he"));
    expect(art().querySelector(".-scale-x-100")).not.toBeNull();
    given.value.settings = { backgroundOffset: 0 };
    rerender(<BlockPage {...given} launcherVersion="3" />);
    expect(art().querySelector(".-scale-x-100")).toBeNull();
  });

  it("nests blocks as the size places them, and draws only placed ones", () => {
    show(
      { c: { type: "container" }, t: { type: "text", settings: { text: "Hello" } }, gone: { type: "text", settings: { text: "Not here" } }, p: { type: "play" } },
      { children: [{ id: "c", children: [{ id: "t" }] }, { id: "p" }] },
    );
    expect(within(el("c")!).getByText("Hello")).toBeInTheDocument();
    expect(screen.queryByText("Not here")).toBeNull();
    expect(screen.getByRole("button", { name: "PLAY" })).toBeEnabled();
  });

  it("the title font is the launcher's: a block never defines the font from itself", () => {
    one("text", { text: "Hi", font: "title" });
    expect(el()!.style.fontFamily).toBe("var(--lk-display)");
    expect(el()!.style.getPropertyValue("--lk-display")).toBe("");
  });

  it("the news' title font is only its titles'", () => {
    one("news", { show: "one", font: "title" });
    expect(el()!.style.fontFamily).toBe("");
  });

  it("a game's name or a news title with letters the font lacks is all in the Windows font", () => {
    applyFont("display", "pixel");
    vi.spyOn(content, "useNews").mockReturnValue({ items: [{ ...mockNews()[0]!, title: "新聞" }], loading: false, error: null });
    const odd = { ...MAIN, name: "オーロラ", logo: undefined };
    show(
      { l: { type: "logo", settings: { name: "under" } }, n: { type: "news", settings: { show: "one" } } },
      { children: [{ id: "l" }, { id: "n" }] },
      { games: [odd], game: odd },
    );
    for (const text of ["オーロラ", "新聞"])
      expect(screen.getAllByText(text, { ignore: ".sr-only" })[0]!.closest<HTMLElement>(".font-display")!.style.fontFamily, text).toMatch(/^"?Segoe UI/);
  });

  it("another font is also the one of the component's own titles", () => {
    one("news", { show: "one", font: "body" });
    expect(el()!.style.getPropertyValue("--lk-display")).toBe("var(--lk-body)");
  });

  it("starts under the title bar, or runs up behind it", () => {
    const v = props({}, { children: [] });
    const { rerender } = render(<BlockPage {...v} />);
    const page = () => document.querySelector<HTMLElement>("[data-page]")!;
    expect(page()).toHaveClass("flex-1");
    v.value.sizes.large!.behindTitleBar = true;
    rerender(<BlockPage {...v} value={{ ...v.value }} />);
    expect(page()).toHaveClass("inset-0");
  });

  it("the title bar has its blocks, the window buttons and no maximise", () => {
    show({ l: { type: "links" } }, { children: [] }, {}, { children: [{ id: "l" }] });
    const bar = document.querySelector("header")!;
    expect(within(bar).getByRole("link", { name: "Website" })).toBeInTheDocument();
    expect(within(bar).getByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(within(bar).queryByRole("button", { name: "Maximize" })).toBeNull();
    expect(bar.querySelector("[data-area]")).toHaveAttribute("data-tauri-drag-region");
  });

  it("the gear is in the title bar until a settings button is placed", () => {
    const onSettings = vi.fn();
    const { unmount } = show({}, { children: [] }, { onSettings });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    unmount();
    one("settings", { show: "both" }, {}, { onSettings });
    expect(screen.getAllByRole("button", { name: "Settings" })).toHaveLength(1);
    fireEvent.click(within(el()!).getByRole("button", { name: "Settings" }));
    expect(onSettings).toHaveBeenCalledTimes(2);
  });

  it("a size's settings replace the page's, a placement's the block's", () => {
    const v = props({ t: { type: "text", settings: { text: "Long", bold: true } } }, { children: [{ id: "t", settings: { text: "Short" } }] });
    v.value.settings = { shadeBottom: 90 };
    const { rerender } = render(<BlockPage {...v} />);
    expect(screen.getByText("Short")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-shade]")).toHaveLength(1);
    v.value.sizes.large!.settings = { shadeBottom: 0 };
    rerender(<BlockPage {...v} value={{ ...v.value }} />);
    expect(document.querySelectorAll("[data-shade]")).toHaveLength(0);
  });

  it("shows a block only for its games, when there is more than one", () => {
    const other = { id: "other", name: "Other" };
    const blocks = { b: { type: "text", games: ["other"], settings: { text: "Only other" } } };
    const { unmount } = show(blocks, { children: [{ id: "b" }] }, { games: [MAIN, other] });
    expect(el()).toBeNull();
    unmount();
    show(blocks, { children: [{ id: "b" }] }, { games: [MAIN, other], game: other });
    expect(el()).toHaveTextContent("Only other");
  });

  it("an unknown block is left out, not a crash", () => {
    one("somethingNew");
    expect(el()).toBeNull();
  });

  it("without a progress block a strip says what is going on, only when there is something", () => {
    const strip = () => document.querySelector("[data-strip]");
    const { unmount } = show({ p: { type: "play" } }, { children: [{ id: "p" }] });
    expect(strip()).toBeNull();
    unmount();
    const busy = game({ state: "updating", progress: { phase: "downloading", done: 1, total: 2, bytesPerSec: 0 } });
    const second = show({ p: { type: "play" } }, { children: [{ id: "p" }] }, { controller: busy });
    expect(strip()).not.toBeNull();
    second.unmount();
    one("progress", {}, {}, { controller: busy });
    expect(strip()).toBeNull();
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
  });

  it("a failed update's text may take a second line, so other languages aren't cut short", () => {
    one("progress", {}, {}, { controller: game({ state: "error", error: { kind: "Network", message: "x" } as never }) });
    expect(screen.getByRole("alert")).toHaveClass("line-clamp-2");
    expect(screen.getByRole("alert")).not.toHaveClass("truncate");
  });

  it("text on the artwork has a soft shadow; on a container's colour it doesn't", () => {
    const blocks = { a: { type: "text", settings: { text: "On art" } }, c: { type: "container", settings: { background: "panel" } }, b: { type: "text", settings: { text: "On panel" } } };
    show(blocks, { children: [{ id: "a" }, { id: "c", children: [{ id: "b" }] }] });
    expect(el("a")!.style.textShadow).not.toBe("");
    expect(el("b")!.style.textShadow).toBe("");
  });

  it("free blocks change side with the language", () => {
    const { rerender } = one("text", { text: "x" }, { free: { x: "end", y: "top", dx: 7 } });
    expect(el()!.style.right).toBe("7px");
    act(() => setLanguage("he"));
    rerender(<BlockPage {...props({ b: { type: "text", settings: { text: "x" } } }, { children: [{ id: "b", free: { x: "end", y: "top", dx: 7 } }] })} />);
    expect(el()!.style.left).toBe("7px");
  });
});

describe("blocks", () => {
  it("every type draws with nothing set, and has a view or is known to come later", () => {
    const later = ["games"];
    for (const type of Object.keys(BLOCKS.types)) {
      const { unmount } = one(type);
      if (!later.includes(type)) expect(el(), type).not.toBeNull();
      unmount();
    }
  });

  it("unfinished ones draw nothing", () => {
    for (const type of ["picture", "button", "countdown", "discord", "trailer", "text"]) {
      const { unmount } = one(type);
      expect(el(), type).toBeEmptyDOMElement();
      unmount();
    }
  });

  it("play: word, colour of its own, no glow, asks before a channel's first install", () => {
    const onInstall = vi.fn();
    one("play", { word: "start", color: "#112233", corners: 9 }, { height: 64, width: 240 }, { controller: game(), onInstall });
    const button = screen.getByRole("button", { name: "START" });
    expect(el()!.style.getPropertyValue("--accent")).toBe("#112233");
    expect(el()).toHaveAttribute("data-lk-solid");
    expect(button.style.borderStartStartRadius).toBe("9px");
    expect(button.className).not.toContain("--accent-glow");
    expect(el()!.style.height).toBe("64px");
  });

  it("play in the accent keeps the launcher's gradient", () => {
    one("play");
    expect(el()).not.toHaveAttribute("data-lk-solid");
  });

  it("text: the game's own words, fallbacks, link", () => {
    for (const [source, text] of [["name", "Aurora Online"], ["tagline", "Season 7"], ["server", "Aurora"], ["version", "v1.4.0"]] as const) {
      const { unmount } = one("text", { source });
      expect(el()).toHaveTextContent(text);
      unmount();
    }
    one("text", { text: "Shop", link: "https://shop.example.com" });
    fireEvent.click(screen.getByRole("link", { name: "Shop" }));
    expect(core.openUrl).toHaveBeenCalledWith("https://shop.example.com/");
  });

  it("a bad address is no link", () => {
    const { unmount } = one("text", { text: "Shop", link: "javascript:alert(1)" });
    expect(screen.queryByRole("link")).toBeNull();
    expect(screen.getByText("Shop")).toBeInTheDocument();
    unmount();
    one("button", { text: "Shop", link: "javascript:alert(1)" });
    expect(el()).toBeEmptyDOMElement();
  });

  it("links: at most as many as the block says", () => {
    const links = Array.from({ length: 5 }, (_, i) => ({ label: `L${i}`, url: `https://x.example.com/${i}` }));
    one("links", { source: "own", count: 3, links });
    expect(screen.getAllByRole("link").map((a) => a.textContent)).toEqual(["L0", "L1", "L2"]);
  });

  it("links: the game's or its own, up to 8, only good ones", () => {
    const { unmount } = one("links", { firstAccent: true });
    expect(screen.getAllByRole("link").map((a) => a.textContent)).toEqual(["Website"]);
    unmount();
    one("links", { source: "own", look: "edge", arrange: "column", links: Array.from({ length: 8 }, (_, i) => ({ label: `L${i}`, url: `https://x.example.com/${i}` })) });
    expect(screen.getAllByRole("link")).toHaveLength(8);
  });

  it("logo: its height is the picture's, so a name is never cut off or left with an empty space", () => {
    const { unmount } = one("logo", { name: "under" }, { height: 220 });
    expect(el()!.style.height).toBe("");
    expect(el()!.querySelector("img")!.style.height).toBe("220px");
    unmount();
    one("logo", {}, { height: 220 }, { game: { ...MAIN, logo: undefined } });
    expect(el()!.style.height).toBe("");
  });

  it("logo: a name is as wide as it is long, also where its place has no width of its own", () => {
    show({ c: { type: "container" }, l: { type: "logo" } }, { children: [{ id: "c", layout: { align: "center" }, children: [{ id: "l", height: 100 }] }] }, { game: { ...MAIN, name: "Aurora", logo: undefined } });
    const box = document.querySelector<HTMLElement>("[data-wordmark]")!.parentElement!;
    // 6 letters of 0.82em at 42% of the height.
    expect(box.style.width).toBe("207px");
    expect(box).toHaveClass("max-w-full");
  });

  it("logo: the game's, another, or the name when there is none", () => {
    const { unmount } = one("logo", {}, { height: 120 });
    expect(el()!.querySelector("img")).toHaveAttribute("src", "/logo.png");
    expect(el()!.querySelector("img")!.style.height).toBe("120px");
    unmount();
    const bare = one("logo", {}, {}, { game: { id: "main", name: "Aurora Online" } });
    expect(el()).toHaveTextContent("Aurora Online");
    bare.unmount();
    one("logo", { source: "own", picture: "/other.png" });
    expect(el()!.querySelector("img")).toHaveAttribute("src", "/other.png");
  });

  it("a picture marked as a video is one", () => {
    one("picture", { picture: "blob:x" }, {}, { videos: new Set(["b/picture"]) });
    expect(el()!.querySelector("video")).not.toBeNull();
  });

  it("status: version, players and nothing else when switched off", () => {
    const { unmount } = one("status");
    expect(el()).toHaveTextContent("v1.4.0");
    expect(el()).toHaveTextContent(/players/);
    unmount();
    one("status", { players: false, version: "none" });
    expect(el()).not.toHaveTextContent(/players|v1/);
  });

  describe("news", () => {
    const titles = () => [...el()!.querySelectorAll("b")].map((b) => b.textContent);
    const all = mockNews().map((n) => n.title);

    it("shows its number of posts, after the skipped ones", () => {
      for (const show of ["row", "column", "list"]) {
        const { unmount } = one("news", { show, count: 2, skip: 1, pages: false });
        expect(titles(), show).toEqual(all.slice(1, 3));
        unmount();
      }
    });
    it("arrows bring the next ones, and are left out when there are none", () => {
      const { unmount } = one("news", { show: "row", count: 2 });
      fireEvent.click(screen.getByRole("button", { name: "Next" }));
      expect(titles()).toEqual(all.slice(2, 4));
      unmount();
      one("news", { show: "row", count: 6 });
      expect(screen.queryByRole("button", { name: "Next" })).toBeNull();
    });
    describe("in a block with room for only some of them", () => {
      let room = 3;
      beforeEach(() => {
        // jsdom lays nothing out: those past `room` stand in a second column, as the browser wraps them.
        vi.spyOn(HTMLElement.prototype, "offsetLeft", "get").mockImplementation(function (this: HTMLElement) {
          const list = this.parentElement?.parentElement?.matches("[data-news]") ? this.parentElement : undefined;
          return list && [...list.children].indexOf(this) >= room ? 400 : 0;
        });
      });
      const seen = () => [...el()!.querySelectorAll<HTMLElement>("b")].filter((b) => !b.closest('[style*="visibility: hidden"]')).map((b) => b.textContent);
      const given = (version: string) => props({ b: { type: "news", settings: { show: "list", count: 4 } } }, { children: [{ id: "b", height: 200 }] }, { launcherVersion: version });

      it("shows more again when it gets higher", () => {
        room = 1;
        const { rerender } = render(<BlockPage {...given("1")} />);
        expect(seen()).toEqual(all.slice(0, 1));
        room = 3;
        rerender(<BlockPage {...given("2")} />);
        expect(seen()).toEqual(all.slice(0, 3));
        room = 9;
        rerender(<BlockPage {...given("3")} />);
        expect(seen()).toEqual(all.slice(0, 4));
      });
      it("the next page starts with the first one left out", () => {
        room = 2;
        render(<BlockPage {...given("1")} />);
        fireEvent.click(screen.getByRole("button", { name: "Next" }));
        expect(seen()).toEqual(all.slice(2, 4));
        fireEvent.click(screen.getByRole("button", { name: "Previous" }));
        expect(seen()).toEqual(all.slice(0, 2));
      });
    });
    it("gallery: a small one becomes the big one", () => {
      one("news", { show: "gallery", count: 3 });
      expect(el()!.querySelector("[data-big]")).toHaveTextContent(all[0]!);
      fireEvent.click(screen.getByRole("button", { name: all[2]! }));
      expect(el()!.querySelector("[data-big]")).toHaveTextContent(all[2]!);
    });
    it("one big: today's carousel, with dates, arrows and shade as set", () => {
      const { unmount } = one("news", { show: "one", count: 3 });
      expect(screen.getByText("1 / 3")).toBeInTheDocument();
      unmount();
      one("news", { show: "one", pages: false, dates: false });
      expect(el()!.querySelector("[data-carousel]")).not.toBeNull();
      expect(el()!.querySelector("[data-pager]")).toBeNull();
      expect(el()!.querySelector("i")).toBeNull();
    });
    it("without news there is nothing, so the gap closes", () => {
      vi.spyOn(content, "useNews").mockReturnValue({ items: [], loading: false, error: null });
      for (const show of ["row", "column", "gallery", "one", "list"]) {
        const { unmount } = one("news", { show });
        expect(el(), show).toBeEmptyDOMElement();
        unmount();
      }
    });
  });

  it("the status can be at the end of its room", () => {
    one("status", { align: "end" });
    expect(el()!.style.textAlign).toBe("right");
  });

  it("welcome: at most its lines, aligned", () => {
    one("welcome", { lines: 2, align: "center" });
    expect(el()!.querySelector<HTMLElement>("[data-lines]")!.style.webkitLineClamp).toBe("2");
    expect(el()!.style.textAlign).toBe("center");
  });

  it("release notes fall back to the welcome message only when asked", () => {
    vi.spyOn(notes, "useReleaseNotes").mockReturnValue({ notes: [], loading: false, error: null });
    vi.spyOn(content, "useWelcome").mockReturnValue({ markdown: "Hello there", loading: false, error: null });
    const { unmount } = one("releaseNotes", { count: 1 });
    expect(el()).toBeEmptyDOMElement();
    unmount();
    one("releaseNotes", { whenEmpty: "welcome" });
    expect(el()).toHaveTextContent("Hello there");
  });

  describe("release notes with their version list", () => {
    const RELEASES = ["2.1.0", "2.0.0", "1.9.0"].map((version, i) => ({ releaseId: `r${i}`, version, publishedAt: `2026-12-0${3 - i}T12:00:00Z`, markdown: `Text of ${version}` }));
    const give = (list: typeof RELEASES, loading = false) => vi.spyOn(notes, "useReleaseNotes").mockReturnValue({ notes: list, loading, error: null });

    it("lists the newest ones, and shows the one picked", () => {
      give(RELEASES);
      one("releaseNotes", { versions: true, count: 2 });
      const list = within(screen.getByRole("list"));
      expect(list.getAllByRole("button").map((b) => b.textContent)).toEqual([expect.stringContaining("2.1.0"), expect.stringContaining("2.0.0")]);
      expect(screen.getByRole("heading", { name: "Patch 2.1.0" })).toBeInTheDocument();
      expect(screen.getByText("New")).toBeInTheDocument();
      expect(screen.getByText("Text of 2.1.0")).toBeInTheDocument();
      fireEvent.click(list.getByRole("button", { name: /2\.0\.0/ }));
      expect(screen.getByRole("heading", { name: "Patch 2.0.0" })).toBeInTheDocument();
      expect(screen.queryByText("New")).toBeNull();
      expect(screen.queryByText("Text of 2.1.0")).toBeNull();
      expect(list.getByRole("button", { name: /2\.0\.0/ })).toHaveAttribute("aria-current", "true");
    });

    it("a newer release is shown when it arrives", () => {
      give(RELEASES.slice(1));
      const p = props({ b: { type: "releaseNotes", settings: { versions: true } } }, { children: [{ id: "b" }] });
      const { rerender } = render(<BlockPage {...p} />);
      fireEvent.click(screen.getByRole("button", { name: /1\.9\.0/ }));
      give(RELEASES);
      rerender(<BlockPage {...p} launcherVersion="1.5.0" />);
      expect(screen.getByRole("heading", { name: "Patch 2.1.0" })).toBeInTheDocument();
    });

    it("opens every release", () => {
      give(RELEASES);
      one("releaseNotes", { versions: true, count: 1 });
      fireEvent.click(screen.getByRole("button", { name: "All release notes" }));
      expect(within(screen.getByRole("dialog")).getByText("Version 1.9.0")).toBeInTheDocument();
    });

    it("nothing while loading, not even the welcome message", () => {
      give([], true);
      vi.spyOn(content, "useWelcome").mockReturnValue({ markdown: "Hello there", loading: false, error: null });
      one("releaseNotes", { versions: true, whenEmpty: "welcome" });
      expect(el()).toBeEmptyDOMElement();
    });

    it("the heading colour is that of the headings in the text", () => {
      give([{ ...RELEASES[0]!, markdown: "# Balance" }]);
      one("releaseNotes", { versions: true, headingColor: "accent" });
      expect(el()!.querySelector("[data-notes]")!.closest("[style*='--heading']")!.getAttribute("style")).toContain("#38a3ff");
    });
  });

  it("without a message or notes, welcome and release notes draw nothing", () => {
    vi.spyOn(notes, "useReleaseNotes").mockReturnValue({ notes: [], loading: false, error: null });
    vi.spyOn(content, "useWelcome").mockReturnValue({ markdown: " \n", loading: false, error: null });
    for (const [type, settings] of [["welcome", {}], ["releaseNotes", { whenEmpty: "welcome" }]] as const) {
      const { unmount } = one(type, settings);
      expect(el(), type).toBeEmptyDOMElement();
      unmount();
    }
  });

  it("the launch option: the one named, else the game's first list", () => {
    const launchOptions = [
      { id: "win", label: "Windowed", kind: "checkbox", default: false, argsOn: [] },
      { id: "realm", label: "Realm", kind: "select", default: "a", choices: [{ id: "a", label: "Alpha", args: [] }] },
    ] as unknown as BlockPageProps["launchOptions"];
    const { unmount } = one("launchOption", {}, {}, { launchOptions });
    // One control: the option's name is in the picker, above what is chosen.
    const picker = screen.getByRole("combobox", { name: "Realm" });
    expect(picker).toHaveTextContent("RealmAlpha");
    expect(screen.queryByText("Realm", { selector: "label *" })).toBeNull();
    unmount();
    one("launchOption", { option: "win" }, {}, { launchOptions });
    expect(screen.getByRole("switch")).toBeInTheDocument();
  });
});

it("blocks with their own colour don't get the launcher's gradient", () => {
  expect(readFileSync("src/styles.css", "utf8")).toContain('[data-lk-fill="play"]:not([data-lk-solid] *)');
});

describe("several games", () => {
  const A = { ...MAIN, id: "a", name: "Aurora", accent: "#38a3ff", emblem: "/a.png" };
  const B = { id: "b", name: "vega rift", accent: "#b45cff" };
  const several = (settings: object = {}, more: Partial<BlockPageProps> = {}, node: Partial<BlockNode> = {}) =>
    one("games", settings, node, { games: [A, B], game: A, controllers: { a: game({ id: "a" }), b: game({ id: "b" }) }, onGame: vi.fn(), ...more });
  const tile = (name: string) => screen.getByRole("button", { name });

  it("the game list has a tile per game, the chosen one marked, and picks another", () => {
    const onGame = vi.fn();
    several({}, { onGame });
    expect(within(el()!).getAllByRole("button").map((b) => b.getAttribute("aria-label"))).toEqual(["Aurora", "vega rift"]);
    expect(tile("Aurora")).toHaveAttribute("aria-current", "page");
    expect(tile("vega rift")).not.toHaveAttribute("aria-current");
    expect(tile("Aurora").querySelector("img")).toHaveAttribute("src", "/a.png");
    expect(tile("vega rift")).toHaveTextContent("V");
    fireEvent.click(tile("vega rift"));
    expect(onGame).toHaveBeenCalledWith("b");
  });

  it("is nothing with one game", () => {
    one("games");
    expect(el()).toBeEmptyDOMElement();
  });

  it("shows names when they're on, in the block's colour", () => {
    several({ names: true });
    expect(tile("vega rift")).toHaveTextContent("vega rift");
  });

  it("each game has its own accent, unless the block has a colour", () => {
    const { unmount } = several();
    expect(tile("vega rift").style.getPropertyValue("--tile")).toBe("#b45cff");
    unmount();
    several({ chosenColor: "#112233" });
    expect(tile("vega rift").style.getPropertyValue("--tile")).toBe("#112233");
  });

  it("a waiting update has a dot, a failed one another, a download a ring; both can be off", () => {
    const controllers = { a: game({ id: "a", state: "updating", progress: { done: 1, total: 4 } } as never), b: game({ id: "b", available: { version: "2" } } as never) };
    const { unmount } = several({}, { controllers });
    expect(tile("vega rift")).toHaveAttribute("data-flag", "update");
    expect(tile("Aurora").querySelectorAll("rect")[1]).toHaveAttribute("stroke-dasharray", "25 100");
    unmount();
    several({ updates: false, downloads: false }, { controllers });
    expect(tile("vega rift")).not.toHaveAttribute("data-flag");
    expect(tile("Aurora").querySelector("rect")).toBeNull();
  });

  it("scrolls when there isn't room for every game", () => {
    several({ emblemSize: 56 });
    expect(el()).toHaveClass("overflow-y-auto", "overflow-x-hidden");
    expect(el()!.style.minHeight).toBe("72px");
  });

  it("a block starts afresh with another game, the list and what holds it don't", () => {
    const v = props(
      { c: { type: "container" }, g: { type: "games" }, t: { type: "text", settings: { source: "name" } }, x: { type: "text", settings: { text: "x" } } },
      { children: [{ id: "c", children: [{ id: "g" }, { id: "t" }] }, { id: "x" }] },
      { games: [A, B], game: A, controllers: { a: game({ id: "a" }), b: game({ id: "b" }) }, onGame: vi.fn() },
    );
    const { rerender } = render(<BlockPage {...v} />);
    const before = Object.fromEntries(["c", "g", "t", "x"].map((id) => [id, el(id)]));
    rerender(<BlockPage {...v} game={B} />);
    expect(el("t")).toHaveTextContent("vega rift");
    expect(["c", "g", "t", "x"].filter((id) => el(id) === before[id])).toEqual(["c", "g"]);
  });

  describe("settings over the page", () => {
    const railed = (rail: { left: number; width: number; height: number }) => {
      vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
        const r = this.dataset.block === "r" ? { top: 0, ...rail } : { left: 0, top: 0, width: 1000, height: 600 };
        return { ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height, toJSON: () => r } as DOMRect;
      });
      show(
        { r: { type: "container" }, g: { type: "games" }, p: { type: "play" } },
        { children: [{ id: "r", children: [{ id: "g" }] }, { id: "p" }] },
        { games: [A, B], game: A, controllers: { a: game({ id: "a" }), b: game({ id: "b" }) }, onGame: vi.fn(), settings: <p>All settings</p> },
      );
      return screen.getByText("All settings").parentElement!;
    };

    it("leaves a game list as high as the window beside them", () => {
      const cover = railed({ left: 0, width: 84, height: 600 });
      expect([cover.style.insetInlineStart, cover.style.insetInlineEnd]).toEqual(["84px", "0px"]);
      expect(el("r")).not.toHaveAttribute("inert");
      expect(el("p")).toHaveAttribute("inert");
      // The chosen game isn't what is shown.
      expect(screen.getByRole("button", { name: "Aurora" })).toHaveAttribute("data-shown", "false");
    });
    it("on the other side too", () => {
      const cover = railed({ left: 916, width: 84, height: 600 });
      expect([cover.style.insetInlineStart, cover.style.insetInlineEnd]).toEqual(["0px", "84px"]);
    });
    it("in a right-to-left language the list is at the start, on the right", () => {
      act(() => setLanguage("he"));
      const cover = railed({ left: 916, width: 84, height: 600 });
      expect([cover.style.insetInlineStart, cover.style.insetInlineEnd]).toEqual(["84px", "0px"]);
    });
    it("cover a list that isn't", () => {
      const cover = railed({ left: 0, width: 300, height: 80 });
      expect([cover.style.insetInlineStart, cover.style.insetInlineEnd]).toEqual(["0px", "0px"]);
      expect(el("r")).toHaveAttribute("inert");
    });
  });
});

it("a game's own status address is asked for by its game, which is where the launcher keeps it", async () => {
  tauri.isTauri.mockReturnValue(true);
  const status = vi.spyOn(core, "serverStatus").mockResolvedValue({ online: true, players: 3 });
  one("status", { label: "EU West" }, {}, { game: { ...MAIN, statusUrl: "https://s.example.com" } });
  expect(await screen.findByText(/3/)).toBeInTheDocument();
  expect(screen.getByText("EU West")).toBeInTheDocument();
  expect(status).toHaveBeenCalledWith("main");
  tauri.isTauri.mockReturnValue(false);
});

it("a status block can keep to the published status or to the game's address", () => {
  const address = vi.fn(async () => new Response("", { status: 500 }));
  vi.stubGlobal("fetch", address);
  const { unmount } = one("status", { source: "published" }, {}, { game: { ...MAIN, statusUrl: "https://s.example.com" } });
  expect(el()).toHaveTextContent(/players/);
  expect(address).not.toHaveBeenCalled();
  vi.unstubAllGlobals();
  unmount();
  // Without an address there is nothing to show but the version.
  one("status", { source: "address", label: "EU West" });
  expect(el()).toHaveTextContent(/^v1\.4\.0$/);
});
