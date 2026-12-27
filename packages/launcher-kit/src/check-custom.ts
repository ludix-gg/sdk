// The customization option types (theme, palette, font, position, sections, widgets; media is an image-like type in
// check-values.ts) and the template's `unsupported` list: the template rules beyond the schema and the value checks.
// The port of `crates/spec/src/template/custom.rs`, with the same paths and messages.
import fontsCatalogue from "../../../spec/fonts.json";
import { codePointLength } from "./pattern";

type Obj = Record<string, unknown>;
interface Issue {
  path: string;
  message: string;
}

/** The ids in fonts.json. */
export const FONT_IDS = new Set(fontsCatalogue.fonts.map((f) => f.id));

/** An `unsupported` feature and the standard option key that provides it. */
const FEATURE_KEYS: Record<string, string> = {
  theme: "theme",
  palette: "palette",
  titleFont: "titleFont",
  bodyFont: "bodyFont",
  background: "background",
  logoPosition: "logoPosition",
  sections: "sections",
  navigation: "navigation",
  splash: "splashImage",
  windowShape: "windowShape",
  windowSize: "windowSize",
  widgets: "widgets",
};

/** The types of which an options level (the top level, or one perGame item) may hold at most one. */
export const AT_MOST_ONE = new Set(["theme", "palette", "sections", "widgets", "blocks"]);

const AT = /^([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z$/;
const SERVER_ID = /^[0-9]{17,20}$/;
const INVITE = /^https:\/\/(?:discord\.gg\/|discord\.com\/invite\/)[A-Za-z0-9-]{2,32}$/;
const COLOR = /^#[0-9a-fA-F]{6}$/;
const MAX_URL_LENGTH = 2048;

const token = (s: string) => s.replace(/~/g, "~0").replace(/\//g, "~1");
const arr = (o: Obj, k: string): unknown[] => (Array.isArray(o[k]) ? (o[k] as unknown[]) : []);
const str = (v: unknown, k: string): string => {
  const x = typeof v === "object" && v !== null ? (v as Obj)[k] : undefined;
  return typeof x === "string" ? x : "";
};
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);

function uniqueIds(out: Issue[], path: string, items: unknown[], field: string, message: string) {
  const seen = new Set<string>();
  items.forEach((it, i) => {
    const id = str(it, "id");
    if (seen.has(id)) out.push({ path: `${path}/${field}/${i}/id`, message });
    seen.add(id);
  });
}

function defaultIn(out: Issue[], path: string, o: Obj, list: string, word: string) {
  if (!arr(o, list).includes(o.default)) out.push({ path: `${path}/default`, message: `default is not one of the ${word}` });
}

/** The rules beyond the schema for one option of a new type at `path`; the at-most-one count is the caller's. */
export function checkCustomOption(out: Issue[], path: string, o: Obj) {
  switch (o.type) {
    case "theme":
      defaultIn(out, path, o, "modes", "modes");
      break;
    case "position":
      defaultIn(out, path, o, "positions", "positions");
      break;
    case "font":
      arr(o, "fonts").forEach((f, i) => {
        if (typeof f !== "string" || !FONT_IDS.has(f)) out.push({ path: `${path}/fonts/${i}`, message: "unknown font" });
      });
      if (Object.hasOwn(o, "default")) defaultIn(out, path, o, "fonts", "fonts");
      else if (!path.includes("/item/")) out.push({ path, message: "needs a default (only a game's own font may go without)" });
      break;
    case "palette": {
      const roles = arr(o, "roles");
      uniqueIds(out, path, roles, "roles", "duplicate colour id");
      const presets = arr(o, "presets");
      uniqueIds(out, path, presets, "presets", "duplicate preset id");
      const declared = new Set(roles.map((r) => str(r, "id")));
      presets.forEach((preset, i) => {
        for (const mode of ["dark", "light"]) {
          const mp = `${path}/presets/${i}/${mode}`;
          const set = isObj(preset) && isObj(preset[mode]) ? (preset[mode] as Obj) : undefined;
          if (![...declared].every((r) => set !== undefined && Object.hasOwn(set, r))) {
            out.push({ path: mp, message: "preset must set every colour" });
          }
          for (const role of Object.keys(set ?? {})) {
            if (!declared.has(role)) out.push({ path: `${mp}/${token(role)}`, message: "unknown colour" });
          }
        }
      });
      break;
    }
    case "sections":
      uniqueIds(out, path, arr(o, "sections"), "sections", "duplicate section id");
      break;
    case "widgets":
      uniqueIds(out, path, arr(o, "slots"), "slots", "duplicate slot id");
      break;
  }
}

/** The template's `unsupported` list: features unique, none whose standard option is a top-level option. */
export function checkUnsupported(out: Issue[], template: Obj) {
  const keys = new Set(arr(template, "options").map((o) => str(o, "key")));
  const seen = new Set<string>();
  arr(template, "unsupported").forEach((u, i) => {
    const feature = str(u, "feature");
    const path = `/unsupported/${i}/feature`;
    if (seen.has(feature)) out.push({ path, message: "duplicate feature" });
    else if (Object.hasOwn(FEATURE_KEYS, feature) && keys.has(FEATURE_KEYS[feature]!)) {
      out.push({ path, message: "template has this option" });
    }
    seen.add(feature);
  });
}

// ---- values ----

/** A `theme`, `font` or `position` value: one of the option's own list. */
export function checkChoiceLike(out: Issue[], path: string, opt: Obj, v: unknown) {
  const list = opt.type === "theme" ? "modes" : opt.type === "font" ? "fonts" : "positions";
  if (typeof v !== "string" || !arr(opt, list).includes(v)) out.push({ path, message: "must be one of the choices" });
}

/** A `palette` value: `{dark?: {<role>: "#rrggbb"}, light?: {...}}`. */
export function checkPaletteValue(out: Issue[], path: string, opt: Obj, v: unknown) {
  if (!isObj(v) || !Object.keys(v).every((k) => k === "dark" || k === "light")) {
    out.push({ path, message: "must be a palette: {dark, light}" });
    return;
  }
  const declared = new Set(arr(opt, "roles").map((r) => str(r, "id")));
  for (const [mode, colours] of Object.entries(v)) {
    const mp = `${path}/${mode}`;
    if (!isObj(colours)) {
      out.push({ path: mp, message: "must be an object of colours" });
      continue;
    }
    for (const [role, c] of Object.entries(colours)) {
      const rp = `${mp}/${token(role)}`;
      if (!declared.has(role)) out.push({ path: rp, message: "unknown colour" });
      else if (typeof c !== "string" || !COLOR.test(c)) out.push({ path: rp, message: "must be a #rrggbb colour" });
    }
  }
}

/**
 * A `sections` value: `[{id, visible}]`, every declared id once. Whether a fixed section kept its place is judged
 * only once the list is otherwise right, so a missing or extra entry is not also reported as a move.
 */
export function checkSectionsValue(out: Issue[], path: string, opt: Obj, v: unknown) {
  if (!Array.isArray(v)) {
    out.push({ path, message: "must be a list of sections" });
    return;
  }
  const declared = arr(opt, "sections") as Obj[];
  const index = new Map(declared.map((d, i) => [str(d, "id"), i]));
  const mine: Issue[] = [];
  const seen = new Set<string>();
  const placed: [number, number][] = [];
  v.forEach((e, i) => {
    const ep = `${path}/${i}`;
    const wellFormed =
      isObj(e) && Object.keys(e).length === 2 && typeof e.id === "string" && typeof e.visible === "boolean";
    if (!wellFormed) {
      // A known id still counts as listed, so it isn't also reported missing.
      if (isObj(e) && typeof e.id === "string" && index.has(e.id)) seen.add(e.id);
      mine.push({ path: ep, message: "must be a section: {id, visible}" });
      return;
    }
    const id = e.id as string;
    const d = index.get(id);
    if (d === undefined) {
      mine.push({ path: `${ep}/id`, message: "unknown section" });
      return;
    }
    if (seen.has(id)) {
      mine.push({ path: `${ep}/id`, message: "section listed twice" });
      return;
    }
    seen.add(id);
    if (e.visible === false && declared[d]!.hideable === false) {
      mine.push({ path: `${ep}/visible`, message: "this section can't be hidden" });
    }
    placed.push([i, d]);
  });
  for (const d of declared) {
    if (!seen.has(str(d, "id"))) mine.push({ path, message: `missing section: ${str(d, "id")}` });
  }
  if (mine.every((x) => x.message === "this section can't be hidden")) {
    for (const [i, d] of placed) {
      if (i !== d && declared[d]!.movable === false) mine.push({ path: `${path}/${i}/id`, message: "this section can't be moved" });
    }
  }
  out.push(...mine);
}

type Field = { text: number } | "bool" | "at" | "serverId" | "invite" | "https";

/** The fields of a widget kind besides `kind` and `slot`: `[name, rule, required]`. */
const KIND_FIELDS: Record<string, [string, Field, boolean][]> = {
  serverStatus: [["label", { text: 40 }, false]],
  playerCount: [["label", { text: 40 }, false]],
  countdown: [
    ["title", { text: 60 }, true],
    ["at", "at", true],
    ["done", { text: 60 }, false],
    ["hideWhenEnded", "bool", false],
  ],
  discord: [
    ["invite", "invite", true],
    ["serverId", "serverId", false],
    ["label", { text: 40 }, false],
  ],
  trailer: [
    ["url", "https", true],
    ["title", { text: 60 }, false],
  ],
};

/** `YYYY-MM-DDTHH:MM:SSZ` naming a real moment from year 0001 (ASCII digits, Gregorian leap years). */
export function isUtcDateTime(v: unknown): boolean {
  const m = typeof v === "string" ? AT.exec(v) : null;
  if (!m) return false;
  const [y, mo, d, h, mi, s] = m.slice(1).map(Number) as [number, number, number, number, number, number];
  const leap = (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
  const days = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][mo - 1];
  return days !== undefined && y >= 1 && d >= 1 && d <= days && h < 24 && mi < 60 && s < 60;
}

/** An https URL: no whitespace, at most 2048 characters, an exact lower-case `https://` prefix. */
function isHttps(v: unknown): boolean {
  return typeof v === "string" && codePointLength(v) <= MAX_URL_LENGTH && /^https:\/\/\S+$/.test(v);
}

/** Why `x` breaks `rule`, or undefined. */
export function fieldProblem(rule: Field, x: unknown, required: boolean): string | undefined {
  if (typeof rule === "object") {
    if (typeof x !== "string" || codePointLength(x) > rule.text) return `must be a string of at most ${rule.text} characters`;
    return required && x.trim() === "" ? "required value is empty" : undefined;
  }
  switch (rule) {
    case "bool":
      return typeof x === "boolean" ? undefined : "must be a boolean";
    case "at":
      return isUtcDateTime(x) ? undefined : "must be a date and time in UTC";
    case "serverId":
      return typeof x === "string" && SERVER_ID.test(x) ? undefined : "must be a Discord server ID";
    case "invite":
      return typeof x === "string" && INVITE.test(x) ? undefined : "must be a Discord invite link";
    case "https":
      return isHttps(x) ? undefined : "must be an https link";
  }
}

/** A `widgets` value: at most `max` widgets, each exactly its kind's fields in a declared slot. */
export function checkWidgetsValue(out: Issue[], path: string, opt: Obj, v: unknown) {
  if (!Array.isArray(v)) {
    out.push({ path, message: "must be a list of widgets" });
    return;
  }
  const max = typeof opt.max === "number" ? opt.max : 0;
  if (v.length > max) out.push({ path, message: `at most ${max} widgets` });
  const kinds = arr(opt, "kinds");
  const slots = new Set(arr(opt, "slots").map((s) => str(s, "id")));
  v.forEach((w, i) => {
    const wp = `${path}/${i}`;
    if (!isObj(w)) {
      out.push({ path: wp, message: "must be a widget" });
      return;
    }
    const fields = typeof w.kind === "string" && kinds.includes(w.kind) ? KIND_FIELDS[w.kind] : undefined;
    if (!fields) {
      out.push({ path: `${wp}/kind`, message: "unknown widget kind" });
      return;
    }
    for (const k of Object.keys(w)) {
      if (k !== "kind" && k !== "slot" && !fields.some(([f]) => f === k)) {
        out.push({ path: `${wp}/${token(k)}`, message: "unknown field" });
      }
    }
    if (!Object.hasOwn(w, "slot")) out.push({ path: `${wp}/slot`, message: "required field missing" });
    else if (typeof w.slot !== "string" || !slots.has(w.slot)) out.push({ path: `${wp}/slot`, message: "unknown slot" });
    for (const [name, rule, required] of fields) {
      const fp = `${wp}/${name}`;
      if (!Object.hasOwn(w, name)) {
        if (required) out.push({ path: fp, message: "required field missing" });
        continue;
      }
      const problem = fieldProblem(rule, w[name], required);
      if (problem) out.push({ path: fp, message: problem });
    }
  });
}
