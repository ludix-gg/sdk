import * as React from "react";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { act, render, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { applyFont, applyTitleFont, FONTS, fontStack } from "../src/fonts";
import { applyPalette, applyTheme, effectiveTheme, paletteColours, paletteVar, useTheme } from "../src/look";
import { BackgroundMedia, mediaKind } from "../src/components/BackgroundMedia";
import { Splash, splashMs } from "../src/components/Splash";

const kit = join(__dirname, "..");

/** A controllable matchMedia: `set(query, matches)` flips one and fires its listeners. */
function fakeMatchMedia() {
  const state = new Map<string, boolean>();
  const listeners = new Map<string, Set<() => void>>();
  const mm = (q: string) => ({
    get matches() {
      return state.get(q) ?? false;
    },
    media: q,
    addEventListener: (_: string, l: () => void) => {
      if (!listeners.has(q)) listeners.set(q, new Set());
      listeners.get(q)!.add(l);
    },
    removeEventListener: (_: string, l: () => void) => listeners.get(q)?.delete(l),
  });
  vi.stubGlobal("matchMedia", mm);
  return {
    set(q: string, v: boolean) {
      state.set(q, v);
      for (const l of listeners.get(q) ?? []) l();
    },
    count: (q: string) => listeners.get(q)?.size ?? 0,
  };
}

const LIGHT = "(prefers-color-scheme: light)";
const REDUCED = "(prefers-reduced-motion: reduce)";

beforeEach(() => {
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.removeAttribute("style");
});
afterEach(() => {
  applyTheme("dark");
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("applyTheme", () => {
  it("sets dark or light, and dark for anything else", () => {
    fakeMatchMedia();
    expect(applyTheme("light")).toBe("light");
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(applyTheme("dark")).toBe("dark");
    expect(applyTheme(undefined)).toBe("dark");
    expect(applyTheme("sepia")).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
  });

  it("follows the computer live with system, and stops when replaced", () => {
    const mm = fakeMatchMedia();
    mm.set(LIGHT, true);
    const seen: string[] = [];
    expect(applyTheme("system", undefined, (t) => seen.push(t))).toBe("light");
    mm.set(LIGHT, false);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(seen).toEqual(["dark"]);
    applyTheme("light");
    expect(mm.count(LIGHT)).toBe(0);
    mm.set(LIGHT, false);
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("useTheme re-renders when system flips", () => {
    const mm = fakeMatchMedia();
    const { result } = renderHook(() => useTheme("system"));
    expect(result.current).toBe("dark");
    act(() => mm.set(LIGHT, true));
    expect(result.current).toBe("light");
    expect(effectiveTheme("system")).toBe("light");
  });
});

describe("applyPalette", () => {
  const option = {
    roles: [
      { id: "background", default: { dark: "#0b0d14", light: "#f4f5f8" } },
      { id: "mutedForeground", default: { dark: "#999999", light: "#555555" } },
      { id: "cardGlow", default: { dark: "#220044", light: "#ddccff" } },
    ],
  };

  it("names variables in kebab case", () => {
    expect(paletteVar("background")).toBe("--lk-background");
    expect(paletteVar("mutedForeground")).toBe("--lk-muted-foreground");
    expect(paletteVar("cardGlow")).toBe("--lk-card-glow");
  });

  it("uses the value's colours for the mode and defaults for the rest", () => {
    const value = { dark: { background: "#101010", cardGlow: "red" }, light: { background: "#fafafa" } };
    expect(paletteColours(option, value, "dark")).toEqual({ background: "#101010", mutedForeground: "#999999", cardGlow: "#220044" });
    expect(paletteColours(option, {}, "light")).toEqual({ background: "#f4f5f8", mutedForeground: "#555555", cardGlow: "#ddccff" });
    expect(paletteColours(option, "junk", "light").background).toBe("#f4f5f8");
    applyPalette(option, value, "light");
    const s = document.documentElement.style;
    expect(s.getPropertyValue("--lk-background")).toBe("#fafafa");
    expect(s.getPropertyValue("--lk-muted-foreground")).toBe("#555555");
  });

  it("resolves system through the computer's setting", () => {
    const mm = fakeMatchMedia();
    mm.set(LIGHT, true);
    applyPalette(option, undefined, "system");
    expect(document.documentElement.style.getPropertyValue("--lk-card-glow")).toBe("#ddccff");
  });
});

describe("fonts", () => {
  const css = readFileSync(join(kit, "src/styles.css"), "utf8");
  const pkg = (family: string) => family.toLowerCase().replace(/ /g, "-");

  it("bundles every catalogue font, with its Hebrew fallback", () => {
    expect(FONTS).toHaveLength(11);
    for (const f of FONTS) {
      expect(css, f.family).toMatch(new RegExp(`@fontsource/${pkg(f.family)}/latin-\\d+\\.css`));
      expect(css, f.hebrew).toMatch(new RegExp(`@fontsource/${pkg(f.hebrew)}/hebrew-\\d+\\.css`));
    }
  });

  it("ships a licence for every bundled font package, and only those", () => {
    const imported = [...new Set([...css.matchAll(/@fontsource\/([a-z0-9-]+)\//g)].map((m) => m[1]!))].sort();
    const licences = readdirSync(join(kit, "fonts/licenses")).map((f) => f.replace(/\.txt$/, "")).sort();
    expect(licences).toEqual(imported);
    const index = readFileSync(join(kit, "fonts/LICENSES.md"), "utf8");
    for (const p of imported) {
      expect(index).toContain(`@fontsource/${p}`);
      expect(readFileSync(join(kit, `fonts/licenses/${p}.txt`), "utf8")).toMatch(/SIL Open Font License/);
    }
  });

  it("sets the display and body fonts, with defaults for unknown ids", () => {
    const s = document.documentElement.style;
    applyFont("display", "elegant");
    expect(s.getPropertyValue("--lk-display")).toBe('"Playfair Display", "Frank Ruhl Libre", "Times New Roman", serif');
    applyFont("text", "heebo");
    expect(s.getPropertyValue("--lk-body")).toBe('"Heebo", "Inter", "Segoe UI", sans-serif');
    applyFont("text", "nope");
    expect(s.getPropertyValue("--lk-body")).toBe('"Inter", "Heebo", "Segoe UI", sans-serif');
    applyFont("display", 7);
    expect(s.getPropertyValue("--lk-display")).toContain('"Inter Tight"');
  });

  it("keeps titleFont's three ids and stacks", () => {
    for (const id of ["fantasy", "scifi", "modern"] as const) {
      applyTitleFont(id);
      const old = document.documentElement.style.getPropertyValue("--lk-display");
      applyFont("display", id);
      expect(document.documentElement.style.getPropertyValue("--lk-display")).toBe(old);
    }
    expect(fontStack(FONTS.find((f) => f.id === "pixel")!)).toBe('"Silkscreen", "Heebo", "Inter", "Segoe UI", sans-serif');
  });

  it("gives a font without Cyrillic a bundled one of its kind after the Hebrew face, and one with it none", () => {
    const stack = (id: string) => fontStack(FONTS.find((f) => f.id === id)!);
    expect(stack("fantasy")).toBe('"Cinzel", "Frank Ruhl Libre", "Source Serif 4", "Times New Roman", serif');
    expect(stack("scifi")).toBe('"Orbitron", "Heebo", "Inter", "Segoe UI", sans-serif');
    expect(stack("elegant")).toBe('"Playfair Display", "Frank Ruhl Libre", "Times New Roman", serif');
    expect(stack("nunito")).toBe('"Nunito", "Heebo", "Segoe UI", sans-serif');
  });
});

describe("BackgroundMedia", () => {
  it("tells videos from pictures by name", () => {
    expect(mediaKind("bg.mp4")).toBe("video");
    expect(mediaKind("/assets/bg.WEBM?v=2")).toBe("video");
    expect(mediaKind("bg.webp")).toBe("image");
  });

  it("plays a video muted, looped and inline", () => {
    fakeMatchMedia();
    const { container } = render(<BackgroundMedia src="/bg.mp4" />);
    const v = container.querySelector("video")!;
    expect(v.muted).toBe(true);
    expect(v).toHaveAttribute("playsinline");
    expect(v.loop).toBe(true);
    expect(v.autoplay).toBe(true);
    expect(v).not.toHaveAttribute("controls");
  });

  it("shows a still with reduced motion", () => {
    const mm = fakeMatchMedia();
    mm.set(REDUCED, true);
    const { container, rerender } = render(<BackgroundMedia src="/bg.webm" />);
    const v = container.querySelector("video")!;
    expect(v.autoplay).toBe(false);
    expect(v.loop).toBe(false);
    rerender(<BackgroundMedia src="/bg.webm" poster="/still.webp" />);
    expect(container.querySelector("video")).toBeNull();
    expect(container.querySelector("img")).toHaveAttribute("src", "/still.webp");
  });

  it("shows a picture, and nothing without a file", () => {
    const { container, rerender } = render(<BackgroundMedia src="/bg.webp" />);
    expect(container.querySelector("img")).toHaveAttribute("src", "/bg.webp");
    rerender(<BackgroundMedia src="" />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("Splash", () => {
  it("maps durations", () => {
    expect([splashMs("short"), splashMs("normal"), splashMs("long"), splashMs(undefined)]).toEqual([1000, 2000, 3000, 2000]);
  });

  it("stays for minMs and until ready, then fades out", () => {
    fakeMatchMedia();
    vi.useFakeTimers();
    const { container, rerender } = render(<Splash image="/splash.webp" background="#101820" minMs={1000} ready={false} />);
    const el = () => container.querySelector("[data-splash]");
    expect(el()).toHaveAttribute("data-splash", "shown");
    expect((el() as HTMLElement).style.background).toBe("rgb(16, 24, 32)");
    act(() => vi.advanceTimersByTime(1500));
    expect(el()).toHaveAttribute("data-splash", "shown");
    rerender(<Splash image="/splash.webp" minMs={1000} ready />);
    expect(el()).toHaveAttribute("data-splash", "leaving");
    act(() => vi.advanceTimersByTime(300));
    expect(el()).toBeNull();
  });

  it("is nothing without an image", () => {
    const { container } = render(<Splash image={undefined} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("review fixes", () => {
  it("tells a data: video from a data: picture", () => {
    expect(mediaKind("data:video/mp4;base64,AAAA")).toBe("video");
    expect(mediaKind("data:image/webp;base64,AAAA")).toBe("image");
    expect(mediaKind("blob:http://localhost/1")).toBe("image");
  });

  it("keeps each useTheme's listener when another hook or applyTheme goes", () => {
    const mm = fakeMatchMedia();
    const a = renderHook(() => useTheme("system"));
    const b = renderHook(() => useTheme("system"));
    expect(mm.count(LIGHT)).toBe(2);
    b.unmount();
    applyTheme("dark", document.createElement("div"));
    act(() => mm.set(LIGHT, true));
    expect(a.result.current).toBe("light");
    expect(document.documentElement.dataset.theme).toBe("light");
    a.unmount();
    expect(mm.count(LIGHT)).toBe(0);
  });

  it("puts the light defaults on any themed element", () => {
    const css = readFileSync(join(kit, "src/styles.css"), "utf8");
    expect(css).toMatch(/^\s+\[data-theme="light"\] \{/m);
  });
});

describe("start-up theme", () => {
  const css = readFileSync(join(kit, "src/styles.css"), "utf8");
  const block = (re: RegExp) => css.match(re)?.[1]?.replace(/\s+/g, " ").trim();

  it("paints a system theme light before the script runs, with the same light values", () => {
    const light = block(/\n {2}\[data-theme="light"\] \{([^}]*)\}/);
    const early = block(/@media \(prefers-color-scheme: light\) \{\s*\[data-theme="system"\] \{([^}]*)\}/);
    expect(light).toBeTruthy();
    expect(early).toBe(light);
  });

  it("keeps a page without data-theme dark, whatever the computer's setting (templates that never set one)", () => {
    expect(css).not.toMatch(/:not\(\[data-theme\]\)/);
    // Every light block is scoped to a data-theme value.
    for (const m of css.matchAll(/color-scheme: light;/g)) {
      const before = css.slice(0, m.index);
      expect(before.slice(before.lastIndexOf("{") - 40, before.lastIndexOf("{"))).toMatch(/\[data-theme="(light|system)"\]/);
    }
  });

  it("declares the light: variant once for every template", () => {
    expect(css).toContain('@custom-variant light (&:where([data-theme="light"], [data-theme="light"] *));');
  });

  it("useTheme sets data-theme before the browser paints (a layout effect)", () => {
    fakeMatchMedia();
    const seen: (string | undefined)[] = [];
    function Probe() {
      useTheme("light");
      return null;
    }
    function After() {
      React.useLayoutEffect(() => void seen.push(document.documentElement.dataset.theme));
      return null;
    }
    render(
      <>
        <Probe />
        <After />
      </>,
    );
    expect(seen).toEqual(["light"]);
  });
});
