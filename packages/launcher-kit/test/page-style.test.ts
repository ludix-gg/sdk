import { describe, expect, it } from "vitest";
import { BLOCKS } from "../src/blocks";
import { colorOf, frameStyle, freeStyle, givesWay, leastWidth, layoutStyle, placeStyle, shadeStyles, textSizes, type PageColors } from "../src/page/style";

const colors: PageColors = { accent: "#ff0000", background: "#000000", foreground: "#eeeeee", panel: "#111111", mutedForeground: "#888888", border: "#333333" };
const at = { protect: false, widget: undefined };

describe("colours", () => {
  it("are plain #rrggbb of the mode shown", () => {
    expect(colorOf("#ABCDEF", colors, "dark")).toBe("#ABCDEF");
    expect(colorOf("accent", colors, "dark")).toBe("#ff0000");
    expect(colorOf({ dark: "panel", light: "#ffffff" }, colors, "dark")).toBe("#111111");
    expect(colorOf({ dark: "panel", light: "#ffffff" }, colors, "light")).toBe("#ffffff");
  });
  it("words and anything else are no colour", () => {
    for (const v of ["auto", "none", undefined, "red;x:url(y)", { dark: "x" }]) expect(colorOf(v, colors, "dark")).toBeUndefined();
  });
});

describe("a place in a container", () => {
  it("in a row", () => {
    expect(placeStyle({ width: 200, height: "fill" }, { arrange: "row" }, at)).toMatchObject({ width: 200, flexGrow: 0, minWidth: 0, maxHeight: "100%", alignSelf: "stretch" });
    expect(placeStyle({ width: "fill" }, { arrange: "row" }, at)).toMatchObject({ flexGrow: 1, flexBasis: 0, minWidth: 0 });
    expect(placeStyle({ width: 200 }, { arrange: "row" }, { ...at, protect: true })).toMatchObject({ width: 200, flexShrink: 0 });
  });
  it("in a column", () => {
    expect(placeStyle({ height: 90, width: "fill", align: "end" }, {}, at)).toMatchObject({ height: 90, width: "100%", alignSelf: "flex-end", minHeight: 0, maxWidth: "100%" });
    expect(placeStyle({ height: "fill", maxWidth: 300 }, {}, at)).toMatchObject({ flexGrow: 1, flexBasis: 0, maxWidth: 300 });
  });
  it("in a grid, never wider than the grid", () => {
    expect(placeStyle({ span: 5 }, { arrange: "grid", columns: 3 }, at)).toMatchObject({ gridColumn: "span 3", minWidth: 0 });
  });
  it("widgets give way before texts, the last one first", () => {
    const shrink = (widget?: number) => placeStyle({}, {}, { protect: false, widget }).flexShrink as number;
    expect(shrink(0)).toBeGreaterThan(1000 * shrink());
    expect(shrink(1)).toBeGreaterThan(1000 * shrink(0));
    expect(Number.isFinite(Math.fround(shrink(49) * 50 * 760))).toBe(true);
  });
  it("then news, then texts, and a container with Play last", () => {
    const shrink = (more: object) => placeStyle({}, {}, { ...at, ...more }).flexShrink as number;
    expect(shrink({ widget: 0 })).toBeGreaterThan(1000 * shrink({ first: true }));
    expect(shrink({ first: true })).toBeGreaterThan(1000 * shrink({}));
    expect(shrink({})).toBeGreaterThan(1000 * shrink({ protect: true, holds: true }));
    expect(shrink({ protect: true, holds: true })).toBe(1); // less than 1 in all would not take up the whole difference
    expect(shrink({ protect: true })).toBe(0);
  });
  it("in a row: a long text gives way before a fixed width does, and a container only down to its Play", () => {
    const row = { arrange: "row" } as const;
    const shrink = (node: object, more: object = {}) => placeStyle(node, row, { ...at, ...more }).flexShrink as number;
    expect(shrink({ width: "auto" })).toBeGreaterThan(1000 * shrink({ width: 470 }));
    const holding = { protect: true, holds: true, least: 240 };
    expect(shrink({ width: "auto" }, holding)).toBeGreaterThan(1000 * shrink({ width: 470 }));
    expect(placeStyle({ width: "fill" }, row, { ...at, ...holding })).toMatchObject({ minWidth: 240, flexGrow: 1 });
    // Play itself, and a container of a set width holding it, stay as they are.
    expect(shrink({ width: "auto" }, { protect: true })).toBe(0);
    expect(shrink({ width: 300 }, holding)).toBe(0);
  });
  it("the least a container may shrink to: what Play in it takes, never a text's or a logo's length", () => {
    const blocks = { p: { type: "play" }, c: { type: "container" }, d: { type: "container" }, t: { type: "text" }, l: { type: "logo" }, s: { type: "space" } };
    const least = (n: object) => leastWidth({ id: "c", ...n }, blocks);
    expect(least({ children: [{ id: "t", width: 300 }, { id: "l" }] })).toBe(0);
    expect(least({ children: [{ id: "p", width: 240 }] })).toBe(240);
    expect(least({ children: [{ id: "p" }] })).toBe(120);
    expect(least({ padding: { top: 1, end: 10, bottom: 1, start: 20 }, layout: { arrange: "row", gap: 8 }, children: [{ id: "p", width: 100 }, { id: "s", width: 40 }, { id: "t" }] })).toBe(178);
    expect(least({ children: [{ id: "d", children: [{ id: "p", width: 90 }] }, { id: "p", width: 80 }, { id: "p", width: 500, free: { x: "end", y: "bottom" } }] })).toBe(90);
  });
  it("no room is kept for what may not be there: a channel picker without channels, a logo without a picture", () => {
    const blocks = { p: { type: "play" }, c: { type: "container" }, ch: { type: "channels" }, l: { type: "logo" } };
    const row = { arrange: "row", gap: 12 } as const;
    expect(leastWidth({ id: "c", layout: row, children: [{ id: "ch", width: 144 }, { id: "l", width: 300 }, { id: "p", width: 240 }] }, blocks)).toBe(240);
    expect(leastWidth({ id: "c", children: [{ id: "ch" }] }, blocks, { picker: true })).toBe(112);
  });
  it("a container keeps the room its game list and Settings button need", () => {
    const blocks = { c: { type: "container" }, g: { type: "games", settings: { emblemSize: 70 } }, s: { type: "settings" }, t: { type: "text" } };
    const rail = { id: "c", children: [{ id: "g" }, { id: "s" }, { id: "t" }] };
    expect(leastWidth(rail, blocks, { games: true })).toBe(86);
    expect(leastWidth({ id: "c", children: [{ id: "g", settings: { emblemSize: 100 } }] }, blocks, { games: true })).toBe(116);
    // One game shows no list.
    expect(leastWidth(rail, blocks)).toBe(32);
  });
  it("Play, and a container holding it, never gives way", () => {
    const blocks = { p: { type: "play" }, c: { type: "container" }, t: { type: "text" } };
    expect(givesWay({ id: "p" }, blocks)).toBe(false);
    expect(givesWay({ id: "c", children: [{ id: "c", children: [{ id: "p" }] }] }, blocks)).toBe(false);
    expect(givesWay({ id: "c", children: [{ id: "t" }] }, blocks)).toBe(true);
  });
});

it("a container's arrangement", () => {
  expect(layoutStyle({ arrange: "row", gap: { across: 8, down: 2 }, align: "center", justify: "between" })).toMatchObject({ display: "flex", flexDirection: "row", columnGap: 8, rowGap: 2, alignItems: "center", justifyContent: "space-between" });
  expect(layoutStyle({})).toMatchObject({ flexDirection: "column", rowGap: 12, alignItems: "stretch", justifyContent: "flex-start" });
  expect(layoutStyle({ arrange: "grid", columns: 4 })).toMatchObject({ display: "grid", gridTemplateColumns: "repeat(4, minmax(0, 1fr))" });
});

describe("free placement", () => {
  it("points inwards from its edge", () => {
    expect(freeStyle({ x: "end", y: "bottom", dx: 48, dy: 32 }, {}, false)).toMatchObject({ position: "absolute", right: 48, bottom: 32 });
    expect(freeStyle({ x: "start", y: "top" }, { width: "fill" }, false)).toMatchObject({ left: 0, top: 0, width: "100%", zIndex: 1 });
  });
  it("turns round right to left, unless it keeps its side", () => {
    expect(freeStyle({ x: "end", y: "top", dx: 5 }, {}, true)).toMatchObject({ left: 5 });
    expect(freeStyle({ x: "end", y: "top", dx: 5, keepSide: true }, {}, true)).toMatchObject({ right: 5 });
  });
  it("from the centre, towards the end and the bottom", () => {
    expect(freeStyle({ x: "center", y: "center", dx: 10, dy: 20 }, {}, false)).toMatchObject({ left: "50%", top: "50%", translate: "calc(-50% + 10px) calc(-50% + 20px)" });
    expect(freeStyle({ x: "center", y: "top", dx: 10 }, {}, true)).toMatchObject({ left: "50%", translate: "calc(-50% + -10px) 0px" });
  });
  it("the distance is part of its size", () => {
    expect(freeStyle({ x: "start", y: "bottom", dx: 48, dy: 20 }, { width: "fill", height: "fill" }, false)).toMatchObject({ width: "calc(100% - 48px)", height: "calc(100% - 20px)" });
    expect(freeStyle({ x: "center", y: "top", dx: -30 }, { maxWidth: 500 }, false)).toMatchObject({ width: "max-content", maxWidth: "min(500px, calc(100% - 60px))", maxHeight: "100%" });
    expect(freeStyle({ x: "end", y: "top", dx: -10 }, { width: "fill" }, false)).toMatchObject({ width: "100%" });
  });
  it("behind", () => expect(freeStyle({ x: "start", y: "top", layer: "behind" }, {}, false).zIndex).toBe(-1));
});

describe("the frame", () => {
  const frame = (s: object) => frameStyle(s, colors, "dark");
  it("is nothing until it is set: a block keeps its own look", () => {
    const defaults = Object.fromEntries(Object.entries(BLOCKS.frame).map(([k, f]) => [k, f.default]));
    expect(frame(defaults)).toEqual({});
  });
  it("sets each side and corner by the reading direction", () => {
    expect(frame({ background: "panel", backgroundOpacity: 50, borderWidth: { top: 1, end: 2, bottom: 3, start: 4 }, borderColor: "border", corners: { topStart: 1, topEnd: 2, bottomEnd: 3, bottomStart: 4 }, opacity: 80 })).toEqual({
      background: "rgb(17 17 17 / 0.5)", borderStyle: "solid", borderColor: "#333333", borderBlockStartWidth: 1, borderInlineEndWidth: 2, borderBlockEndWidth: 3, borderInlineStartWidth: 4,
      borderStartStartRadius: 1, borderStartEndRadius: 2, borderEndEndRadius: 3, borderEndStartRadius: 4, opacity: 0.8,
    });
  });
  it("none and 0 take the block's own away", () => {
    expect(frame({ background: "none", borderWidth: 0, corners: 0 })).toMatchObject({ background: "none", borderBlockStartWidth: 0, borderStartStartRadius: 0 });
  });
});

it("text sizes scale the kit's own", () => {
  expect(textSizes(24, 12)).toMatchObject({ fontSize: 24, "--text-xs": "24px", "--text-sm": "28px", "--text-xl": "40px" });
});

it("Hero's shades are 80 at its side and 90 at the bottom", () => {
  const [side, bottom] = shadeStyles({ shadeStart: 80, shadeBottom: 90 }, colors, "dark", false);
  expect(side).toBe("linear-gradient(to right, rgb(0 0 0 / 0.8), rgb(0 0 0 / 0.3) 45%, transparent)");
  expect(bottom).toBe("linear-gradient(to top, rgb(0 0 0 / 0.9), rgb(0 0 0 / 0.2) 35%, transparent)");
  const light = shadeStyles({ shadeStart: 80, shadeBottom: 90 }, { ...colors, background: "#f4f5f8" }, "light", true);
  expect(light).toEqual(["linear-gradient(to left, rgb(244 245 248 / 0.9), rgb(244 245 248 / 0.45) 45%, transparent)", "linear-gradient(to top, rgb(244 245 248 / 0.95), rgb(244 245 248 / 0.4) 35%, transparent)"]);
  expect(shadeStyles({}, colors, "dark", false)).toEqual([]);
});
