// Fixed game args with `{setting}` placeholders and settings targets: the twin of the core's settings.rs and
// validate.py's rules, with the same messages. Shared cases: spec/vectors/targets.json and paths.json ("file").
import type { CheckError, Obj } from "./check";

export const MAX_GAME_ARGS = 20;
export const MAX_GAME_ARG = 200;
export const MAX_WRITES_PER_FILE = 10;
/** Most channel values (`launchVars`) a game may have. */
export const MAX_LAUNCH_VARS = 20;
/** What a channel-value placeholder starts with: `{channel.<key>}`. */
export const CHANNEL_PREFIX = "channel.";

export const SETTINGS_MESSAGES = {
  argsCount: "at most 20 arguments",
  arg: "must be 1-200 characters with no control characters",
  brace: "unmatched brace",
  registryKey:
    "must be 1-4 parts separated by \\, each 1-64 letters, digits, spaces, dots, underscores or hyphens, not . or .., with no leading or trailing space",
  file: "must be a relative path with / separators inside the install folder",
  iniExt: "must end in .ini, .cfg or .conf",
  jsonExt: "must end in .json",
  section: "must be at most 100 characters with no [, ], line breaks or control characters, and no leading or trailing space",
  key: "must be 1-100 characters with no =, ;, #, [, line breaks or control characters, and no leading or trailing space",
  pointer: "must be a JSON pointer of 1-8 object keys, each 1-100 characters",
  name: "must be 1-255 characters with no \\ or control characters",
  value: "must be at most 200 characters with no control characters",
  pair: "valueOn and valueOff go together",
  noKey: "the game has no registry key",
  perFile: "at most 10 settings can write one file",
  emptyTemplate: "argTemplate can be empty only with a target or a placeholder in the game's arguments",
  varsCount: "at most 20 channel values",
  varKey: "must be 1-64 letters, digits, underscores or hyphens, starting with a letter",
  varDup: "duplicate key",
} as const;
const M = SETTINGS_MESSAGES;

const RESERVED_KEYS = new Set(["classes", "microsoft", "policies", "wow6432node", "ludix"]);
const KEY_PART = /^[A-Za-z0-9 ._-]{1,64}$/;
const RESERVED_NAMES = new Set(["CON", "PRN", "AUX", "NUL"]);

const isControl = (c: string) => c < " " || c === "\x7f";
const hasControl = (s: string) => [...s].some(isControl);
const len = (s: string) => [...s].length;

/** A fixed arg as text and `{setting}` pieces (`{{`, `}}`: literal braces), or null on an unmatched brace or `{}`. */
export function parseGameArg(arg: string): ({ text: string } | { setting: string })[] | null {
  const out: ({ text: string } | { setting: string })[] = [];
  let text = "";
  for (let i = 0; i < arg.length; ) {
    const c = arg[i]!;
    if (c === "{" && arg[i + 1] === "{") {
      text += "{";
      i += 2;
    } else if (c === "{") {
      const end = arg.indexOf("}", i + 1);
      const id = end === -1 ? "" : arg.slice(i + 1, end);
      if (end === -1 || !id || id.includes("{")) return null;
      if (text) out.push({ text });
      text = "";
      out.push({ setting: id });
      i = end + 1;
    } else if (c === "}" && arg[i + 1] === "}") {
      text += "}";
      i += 2;
    } else if (c === "}") {
      return null;
    } else {
      text += c;
      i += 1;
    }
  }
  if (text) out.push({ text });
  return out;
}

/**
 * Issues of a game's fixed args at `path` (the list). With `settingIds`, `{setting}` placeholders must name one of
 * them; a `{channel.<key>}` placeholder must name one of `varKeys` (the game's `launchVars` keys).
 */
export function gameArgsErrors(
  out: CheckError[],
  path: string,
  args: string[],
  settingIds?: readonly string[],
  varKeys: readonly string[] = [],
) {
  if (args.length > MAX_GAME_ARGS) out.push({ path, message: M.argsCount });
  args.forEach((a, j) => {
    const p = `${path}/${j}`;
    if (typeof a !== "string" || a === "" || len(a) > MAX_GAME_ARG || hasControl(a)) {
      out.push({ path: p, message: M.arg });
      return;
    }
    const pieces = parseGameArg(a);
    if (!pieces) {
      out.push({ path: p, message: M.brace });
    } else {
      for (const x of pieces) {
        if (!("setting" in x)) continue;
        if (x.setting.startsWith(CHANNEL_PREFIX)) {
          const key = x.setting.slice(CHANNEL_PREFIX.length);
          if (!varKeys.includes(key)) {
            out.push({ path: p, message: `unknown channel value "${key}"` });
            break;
          }
        } else if (settingIds && !settingIds.includes(x.setting)) {
          out.push({ path: p, message: `unknown setting "${x.setting}"` });
          break;
        }
      }
    }
  });
}

/** Issues of a game's per-system fixed args; `path` is the game. */
export function systemArgsErrors(
  out: CheckError[],
  path: string,
  systems: SystemStarts | null | undefined,
  settingIds?: readonly string[],
  varKeys: readonly string[] = [],
) {
  for (const [system, own] of Object.entries(systems ?? {})) {
    if (own?.args) gameArgsErrors(out, `${path}/systems/${system}/args`, own.args, settingIds, varKeys);
  }
}

/** Start settings of a game that differ per system; what is left out comes from the game itself. */
export type SystemStarts = Partial<Record<"windows" | "macos" | "linux", { exe?: string; args?: string[]; installDir?: string }>>;

const VAR_KEY = /^[A-Za-z][A-Za-z0-9_-]{0,63}$/;

/**
 * Issues of a game's `launchVars` at `path` (the list); returns the keys of its well-formed entries (what
 * `{channel.<key>}` may name). An entry that isn't `{key, default}` with string fields is reported at its key.
 */
export function launchVarsErrors(out: CheckError[], path: string, vars: unknown): string[] {
  if (vars == null) return [];
  if (!Array.isArray(vars)) {
    out.push({ path, message: "must be a list" });
    return [];
  }
  if (vars.length > MAX_LAUNCH_VARS) out.push({ path, message: M.varsCount });
  const keys: string[] = [];
  vars.forEach((v, i) => {
    const o = v as Obj | null;
    const shapeOk =
      typeof o === "object" && o !== null && !Array.isArray(o) &&
      typeof o.key === "string" && typeof o.default === "string" &&
      Object.keys(o).every((k) => k === "key" || k === "default");
    if (!shapeOk) {
      out.push({ path: `${path}/${i}/key`, message: M.varKey });
      return;
    }
    const key = o.key as string;
    if (!VAR_KEY.test(key)) out.push({ path: `${path}/${i}/key`, message: M.varKey });
    else if (keys.includes(key)) out.push({ path: `${path}/${i}/key`, message: M.varDup });
    if (!valueOk(o.default as string)) out.push({ path: `${path}/${i}/default`, message: M.value });
    keys.push(key);
  });
  return keys;
}

/** The issue of a registry key (under HKCU\Software) at `path`, if any. */
export function registryKeyErrors(out: CheckError[], path: string, key: unknown) {
  const parts = typeof key === "string" ? key.split("\\") : [];
  const ok =
    parts.length >= 1 &&
    parts.length <= 4 &&
    parts.every((x) => KEY_PART.test(x) && x !== "." && x !== ".." && !x.startsWith(" ") && !x.endsWith(" "));
  if (!ok) out.push({ path, message: M.registryKey });
  else if (RESERVED_KEYS.has(parts[0]!.toLowerCase())) {
    out.push({ path, message: `"${parts[0]}" is reserved for Windows or Ludix` });
  }
}

function reservedName(seg: string): boolean {
  const stem = [...seg.split(".")[0]!].map((c) => (c.charCodeAt(0) < 128 ? c.toUpperCase() : c)).join("");
  if (RESERVED_NAMES.has(stem)) return true;
  return stem.length === 4 && (stem.startsWith("COM") || stem.startsWith("LPT")) && "123456789".includes(stem[3]!);
}

/** The release-file path rule (spec/vectors/paths.json "file"; ludix_core::paths). */
export function isFilePath(p: string): boolean {
  if (!p || new TextEncoder().encode(p).length > 240 || p.startsWith("/")) return false;
  if ([...p].some((c) => c === "\\" || c === ":" || c.charCodeAt(0) < 0x20 || c.charCodeAt(0) === 0x7f)) return false;
  for (const seg of p.split("/")) {
    if (!seg || seg === "." || seg === ".." || seg.endsWith(" ") || seg.endsWith(".") || reservedName(seg)) return false;
  }
  const f = p.toLowerCase();
  return !(f === ".ludix" || f.startsWith(".ludix/"));
}

/** The decoded tokens of a target pointer, or null when it breaks the pointer rule. */
export function pointerTokens(pointer: string): string[] | null {
  if (!pointer.startsWith("/")) return null;
  const raw = pointer.slice(1).split("/");
  if (raw.length > 8) return null;
  const out: string[] = [];
  for (const t of raw) {
    if (/~(?![01])/.test(t)) return null;
    const d = t.replace(/~1/g, "/").replace(/~0/g, "~");
    if (len(d) < 1 || len(d) > 100) return null;
    out.push(d);
  }
  return out;
}

const valueOk = (v: string) => len(v) <= 200 && !hasControl(v);

/** Issues of one target (already schema-valid), paths relative to it. */
export function targetErrors(out: CheckError[], path: string, t: Obj) {
  if (t.kind === "ini" || t.kind === "json") {
    const f = t.file as string;
    const low = f.toLowerCase();
    if (!isFilePath(f)) out.push({ path: `${path}/file`, message: M.file });
    else if (t.kind === "ini" && ![".ini", ".cfg", ".conf"].some((e) => low.endsWith(e))) {
      out.push({ path: `${path}/file`, message: M.iniExt });
    } else if (t.kind === "json" && !low.endsWith(".json")) out.push({ path: `${path}/file`, message: M.jsonExt });
  }
  if (t.kind === "ini") {
    const sec = t.section as string;
    const key = t.key as string;
    if (len(sec) > 100 || sec.startsWith(" ") || sec.endsWith(" ") || [...sec].some((c) => isControl(c) || c === "[" || c === "]")) {
      out.push({ path: `${path}/section`, message: M.section });
    }
    if (len(key) < 1 || len(key) > 100 || key.startsWith(" ") || key.endsWith(" ") || [...key].some((c) => isControl(c) || "=;#[".includes(c))) {
      out.push({ path: `${path}/key`, message: M.key });
    }
  } else if (t.kind === "json") {
    if (!pointerTokens(t.pointer as string)) out.push({ path: `${path}/pointer`, message: M.pointer });
  } else {
    const n = t.name as string;
    if (len(n) < 1 || len(n) > 255 || [...n].some((c) => isControl(c) || c === "\\")) {
      out.push({ path: `${path}/name`, message: M.name });
    }
  }
}

/** Settings fields of one launch option that passed the schema (path: the option). */
export function optionSettingsErrors(out: CheckError[], path: string, lo: Obj) {
  if (lo.kind === "checkbox") {
    const on = lo.valueOn as string | undefined;
    const off = lo.valueOff as string | undefined;
    if ((on === undefined) !== (off === undefined)) out.push({ path: `${path}/valueOn`, message: M.pair });
    else if (on !== undefined && off !== undefined) {
      if (!valueOk(on)) out.push({ path: `${path}/valueOn`, message: M.value });
      if (!valueOk(off)) out.push({ path: `${path}/valueOff`, message: M.value });
    }
  } else if (lo.kind === "select") {
    (lo.choices as Obj[]).forEach((c, j) => {
      if (typeof c.value === "string" && !valueOk(c.value)) out.push({ path: `${path}/choices/${j}/value`, message: M.value });
    });
  }
  if (lo.target !== undefined) targetErrors(out, `${path}/target`, lo.target as Obj);
}

function sameSetting(a: Obj, b: Obj): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "registry") return (a.name as string).toLowerCase() === (b.name as string).toLowerCase();
  if ((a.file as string).toLowerCase() !== (b.file as string).toLowerCase()) return false;
  if (a.kind === "ini") {
    return (
      (a.section as string).toLowerCase() === (b.section as string).toLowerCase() &&
      (a.key as string).toLowerCase() === (b.key as string).toLowerCase()
    );
  }
  const x = pointerTokens(a.pointer as string);
  const y = pointerTokens(b.pointer as string);
  if (!x || !y) return false;
  const n = Math.min(x.length, y.length);
  return x.slice(0, n).every((t, i) => t === y[i]);
}

/**
 * The rules that need the game, over `[index, option]` pairs of one list at `path`: a text option with an empty
 * `argTemplate` needs a target or a placeholder in the game's fixed `args`, a registry target needs the game's
 * registry key, at most 10 options write one file, no two write the same setting.
 */
export function crossErrors(
  out: CheckError[],
  path: string,
  registryKey: string | null | undefined,
  options: [number, Obj][],
  args: readonly string[] = [],
) {
  const used = new Set(args.flatMap((a) => (parseGameArg(a) ?? []).flatMap((x) => ("setting" in x ? [x.setting] : []))));
  const perFile = new Map<string, number>();
  const seen: Obj[] = [];
  for (const [i, lo] of options) {
    const t = lo.target as Obj | undefined;
    if (lo.kind === "text" && (lo.argTemplate as unknown[]).length === 0 && !t && !used.has(lo.id as string)) {
      out.push({ path: `${path}/${i}/argTemplate`, message: M.emptyTemplate });
    }
    if (!t) continue;
    const p = `${path}/${i}/target`;
    if (t.kind === "registry" && registryKey == null) out.push({ path: p, message: M.noKey });
    if (t.kind !== "registry") {
      const f = (t.file as string).toLowerCase();
      const n = (perFile.get(f) ?? 0) + 1;
      perFile.set(f, n);
      if (n > MAX_WRITES_PER_FILE) out.push({ path: p, message: M.perFile });
    }
    const other = seen.find((o) => sameSetting(o.target as Obj, t));
    if (other) out.push({ path: p, message: `writes the same setting as option "${other.id as string}"` });
    seen.push(lo);
  }
}
