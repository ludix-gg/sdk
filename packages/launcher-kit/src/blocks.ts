// A `blocks` option value: the launcher as blocks, their settings, and where each one sits in every window size. What
// exists and every limit is data, `spec/blocks.json`. The twin of `crates/spec/src/template/blocks.rs`, with the same
// paths and messages; shared cases in `spec/vectors/blocks.json`.
import data from "../../../spec/blocks.json";
import { fieldProblem, FONT_IDS } from "./check-custom";
import { codePointLength } from "./pattern";

type CheckError = { path: string; message: string };

/** One setting or placement value, as `blocks.json` describes it. */
export interface FieldSpec {
  type:
    | "text" | "number" | "choice" | "bool" | "color" | "font" | "link" | "https" | "date" | "discordInvite"
    | "discordServer" | "launchOption" | "image" | "media" | "list";
  label: string;
  /** What a missing value means; without it, nothing. */
  default?: unknown;
  required?: boolean;
  /** number: the limits; text: the most characters; list: the most entries. */
  min?: number;
  max?: number;
  unit?: string;
  /** number: a value may also be an object with a number for every one of these. */
  parts?: string[];
  /** number, color: plain words the value may be instead. */
  words?: string[];
  choices?: { id: string; label: string }[];
  /** text: may have more than one line. */
  lines?: boolean;
  /** list: the fields of an entry. */
  item?: Record<string, FieldSpec>;
  formats?: string[];
  maxBytes?: number;
  maxWidth?: number;
  maxHeight?: number;
}
type Fields = Record<string, FieldSpec>;

export interface BlockType {
  label: string;
  /** Holds other blocks. */
  container?: boolean;
  /** Most of them in a launcher. */
  max?: number;
  /** Always shows for every game: it can't have `games`, nor can a container that holds it. */
  everyGame?: boolean;
  /** May sit in the title bar. */
  titleBar?: boolean;
  /** False: without the common `frame` settings. */
  frame?: boolean;
  /** Frame settings it doesn't have. */
  without?: string[];
  settings: Fields;
  /** Placement values of its own, next to the common ones. */
  placement?: Fields;
}

export interface BlocksSpec {
  limits: { blocks: number; depth: number; children: number; name: number; bytes: number; nesting: number };
  sizes: string[];
  /** The arrangement each `windowSize` choice is built from. */
  windowSizes: Record<string, string>;
  /** The window of each `windowSize` choice, in CSS pixels, and per arrangement what the owner may make it instead. */
  windowDefaults: Record<string, { width: number; height: number }>;
  windows: Record<string, Fields>;
  /** The launcher's own colours and fonts, which a colour or font may name. */
  colors: { id: string; label: string }[];
  fonts: { id: string; label: string }[];
  page: Fields;
  area: Fields;
  layout: Fields;
  placement: Fields;
  free: Fields;
  frame: Fields;
  types: Record<string, BlockType>;
}

/** `spec/blocks.json`: every block there is, its settings, limits, labels and defaults. */
export const BLOCKS = data as unknown as BlocksSpec;

export type BlockSize = "large" | "compact" | "mini";

/** `#rrggbb` or one of the launcher's colours (or a word the setting allows), or one of them for dark and one for light. */
export type BlockColor = string | { dark: string; light: string };

export interface Block {
  type: string;
  /** The owner's own name for it; players never see it. */
  name?: string;
  /** Shown only for these games; missing: for every game. */
  games?: string[];
  settings?: Record<string, unknown>;
}

export interface BlockLayout {
  arrange?: "row" | "column" | "grid";
  columns?: number;
  gap?: number | { across: number; down: number };
  align?: "start" | "center" | "end" | "stretch";
  justify?: "start" | "center" | "end" | "between";
}

type Sides = number | { top: number; end: number; bottom: number; start: number };

/** A block placed in one window size. */
export interface BlockNode {
  id: string;
  width?: number | "auto" | "fill";
  height?: number | "auto" | "fill";
  maxWidth?: number | "none";
  align?: "auto" | "start" | "center" | "end" | "stretch";
  span?: number;
  padding?: Sides;
  textSize?: number;
  /** Replace the block's own settings in this size; not its pictures. */
  settings?: Record<string, unknown>;
  free?: {
    x: "start" | "center" | "end";
    y: "top" | "center" | "bottom";
    dx?: number;
    dy?: number;
    layer?: "front" | "behind";
    overlap?: boolean;
    keepSide?: boolean;
  };
  /** Containers only. */
  layout?: BlockLayout;
  children?: BlockNode[];
}

/** The page, or the title bar next to the window buttons. */
export interface BlockArea {
  layout?: BlockLayout;
  padding?: Sides;
  background?: BlockColor;
  backgroundOpacity?: number;
  children?: BlockNode[];
}

export interface BlocksValue {
  /** The arrangement it started from. */
  start: string;
  settings?: Record<string, unknown>;
  blocks: Record<string, Block>;
  sizes: Partial<Record<BlockSize, BlockArrangement>>;
}

export interface BlockArrangement {
  /** The owner's window, in CSS pixels, within `BLOCKS.windows`; what isn't set is as usual for the `windowSize`. */
  window?: { width?: number; height?: number };
  /** The page runs up behind the title bar. */
  behindTitleBar?: boolean;
  /** Replace the page's own settings in this size. */
  settings?: Record<string, unknown>;
  titleBar?: BlockArea;
  page: BlockArea;
}

/** The window a page of blocks opens in with this `windowSize`: the owner's own size, or the usual one. */
export function windowOf(page: unknown, windowSize: unknown): { width: number; height: number } {
  const id = typeof windowSize === "string" && Object.hasOwn(BLOCKS.windowSizes, windowSize) ? windowSize : "standard";
  const mine = (page as BlocksValue | undefined)?.sizes?.[BLOCKS.windowSizes[id] as BlockSize]?.window;
  return { ...BLOCKS.windowDefaults[id]!, ...mine };
}

/** Why a picture (an `image` or `media` setting) can't be used, or undefined. */
export type PictureCheck = (value: unknown, field: FieldSpec) => string | undefined;

export interface BlocksContext {
  /** The launcher's game ids, when known. */
  gameIds?: readonly string[];
  /** The arrangement that is built: it must be there, with everything a player needs. */
  size?: string;
  image: PictureCheck;
}

type Obj = Record<string, unknown>;

const MAX_GAMES = 20;
const ID = /^[a-z][a-z0-9-]{0,31}$/;
const COLOR = /^#[0-9a-fA-F]{6}$/;
const MAX_LINK = 2048;
const REQUIRED = "required value missing";
const COLOR_IDS = new Set(BLOCKS.colors.map((c) => c.id));
const FONTS = new Set([...FONT_IDS, ...BLOCKS.fonts.map((f) => f.id)]);

const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
const token = (s: string) => s.replace(/~/g, "~0").replace(/\//g, "~1");
/** `o`'s own `key`, or undefined: a value may use any name, `constructor` too. */
const own = <T>(o: Record<string, T>, key: unknown): T | undefined =>
  typeof key === "string" && Object.hasOwn(o, key) ? o[key] : undefined;
/** The keys that hold something, in one order whatever the value's. */
const keysOf = (o: Obj) => Object.keys(o).filter((k) => o[k] !== undefined).sort();

function unknownFields(out: CheckError[], o: Obj, path: string, known: readonly string[]) {
  for (const k of keysOf(o)) if (!known.includes(k)) out.push({ path: `${path}/${token(k)}`, message: "unknown field" });
}

const isWhole = (v: unknown, f: FieldSpec) => Number.isInteger(v) && (v as number) >= f.min! && (v as number) <= f.max!;

function checkNumber(out: CheckError[], v: unknown, f: FieldSpec, path: string) {
  if (isWhole(v, f) || (typeof v === "string" && f.words?.includes(v))) return;
  const number = `a whole number from ${f.min} to ${f.max}`;
  const { parts } = f;
  if (parts && isObj(v) && keysOf(v).length === parts.length && parts.every((p) => own(v, p) !== undefined)) {
    for (const p of parts) if (!isWhole(v[p], f)) out.push({ path: `${path}/${p}`, message: `must be ${number}` });
    return;
  }
  const each = parts ? `, or one for each of ${parts.join(", ")}` : "";
  out.push({ path, message: `must be ${wordsOr(f)}${number}${each}` });
}

const wordsOr = (f: FieldSpec) => {
  if (!f.words?.length) return "";
  return f.type === "color" ? f.words.map((w) => `${w}, `).join("") : `${f.words.join(", ")} or `;
};

function isBlockColor(v: unknown, f: FieldSpec) {
  const one = (c: unknown) => typeof c === "string" && (COLOR.test(c) || COLOR_IDS.has(c));
  if (typeof v === "string") return one(v) || !!f.words?.includes(v);
  return isObj(v) && keysOf(v).length === 2 && one(own(v, "dark")) && one(own(v, "light"));
}

/** What is wrong with one value whose problems all sit at its own path. */
function valueProblem(v: unknown, f: FieldSpec, image: PictureCheck): string | undefined {
  switch (f.type) {
    case "text":
      return fieldProblem({ text: f.max! }, v, false);
    case "choice":
      return f.choices!.some((c) => c.id === v) ? undefined : "must be one of the choices";
    case "bool":
      return fieldProblem("bool", v, false);
    case "color":
      return isBlockColor(v, f) ? undefined : `must be ${wordsOr(f)}a #rrggbb colour, a launcher colour or {dark, light}`;
    case "font":
      return typeof v === "string" && FONTS.has(v) ? undefined : "unknown font";
    case "link":
      // A missing or wrong address only leaves the link out of the launcher, so it is not refused here.
      return typeof v === "string" && codePointLength(v) <= MAX_LINK ? undefined : `must be a link of at most ${MAX_LINK} characters`;
    // An emptied field is one that isn't filled in yet, not a wrong one.
    case "https":
      return v === "" ? undefined : fieldProblem("https", v, false);
    case "date":
      return v === "" ? undefined : fieldProblem("at", v, false);
    case "discordInvite":
      return v === "" ? undefined : fieldProblem("invite", v, false);
    case "discordServer":
      return v === "" ? undefined : fieldProblem("serverId", v, false);
    case "launchOption":
      return typeof v === "string" && ID.test(v) ? undefined : "must be the id of a launch option";
    case "image":
    case "media":
      return image(v, f);
  }
  return undefined;
}

function checkField(out: CheckError[], v: unknown, f: FieldSpec, path: string, image: PictureCheck) {
  if (f.type === "number") {
    checkNumber(out, v, f, path);
  } else if (f.type === "list") {
    if (!Array.isArray(v)) {
      out.push({ path, message: "must be a list" });
      return;
    }
    if (v.length > f.max!) out.push({ path, message: `at most ${f.max} entries allowed` });
    v.slice(0, f.max).forEach((entry, i) => checkObject(out, entry, f.item!, `${path}/${i}`, image));
  } else {
    const message = valueProblem(v, f, image);
    if (message) out.push({ path, message });
  }
}

/** The fields of `o` that `fields` describes; unknown ones are the caller's. */
function checkFields(out: CheckError[], o: Obj, fields: Fields, path: string, image: PictureCheck) {
  for (const [key, f] of Object.entries(fields)) {
    const v = own(o, key);
    if (v !== undefined) checkField(out, v, f, `${path}/${key}`, image);
    else if (f.required) out.push({ path: `${path}/${key}`, message: REQUIRED });
  }
}

/** `value` as an object of exactly `fields`. */
function checkObject(out: CheckError[], value: unknown, fields: Fields, path: string, image: PictureCheck) {
  if (!isObj(value)) {
    out.push({ path, message: "must be an object" });
    return;
  }
  unknownFields(out, value, path, Object.keys(fields));
  checkFields(out, value, fields, path, image);
}

/** What is wrong with `value` as an object of `fields`, under `path`. */
export function fieldProblems(value: unknown, fields: Fields, path: string, image: PictureCheck): CheckError[] {
  const out: CheckError[] = [];
  checkObject(out, value, fields, path, image);
  return out;
}

/** Every setting of a block type: the common frame's, then its own. */
export function settingsOf(type: BlockType): Fields {
  if (type.frame === false) return type.settings;
  const frame = Object.entries(BLOCKS.frame).filter(([key]) => !type.without?.includes(key));
  return { ...Object.fromEntries(frame), ...type.settings };
}

/** A block's settings in one window size: any of its own but the pictures, which stay the same. */
function checkSizeSettings(out: CheckError[], settings: unknown, type: BlockType, path: string, image: PictureCheck) {
  if (!isObj(settings)) {
    out.push({ path, message: "must be an object" });
    return;
  }
  const all = Object.entries(settingsOf(type));
  const isPicture = (f: FieldSpec) => f.type === "image" || f.type === "media";
  unknownFields(out, settings, path, all.map(([key]) => key));
  for (const [key, f] of all) {
    if (isPicture(f) && own(settings, key) !== undefined) out.push({ path: `${path}/${key}`, message: "is the same in every window size" });
  }
  checkFields(out, settings, Object.fromEntries(all.filter(([, f]) => !isPicture(f))), path, image);
}

/** One walk through the arrangement of a window size. */
interface Walk {
  /** Every block of the launcher with its type. */
  types: Map<string, BlockType>;
  placed: Set<string>;
  /** Containers that hold a block which shows for every game, in any size. */
  holds: Set<string>;
  image: PictureCheck;
}

function checkLayout(out: CheckError[], o: Obj, path: string, walk: Walk, inTitleBar: boolean, parents: string[]) {
  const layout = own(o, "layout");
  if (layout !== undefined) checkObject(out, layout, BLOCKS.layout, `${path}/layout`, walk.image);
  const children = own(o, "children");
  if (children === undefined) return;
  if (!Array.isArray(children)) {
    out.push({ path: `${path}/children`, message: "must be a list of blocks" });
    return;
  }
  const max = BLOCKS.limits.children;
  if (children.length > max) out.push({ path: `${path}/children`, message: `at most ${max} blocks here` });
  children.slice(0, max).forEach((c, i) => checkNode(out, c, `${path}/children/${i}`, walk, inTitleBar, parents));
}

function checkNode(out: CheckError[], node: unknown, path: string, walk: Walk, inTitleBar: boolean, parents: string[]) {
  if (!isObj(node)) {
    out.push({ path, message: "must be an object" });
    return;
  }
  const id = own(node, "id");
  const type = typeof id === "string" ? walk.types.get(id) : undefined;
  if (typeof id !== "string" || !type) {
    out.push({ path: `${path}/id`, message: id === undefined ? REQUIRED : "not a block of this launcher" });
    return;
  }
  if (walk.placed.has(id)) {
    out.push({ path: `${path}/id`, message: "is placed twice" });
    return;
  }
  walk.placed.add(id);
  if (type.everyGame) for (const p of parents) walk.holds.add(p);
  if (type.container && parents.length >= BLOCKS.limits.depth) {
    out.push({ path, message: `containers can be at most ${BLOCKS.limits.depth} deep` });
    return;
  }
  if (inTitleBar && !type.titleBar) out.push({ path: `${path}/id`, message: "doesn't fit in the title bar" });
  const fields = { ...BLOCKS.placement, ...type.placement };
  unknownFields(out, node, path, ["id", "settings", "free", "layout", "children", ...Object.keys(fields)]);
  checkFields(out, node, fields, path, walk.image);
  const settings = own(node, "settings");
  if (settings !== undefined) checkSizeSettings(out, settings, type, `${path}/settings`, walk.image);
  const free = own(node, "free");
  if (free !== undefined) {
    if (inTitleBar) out.push({ path: `${path}/free`, message: "can't be placed freely in the title bar" });
    else checkObject(out, free, BLOCKS.free, `${path}/free`, walk.image);
  }
  if (type.container) {
    checkLayout(out, node, path, walk, inTitleBar, [...parents, id]);
    return;
  }
  if (own(node, "layout") !== undefined) out.push({ path: `${path}/layout`, message: "only a container has a layout" });
  if (own(node, "children") !== undefined) out.push({ path: `${path}/children`, message: "only a container holds blocks" });
}

function checkArea(out: CheckError[], area: unknown, path: string, walk: Walk, inTitleBar: boolean) {
  if (!isObj(area)) {
    out.push({ path, message: "must be an object" });
    return;
  }
  unknownFields(out, area, path, ["layout", "children", ...Object.keys(BLOCKS.area)]);
  checkFields(out, area, BLOCKS.area, path, walk.image);
  checkLayout(out, area, path, walk, inTitleBar, []);
}

function checkSize(out: CheckError[], id: string, size: unknown, path: string, walk: Walk) {
  if (!isObj(size)) {
    out.push({ path, message: "must be an object" });
    return;
  }
  unknownFields(out, size, path, ["window", "behindTitleBar", "settings", "titleBar", "page"]);
  const window = own(size, "window");
  if (window !== undefined) checkObject(out, window, BLOCKS.windows[id]!, `${path}/window`, walk.image);
  const behind = own(size, "behindTitleBar");
  if (behind !== undefined && typeof behind !== "boolean") out.push({ path: `${path}/behindTitleBar`, message: "must be a boolean" });
  const settings = own(size, "settings");
  if (settings !== undefined) checkObject(out, settings, BLOCKS.page, `${path}/settings`, walk.image);
  const titleBar = own(size, "titleBar");
  if (titleBar !== undefined) checkArea(out, titleBar, `${path}/titleBar`, walk, true);
  const page = own(size, "page");
  if (page === undefined) out.push({ path: `${path}/page`, message: REQUIRED });
  else checkArea(out, page, `${path}/page`, walk, false);
}

function checkShownFor(out: CheckError[], games: unknown, type: BlockType | undefined, path: string, ids?: readonly string[]) {
  if (type?.everyGame) {
    out.push({ path, message: "this block shows for every game" });
    return;
  }
  if (!Array.isArray(games)) {
    out.push({ path, message: "must be a list of games" });
    return;
  }
  if (games.length === 0) out.push({ path, message: "needs at least one game" });
  if (games.length > MAX_GAMES) out.push({ path, message: `at most ${MAX_GAMES} games` });
  const seen = new Set<string>();
  games.slice(0, MAX_GAMES).forEach((g: unknown, i) => {
    let message: string | undefined;
    if (typeof g !== "string" || !ID.test(g)) message = "not a valid game id";
    else if (ids && !ids.includes(g)) message = "not a game of this launcher";
    else if (seen.has(g)) message = "is listed twice";
    else seen.add(g);
    if (message) out.push({ path: `${path}/${i}`, message });
  });
}

/** Checks every block and gives those of a known type. */
function checkBlocks(out: CheckError[], blocks: Obj, path: string, ctx: BlocksContext): Map<string, BlockType> {
  const { limits, types } = BLOCKS;
  const ids = keysOf(blocks);
  if (ids.length > limits.blocks) out.push({ path, message: `at most ${limits.blocks} blocks` });
  const known = new Map<string, BlockType>();
  for (const id of ids) {
    const p = `${path}/${token(id)}`;
    const block = blocks[id];
    if (!ID.test(id)) {
      out.push({ path: p, message: "not a valid block id" });
      continue;
    }
    if (!isObj(block)) {
      out.push({ path: p, message: "must be an object" });
      continue;
    }
    unknownFields(out, block, p, ["type", "name", "games", "settings"]);
    const typeId = own(block, "type");
    const type = own(types, typeId);
    if (type) known.set(id, type);
    else out.push({ path: `${p}/type`, message: typeId === undefined ? REQUIRED : "unknown block type" });
    const name = own(block, "name");
    const nameProblem = name === undefined ? undefined : fieldProblem({ text: limits.name }, name, false);
    if (nameProblem) out.push({ path: `${p}/name`, message: nameProblem });
    const games = own(block, "games");
    if (games !== undefined) checkShownFor(out, games, type, `${p}/games`, ctx.gameIds);
    const settings = own(block, "settings");
    if (type && settings !== undefined) checkObject(out, settings, settingsOf(type), `${p}/settings`, ctx.image);
  }
  for (const type of Object.values(types)) {
    if (type.max !== undefined && [...known.values()].filter((t) => t === type).length > type.max) {
      out.push({ path, message: `at most ${type.max} ${type.label}` });
    }
  }
  return known;
}

/** Whether objects and lists in `v` sit in one another more than `levels` deep. */
function isDeeper(v: unknown, levels: number): boolean {
  if (typeof v !== "object" || v === null) return false;
  return levels === 0 || Object.values(v).some((x) => isDeeper(x, levels - 1));
}

/** What is wrong with `value` as a `blocks` value, reported under `base` (`/values/page`); empty when it is good. */
export function blocksProblems(value: unknown, base: string, ctx: BlocksContext): CheckError[] {
  if (!isObj(value)) return [{ path: base, message: "must be an object of blocks" }];
  // Before anything that walks the whole value.
  if (isDeeper(value, BLOCKS.limits.nesting)) return [{ path: base, message: "is nested too deeply" }];
  // In a preview a picture may be its own bytes (a data: URL); it has its own limit. In a build it is a file's name.
  const json = JSON.stringify(value, (_, v: unknown) => (typeof v === "string" && v.startsWith("data:") ? "" : v));
  if (new TextEncoder().encode(json).length > BLOCKS.limits.bytes) {
    return [{ path: base, message: `is larger than ${BLOCKS.limits.bytes / 1024} KB` }];
  }
  const out: CheckError[] = [];
  unknownFields(out, value, base, ["start", "settings", "blocks", "sizes"]);
  const start = own(value, "start");
  if (start === undefined) out.push({ path: `${base}/start`, message: REQUIRED });
  else if (typeof start !== "string" || !ID.test(start)) out.push({ path: `${base}/start`, message: "must be an id" });
  const settings = own(value, "settings");
  if (settings !== undefined) checkObject(out, settings, BLOCKS.page, `${base}/settings`, ctx.image);

  let types = new Map<string, BlockType>();
  const blocks = own(value, "blocks");
  if (blocks === undefined) out.push({ path: `${base}/blocks`, message: REQUIRED });
  else if (!isObj(blocks)) out.push({ path: `${base}/blocks`, message: "must be an object of blocks" });
  else types = checkBlocks(out, blocks, `${base}/blocks`, ctx);

  const holds = new Set<string>();
  const sizes = own(value, "sizes");
  if (sizes === undefined) out.push({ path: `${base}/sizes`, message: REQUIRED });
  else if (!isObj(sizes)) out.push({ path: `${base}/sizes`, message: "must be an object of window sizes" });
  else {
    for (const key of keysOf(sizes)) {
      const p = `${base}/sizes/${token(key)}`;
      if (!BLOCKS.sizes.includes(key)) {
        out.push({ path: p, message: "unknown window size" });
        continue;
      }
      const walk: Walk = { types, placed: new Set(), holds, image: ctx.image };
      const before = out.length;
      checkSize(out, key, sizes[key], p, walk);
      // What a player needs is judged only once the size is otherwise right: a broken part may hold it.
      if (key !== ctx.size || out.length > before) continue;
      const has = (id: string) => [...walk.placed].some((b) => types.get(b) === BLOCKS.types[id]);
      if (!has("play")) out.push({ path: p, message: "needs a Play button" });
      if ((ctx.gameIds?.length ?? 0) > 1 && !has("games")) {
        out.push({ path: p, message: "needs a Game list: the launcher has several games" });
      }
    }
    if (ctx.size !== undefined && own(sizes, ctx.size) === undefined) {
      out.push({ path: `${base}/sizes/${ctx.size}`, message: REQUIRED });
    }
  }
  for (const id of [...holds].sort()) {
    const block = (blocks as Obj)[id] as Obj;
    if (own(block, "games") !== undefined) {
      out.push({ path: `${base}/blocks/${id}/games`, message: "holds a block that shows for every game" });
    }
  }
  return out;
}
