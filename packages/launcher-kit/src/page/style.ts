import type { CSSProperties } from "react";
import { BLOCKS, type Block, type BlockLayout, type BlockNode, type BlockSize, type BlocksValue } from "../blocks";
import type { EffectiveTheme } from "../look";

// Turns the numbers and words of a `blocks` value into styles. The value was checked (`blocksProblems`); still, only
// numbers, known words and `#rrggbb` get through, never a text.

/** The launcher's colours in the mode shown, as `#rrggbb`. */
export type PageColors = Record<"accent" | "background" | "foreground" | "panel" | "mutedForeground" | "border", string>;

/** A block's (or the page's) settings with every default filled in. Their shapes are those of `blocks.json`. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type Settings = Record<string, any>;

const HEX = /^#[0-9a-fA-F]{6}$/;

/** `v` as `#rrggbb`; undefined for a word (`auto`, `none`) or no value. */
export function colorOf(v: unknown, colors: PageColors, theme: EffectiveTheme): string | undefined {
  const one = typeof v === "object" && v !== null ? (v as Record<string, unknown>)[theme] : v;
  if (typeof one !== "string") return undefined;
  if (HEX.test(one)) return one;
  return Object.hasOwn(colors, one) ? colors[one as keyof PageColors] : undefined;
}

/** `rgb(r g b / a)`, or the colour itself when `percent` is 100. */
export function fade(hex: string, percent: number): string {
  if (percent >= 100) return hex;
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  return `rgb(${r} ${g} ${b} / ${+(percent / 100).toFixed(3)})`;
}

const FLEX = { start: "flex-start", center: "center", end: "flex-end", stretch: "stretch", between: "space-between" } as const;
type Side = "top" | "end" | "bottom" | "start";

const sidesOf = (v: BlockNode["padding"]): Record<Side, number> => (typeof v === "object" ? v : { top: v ?? 0, end: v ?? 0, bottom: v ?? 0, start: v ?? 0 });

/** Padding by the reading direction; nothing for none, so a block with a padding of its own keeps it. */
export function paddingStyle(v: BlockNode["padding"]): CSSProperties {
  const p = sidesOf(v);
  if (!p.top && !p.end && !p.bottom && !p.start) return {};
  return { paddingBlockStart: p.top, paddingInlineEnd: p.end, paddingBlockEnd: p.bottom, paddingInlineStart: p.start };
}

/** How a container arranges its blocks. */
export function layoutStyle(layout: BlockLayout = {}): CSSProperties {
  const { arrange = "column", columns = 2, gap = 12, align = "stretch", justify = "start" } = layout;
  const [columnGap, rowGap] = typeof gap === "object" ? [gap.across, gap.down] : [gap, gap];
  if (arrange === "grid") {
    return { display: "grid", gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, columnGap, rowGap, justifyItems: align, alignContent: FLEX[justify] };
  }
  return { display: "flex", flexDirection: arrange, columnGap, rowGap, alignItems: FLEX[align], justifyContent: FLEX[justify] };
}

/** The blocks a window size places, each with that size's own settings on top of its own. */
export function placedBlocks(value: BlocksValue, size: BlockSize): Block[] {
  const blocks: Block[] = [];
  const visit = (nodes: BlockNode[] = []) =>
    nodes.forEach((n) => {
      const block = value.blocks[n.id];
      if (block) blocks.push({ ...block, settings: { ...block.settings, ...n.settings } });
      visit(n.children);
    });
  visit(value.sizes[size]?.titleBar?.children);
  visit(value.sizes[size]?.page.children);
  return blocks;
}

/** The types of the blocks one window size places, in its title bar and its page. */
export function placedTypes(value: BlocksValue, size: BlockSize): Set<string> {
  return new Set(placedBlocks(value, size).map((b) => b.type));
}

/** Blocks shown whole or not at all. */
const WIDGETS = new Set(["status", "countdown", "discord", "trailer", "playerCount", "launchOption"]);
export const isWidget = (type: string | undefined): boolean => type !== undefined && WIDGETS.has(type);

/** May the block get smaller when there isn't room for everything? Not Play and the like, or a container holding one. */
export function givesWay(node: BlockNode, blocks: BlocksValue["blocks"]): boolean {
  const type = blocks[node.id]?.type;
  if (type === undefined || type === "logo" || type === "space" || BLOCKS.types[type]?.everyGame) return false;
  return (node.children ?? []).every((c) => c.free !== undefined || givesWay(c, blocks));
}

/** Do live contents make it longer than its designer saw, and does showing less of it still make sense? */
export function givesWayFirst(node: BlockNode, blocks: BlocksValue["blocks"]): boolean {
  const type = blocks[node.id]?.type;
  return type === "news" || type === "releaseNotes" || type === "picture" || (node.children ?? []).some((c) => !c.free && givesWayFirst(c, blocks));
}

/** How many columns of a grid a block takes. */
export const spanOf = (span: number | undefined, columns: number): number => Math.min(span ?? 1, columns);

/** Room these need when they have no width of their own. */
export const LEAST_WIDTH: Record<string, number> = { play: 120, progress: 120, channels: 112, settings: 32 };

/** The room round the tiles of the game list: the ring and the glow of one stay whole. */
export const TILE_ROOM = 8;

/** The least width and height of the game list, which scrolls: one tile stays in sight. */
export const leastListSize = (emblemSize: unknown): number =>
  (typeof emblemSize === "number" ? emblemSize : (BLOCKS.types.games!.settings.emblemSize!.default as number)) + 2 * TILE_ROOM;

/**
 * The narrowest a container may get in a row: what the blocks in it that never give way take. A text or a logo asks
 * for nothing: it is cut short, or gets smaller. Nor do a channel picker and a game list that aren't there: `there` says
 * which are.
 */
export function leastWidth(node: BlockNode, blocks: BlocksValue["blocks"], there: { picker?: boolean; games?: boolean } = {}): number {
  if (node.free || givesWay(node, blocks)) return 0;
  const type = blocks[node.id]?.type;
  if (type === "logo" || (type === "channels" && !there.picker) || (type === "games" && !there.games)) return 0;
  if (typeof node.width === "number") return node.width;
  if (type === "games") return leastListSize(node.settings?.emblemSize ?? blocks[node.id]!.settings?.emblemSize);
  if (!node.children?.length) return LEAST_WIDTH[type ?? ""] ?? 0;
  const { arrange = "column", columns = 2, gap = 12 } = node.layout ?? {};
  const across = typeof gap === "object" ? gap.across : gap;
  const each = node.children.map((c) => leastWidth(c, blocks, there)).filter((w) => w > 0);
  const widest = Math.max(0, ...each);
  const inside =
    arrange === "row" ? each.reduce((a, b) => a + b, 0) + across * Math.max(0, each.length - 1) : arrange === "grid" ? widest * columns + across * (columns - 1) : widest;
  const p = sidesOf(node.padding);
  return inside + p.start + p.end;
}

export interface Giving {
  /** Never smaller than it wants to be. */
  protect: boolean;
  /** A container with something protected in it: it gets smaller last, down to what that needs (`useLeastHeight`). */
  holds?: boolean;
  /** `givesWayFirst`. */
  first?: boolean;
  /** Which widget of its container this is, from 0; undefined for another block. */
  widget: number | undefined;
  /** The `leastWidth` of a container, or of a block that takes the room left; undefined for others. */
  least?: number;
}

/**
 * How hard a block is squeezed when its container is too small. Each step is 100,000 times the one before, so what gives
 * way later loses no visible part of a pixel before what gives way earlier has nothing left: the widgets, the last one
 * first; then news, release notes and pictures; then texts; last a container with Play in it. (Browsers keep these as
 * 32-bit floats, hence the most.)
 */
const step = (n: number): number => 10 ** (5 * Math.min(n, 6));
const shrinkOf = ({ protect, holds, first, widget }: Giving): number =>
  protect ? (holds ? step(0) : 0) : widget !== undefined ? step(widget + 3) : step(first ? 2 : 1);

export type Place = Pick<BlockNode, "width" | "height" | "maxWidth" | "align" | "span">;

/** Where a block sits in its container, and how big it is. */
export function placeStyle(node: Place, layout: BlockLayout = {}, giving: Giving): CSSProperties {
  const { width = "auto", height = "auto", maxWidth = "none", align = "auto", span = 1 } = node;
  const { arrange = "column", columns = 2 } = layout;
  const most = maxWidth === "none" ? {} : { maxWidth };
  if (arrange === "grid") {
    return {
      gridColumn: `span ${spanOf(span, columns)}`,
      minWidth: 0,
      // A row of the grid gets as low as the lowest its blocks may be.
      ...(giving.protect ? {} : { minHeight: 0 }),
      ...(typeof width === "number" ? { width, maxWidth: "100%" } : {}),
      ...(width === "fill" ? { justifySelf: "stretch" } : align === "auto" ? {} : { justifySelf: align }),
      ...(height === "fill" ? { height: "100%" } : height === "auto" ? {} : { height }),
      ...most,
    };
  }
  const row = arrange === "row";
  const [main, cross] = row ? [width, height] : [height, width];
  const out: CSSProperties = { flexGrow: 0, flexShrink: shrinkOf(giving), flexBasis: "auto" };
  if (!giving.protect) out[row ? "minWidth" : "minHeight"] = 0;
  // In a row a set width holds, and what is as long as its text gives way first.
  if (row && typeof width === "number" && giving.holds) out.flexShrink = 0;
  if (row && typeof width !== "number" && (giving.least !== undefined || !giving.protect)) {
    out.flexShrink = Math.max(shrinkOf({ ...giving, protect: false }), step(3));
    out.minWidth = giving.least ?? 0;
  }
  if (row && typeof height !== "number" && (giving.holds || !giving.protect)) out.maxHeight = "100%";
  if (main === "fill") Object.assign(out, { flexGrow: 1, flexBasis: 0 });
  else if (main !== "auto") out[row ? "width" : "height"] = main;
  if (align !== "auto") out.alignSelf = FLEX[align];
  if (cross === "fill") Object.assign(out, row ? { alignSelf: "stretch" } : { width: "100%" });
  else if (cross !== "auto") out[row ? "height" : "width"] = cross;
  if (!row) out.maxWidth = "100%";
  return { ...out, ...most };
}

/** A free block's place: physical sides, turned round for a right-to-left language unless it keeps its side. */
export function freeStyle(free: NonNullable<BlockNode["free"]>, node: Place, rtl: boolean): CSSProperties {
  const { x, y, dx = 0, dy = 0, layer = "front", keepSide = false } = free;
  const { width = "auto", height = "auto", maxWidth = "none" } = node;
  const turned = rtl && !keepSide;
  // The room from its distance to the other side; around the middle, the same on both sides.
  const room = (from: number, centred: boolean) => {
    const less = centred ? 2 * Math.abs(from) : Math.max(0, from);
    return less ? `calc(100% - ${less}px)` : "100%";
  };
  const across = room(dx, x === "center");
  const down = room(dy, y === "center");
  const out: CSSProperties = {
    position: "absolute",
    zIndex: layer === "behind" ? -1 : 1,
    width: width === "fill" ? across : width === "auto" ? "max-content" : width,
    maxWidth: maxWidth === "none" ? across : `min(${maxWidth}px, ${across})`,
    ...(typeof height === "number" ? { height } : { maxHeight: down, ...(height === "fill" ? { height: down } : {}) }),
  };
  if (x === "center") out.left = "50%";
  else out[(x === "end") !== turned ? "right" : "left"] = dx;
  if (y === "center") out.top = "50%";
  else out[y] = dy;
  if (x === "center" || y === "center") {
    const aside = x === "center" ? `calc(-50% + ${turned ? -dx : dx}px)` : "0px";
    out.translate = `${aside} ${y === "center" ? `calc(-50% + ${dy}px)` : "0px"}`;
  }
  return out;
}

/** The block's own box: only what was set, so `auto` keeps the look the block has by itself. */
export function frameStyle(s: Settings, colors: PageColors, theme: EffectiveTheme): CSSProperties {
  const out: CSSProperties = {};
  const background = colorOf(s.background, colors, theme);
  if (background) out.background = fade(background, s.backgroundOpacity ?? 100);
  else if (s.background === "none") out.background = "none";
  if (s.borderWidth !== undefined && s.borderWidth !== "auto") {
    const w = sidesOf(s.borderWidth);
    Object.assign(out, {
      borderStyle: "solid",
      borderColor: colorOf(s.borderColor, colors, theme),
      borderBlockStartWidth: w.top,
      borderInlineEndWidth: w.end,
      borderBlockEndWidth: w.bottom,
      borderInlineStartWidth: w.start,
    });
  }
  if (s.corners !== undefined && s.corners !== "auto") {
    const c = s.corners;
    const [ss, se, ee, es] = typeof c === "object" ? [c.topStart, c.topEnd, c.bottomEnd, c.bottomStart] : [c, c, c, c];
    Object.assign(out, { borderStartStartRadius: ss, borderStartEndRadius: se, borderEndEndRadius: ee, borderEndStartRadius: es });
  }
  if (s.opacity !== undefined && s.opacity !== 100) out.opacity = s.opacity / 100;
  return out;
}

const SIZES = { xs: 12, sm: 14, base: 16, lg: 18, xl: 20, "2xl": 24, "3xl": 30 };

/** Text at `size` where the kit's own component has `base`: its smaller and larger texts keep their proportion. */
export function textSizes(size: number, base: number): CSSProperties {
  const vars = Object.entries(SIZES).map(([name, px]) => [`--text-${name}`, `${+((px * size) / base).toFixed(2)}px`]);
  return { fontSize: size, ...Object.fromEntries(vars) };
}

/**
 * The page's shades, one gradient per side that has one: black in dark mode, the launcher's background in light mode,
 * where they are a little stronger. The curve is Hero's.
 */
export function shadeStyles(s: Settings, colors: PageColors, theme: EffectiveTheme, rtl: boolean): string[] {
  const dark = theme === "dark";
  const colour = dark ? "#000000" : colors.background;
  const [start, end] = rtl ? ["right", "left"] : ["left", "right"];
  const shade = (strength: number | undefined, to: string, side: boolean) => {
    if (!strength) return [];
    const near = Math.min(100, Math.round(strength * (dark ? 1 : side ? 1.125 : 1.055)));
    const middle = Math.round(strength * (side ? (dark ? 0.375 : 0.5625) : dark ? 0.2222 : 0.4444));
    return [`linear-gradient(to ${to}, ${fade(colour, near)}, ${fade(colour, middle)} ${side ? 45 : 35}%, transparent)`];
  };
  return [...shade(s.shadeStart, end, true), ...shade(s.shadeEnd, start, true), ...shade(s.shadeTop, "bottom", false), ...shade(s.shadeBottom, "top", false)];
}

/** A block type's settings: its defaults, then the block's own, then those of this window size. */
export function filledSettings(fields: Record<string, { default?: unknown }>, ...given: (Record<string, unknown> | undefined)[]): Settings {
  return Object.assign(Object.fromEntries(Object.entries(fields).map(([k, f]) => [k, f.default])), ...given);
}

