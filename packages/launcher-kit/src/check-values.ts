// A customer's option values, checked against their template: the port of `_check_values` in
// templates/ludix_templates/validate.py (with `_check_list_entry` and the launch option rules), for the console's
// live preview. The build stays the gate; this tells the editor early. The one difference is images: the build
// reads files next to the config, while the preview gets URLs (see `previewImageProblem`).
import {
  checkLaunchOptions,
  checkListEntry,
  isHttpUrl,
  MAX_URL_LENGTH,
  schemaErrors,
  validateLaunchOption,
  type CheckError,
  type Obj,
} from "./check";
import { BLOCKS, blocksProblems } from "./blocks";
import { checkChoiceLike, checkPaletteValue, checkSectionsValue, checkWidgetsValue } from "./check-custom";
import { gradientProblems } from "./gradient";
import { languagesProblems } from "./i18n/languages";
import { launcherTextProblems } from "./i18n/text";
import { codePointLength } from "./pattern";
import { crossErrors, gameArgsErrors, launchVarsErrors, registryKeyErrors, systemArgsErrors, type SystemStarts } from "./settings";

/** At most this many launch options in a value (`MAX_LAUNCH_OPTIONS` in validate.py). */
export const MAX_LAUNCH_OPTIONS = 10;

/** The part of a template.json `checkValues` reads; the template itself is assumed to pass `checkTemplate`. */
export interface TemplateOptions {
  options: Obj[];
}

const COLOR = /^#[0-9a-fA-F]{6}$/;
const DATA_IMAGE = /^data:((?:image|video)\/[a-z0-9.+-]+)((?:;[a-z0-9=._+-]+)*),(.*)$/is;
const FORMAT: Record<string, string> = { "image/png": "png", "image/jpeg": "jpeg", "image/webp": "webp" };
const VIDEO: Record<string, string> = { "video/mp4": "mp4", "video/webm": "webm" };
const BLOB = /^blob:https?:\/\/\S+$/;

/**
 * Why `v` cannot stand for image option `opt` in a preview, or undefined. Launcher images are private (never on
 * the public CDN): the console fetches them and hands the page a `blob:` URL it made, or a `data:image/…` URL.
 * Accepted: a `data:image/…` URL in one of the option's formats (an icon: png) within its `maxBytes`, or a `blob:`
 * URL of at most `MAX_URL_LENGTH` characters. Any http(s) URL is refused, CDN or not.
 */
export function previewImageProblem(v: unknown, opt: Obj): string | undefined {
  const media = opt.type === "media";
  if (typeof v !== "string" || v === "") {
    return media ? "must be a picture or video URL (data: or blob:)" : "must be an image URL (data:image/ or blob:)";
  }
  const allowed = opt.type === "icon" ? ["png"] : ((opt.formats as string[] | undefined) ?? []);
  const data = DATA_IMAGE.exec(v);
  if (data) {
    const mime = data[1]!.toLowerCase();
    const video = media ? VIDEO[mime] : undefined;
    const fmt = FORMAT[mime] ?? video;
    if (!fmt) {
      return media
        ? `not a supported picture or video (accepted: ${allowed.join(", ")})`
        : `not a PNG, JPEG or WebP image (accepted: ${allowed.join(", ")})`;
    }
    if (!allowed.includes(fmt)) return `is a ${fmt} ${video ? "video" : "image"}; accepted: ${allowed.join(", ")}`;
    const max = opt.type === "icon" ? undefined : (opt.maxBytes as number | undefined);
    if (max !== undefined && /;base64$/i.test(data[2]!)) {
      const b64 = data[3]!.replace(/\s/g, "");
      const size = Math.floor((b64.length * 3) / 4) - (b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0);
      if (size > max) return `file is ${size} bytes, over the limit of ${max} bytes`;
    }
    return undefined;
  }
  if (!BLOB.test(v)) {
    return media
      ? "must be a data: or blob: URL (launcher media is not served from the CDN)"
      : "must be a data:image/ or blob: URL (launcher images are not served from the CDN)";
  }
  if (codePointLength(v) > MAX_URL_LENGTH) return `URL is longer than ${MAX_URL_LENGTH} characters`;
  return undefined;
}

/** Options of `checkValues`. */
export interface CheckValuesOptions {
  /**
   * The launcher's game ids (`system.games[].id`): a `perGame` value must have exactly these keys. Without them its
   * keys are only checked as game ids (`^[a-z][a-z0-9-]{0,31}$`, at most 20).
   */
  gameIds?: readonly string[];
  /** Don't report a required image, icon or media file that has no value yet (the editor, before the owner picks one). */
  skipMissingImages?: boolean;
  /**
   * The launcher's games with their fixed args, channel values and registry key (a look's `games`). Gives the ids
   * like `gameIds` (pass one or the other) and also checks each game's args (`{setting}` placeholders against its own
   * launch options, top-level options belonging to the first game; `{channel.<key>}` against its `launchVars`),
   * channel values, registry key and settings targets. Paths: `/games/<i>/launchVars/<j>/...`,
   * `/games/<i>/args/<j>`, `/games/<i>/registryKey`, `/values/.../<j>/target`.
   */
  games?: readonly LookGame[];
}

/** One game of a look, as `checkValues` reads it. */
export interface LookGame {
  id: string;
  args?: string[];
  registryKey?: string | null;
  /** Channel values the args can use as `{channel.<key>}` (the default when a channel has none). */
  launchVars?: LaunchVar[] | null;
  /** Start settings that differ per system. */
  systems?: SystemStarts | null;
}

/** A game's channel value: `{channel.<key>}` in its args. */
export interface LaunchVar {
  key: string;
  default: string;
}

const GAME_ID = /^[a-z][a-z0-9-]{0,31}$/;
const MAX_GAMES = 20;

const token = (s: string) => s.replace(/~/g, "~0").replace(/\//g, "~1");

/**
 * Check `values` (a config's `values`, images as URLs) against `template`: unknown keys, required values, each
 * value's type and limits, list entries, launch options and per-game entries. Paths are `/values/<key>[/…]` (a
 * game's own: `/values/games/<id>/<key>`), as the build reports them; messages are validate.py's. Returns an empty
 * list when the values are good.
 */
export function checkValues(template: TemplateOptions, values: unknown, options: CheckValuesOptions = {}): CheckError[] {
  if (typeof values !== "object" || values === null || Array.isArray(values)) {
    return [{ path: "/values", message: "values must be an object" }];
  }
  if (options.gameIds && options.games) throw new Error("pass gameIds or games, not both");
  const opts = options.games ? { ...options, gameIds: options.games.map((g) => g.id) } : options;
  const out: CheckError[] = [];
  checkEntry(out, template.options, values as Obj, "/values", opts, true);
  if (options.games) checkGames(out, template, values as Obj, options.games);
  return out;
}

/** Each game's launch-option lists (defaults applied) with their paths; top-level ones belong to the first game. */
function gameOptionLists(template: TemplateOptions, values: Obj, games: readonly LookGame[]) {
  const byGame = new Map<string, [string, unknown[]][]>(games.map((g) => [g.id, []]));
  const first = games[0]?.id;
  for (const o of template.options) {
    const key = o.key as string;
    const v = values[key] ?? o.default;
    if (o.type === "launchOptions" && Array.isArray(v) && first !== undefined) {
      byGame.get(first)!.push([`/values/${token(key)}`, v]);
    } else if (o.type === "perGame" && typeof v === "object" && v !== null && !Array.isArray(v)) {
      for (const item of o.item as Obj[]) {
        if (item.type !== "launchOptions") continue;
        for (const [gid, entry] of Object.entries(v as Obj)) {
          if (!byGame.has(gid) || typeof entry !== "object" || entry === null) continue;
          const list = (entry as Obj)[item.key as string] ?? item.default;
          if (Array.isArray(list)) byGame.get(gid)!.push([`/values/${token(key)}/${token(gid)}/${token(item.key as string)}`, list]);
        }
      }
    }
  }
  return byGame;
}

function checkGames(out: CheckError[], template: TemplateOptions, values: Obj, games: readonly LookGame[]) {
  const lists = gameOptionLists(template, values, games);
  games.forEach((g, i) => {
    const good: [string, number, Obj][] = [];
    for (const [path, items] of lists.get(g.id) ?? []) {
      items.forEach((lo, j) => {
        if (validateLaunchOption(lo)) good.push([path, j, lo as Obj]);
      });
    }
    const varKeys = launchVarsErrors(out, `/games/${i}/launchVars`, g.launchVars);
    const ids = good.map(([, , lo]) => lo.id as string);
    if (g.args) gameArgsErrors(out, `/games/${i}/args`, g.args, ids, varKeys);
    systemArgsErrors(out, `/games/${i}`, g.systems, ids, varKeys);
    if (g.registryKey != null) registryKeyErrors(out, `/games/${i}/registryKey`, g.registryKey);
    for (const path of new Set(good.map(([p]) => p))) {
      crossErrors(out, path, g.registryKey, good.filter(([p]) => p === path).map(([, j, lo]) => [j, lo] as [number, Obj]), g.args);
    }
  });
}

/** The arrangement the look's `windowSize` builds; undefined when that value is wrong (reported on its own). */
function builtSize(fields: Obj[], values: Obj): string | undefined {
  const option = fields.find((o) => o.key === "windowSize");
  if (!option) return "large";
  const chosen = values.windowSize === undefined ? option.default : values.windowSize;
  return typeof chosen === "string" && Object.hasOwn(BLOCKS.windowSizes, chosen) ? BLOCKS.windowSizes[chosen] : undefined;
}

/** The launcher's game ids: the ones given, else those with a `perGame` entry. */
function gameIdsOf(fields: Obj[], values: Obj, opts: CheckValuesOptions): readonly string[] | undefined {
  if (opts.gameIds) return opts.gameIds;
  const key = fields.find((o) => o.type === "perGame")?.key;
  const games = typeof key === "string" ? values[key] : undefined;
  return typeof games === "object" && games !== null && !Array.isArray(games) ? Object.keys(games) : undefined;
}

function checkEntry(out: CheckError[], fields: Obj[], v: Obj, base: string, opts: CheckValuesOptions, top: boolean) {
  const options = new Map(fields.map((o) => [o.key as string, o]));
  for (const key of Object.keys(v)) {
    if (!options.has(key)) out.push({ path: `${base}/${token(key)}`, message: "unknown option" });
  }
  for (const [key, opt] of options) {
    const p = `${base}/${token(key)}`;
    if (!Object.hasOwn(v, key) || v[key] === undefined) {
      // A template default is checked by checkTemplate.
      if (Object.hasOwn(opt, "default")) continue;
      if (opt.type === "perGame") out.push({ path: p, message: "an entry per game is required" });
      else if (opt.type === "blocks") out.push({ path: p, message: "required value missing" });
      else if (opt.required && !(opts.skipMissingImages && (opt.type === "image" || opt.type === "icon" || opt.type === "media"))) {
        out.push({ path: p, message: "required value missing" });
      }
      continue;
    }
    const x = v[key];
    switch (opt.type) {
      case "text":
        if (typeof x !== "string" || codePointLength(x) > (opt.maxLength as number)) {
          out.push({ path: p, message: `must be a string of at most ${opt.maxLength} characters` });
        } else if (opt.required && x.trim() === "") {
          out.push({ path: p, message: "required value is empty" });
        }
        break;
      case "color":
        if (typeof x !== "string" || !COLOR.test(x)) out.push({ path: p, message: "must be a #rrggbb colour" });
        break;
      case "gradient":
        out.push(...gradientProblems(x, p));
        break;
      case "launcherText":
        out.push(...launcherTextProblems(x, p, { anyLanguage: fields.some((o) => o.type === "languages") }));
        break;
      case "languages":
        out.push(...languagesProblems(x, p));
        break;
      case "blocks": {
        const image = (picture: unknown, field: object) => previewImageProblem(picture, field as Obj);
        // One by one: a wide value can have more problems than a call can have arguments.
        for (const e of blocksProblems(x, p, { gameIds: gameIdsOf(fields, v, opts), size: builtSize(fields, v), image })) out.push(e);
        break;
      }
      case "url":
        if (!isHttpUrl(x)) out.push({ path: p, message: "must be an http or https URL" });
        break;
      case "bool":
        if (typeof x !== "boolean") out.push({ path: p, message: "must be a boolean" });
        break;
      case "select":
        if (!(opt.choices as { id: string }[]).some((c) => c.id === x)) {
          out.push({ path: p, message: "must be one of the choices" });
        }
        break;
      case "theme":
      case "font":
      case "position":
        checkChoiceLike(out, p, opt, x);
        break;
      case "palette":
        checkPaletteValue(out, p, opt, x);
        break;
      case "sections":
        checkSectionsValue(out, p, opt, x);
        break;
      case "widgets":
        checkWidgetsValue(out, p, opt, x);
        break;
      case "image":
      case "icon":
      case "media": {
        const problem = previewImageProblem(x, opt);
        if (problem) out.push({ path: p, message: problem });
        break;
      }
      case "list":
        if (!Array.isArray(x)) {
          out.push({ path: p, message: "must be a list" });
          break;
        }
        if (x.length > (opt.maxItems as number)) out.push({ path: p, message: `at most ${opt.maxItems} entries allowed` });
        x.forEach((entry, j) => checkListEntry(out, `${p}/${j}`, entry, opt.item as Obj[]));
        break;
      case "launchOptions": {
        if (!Array.isArray(x)) {
          out.push({ path: p, message: "must be a list" });
          break;
        }
        if (x.length > MAX_LAUNCH_OPTIONS) {
          out.push({ path: p, message: `at most ${MAX_LAUNCH_OPTIONS} launch options allowed` });
        }
        const good = new Set<number>();
        x.forEach((entry, j) => {
          const errs = schemaErrors(validateLaunchOption, entry, `${p}/${j}`);
          if (errs.length) out.push(...errs);
          else good.add(j);
        });
        checkLaunchOptions(out, p, x as Obj[], good);
        break;
      }
      case "perGame":
        if (top) checkPerGame(out, opt, x, p, opts);
        break;
    }
  }
}

function checkPerGame(out: CheckError[], opt: Obj, x: unknown, p: string, opts: CheckValuesOptions) {
  if (typeof x !== "object" || x === null || Array.isArray(x)) {
    out.push({ path: p, message: "must be an object with an entry per game" });
    return;
  }
  const games = x as Obj;
  const ids = opts.gameIds;
  if (ids) {
    for (const id of ids) if (!Object.hasOwn(games, id)) out.push({ path: `${p}/${token(id)}`, message: "missing entry for game" });
  } else if (Object.keys(games).length > MAX_GAMES) {
    out.push({ path: p, message: `at most ${MAX_GAMES} games` });
  }
  for (const [id, entry] of Object.entries(games)) {
    const gp = `${p}/${token(id)}`;
    if (ids ? !ids.includes(id) : !GAME_ID.test(id)) {
      out.push({ path: gp, message: ids ? "not a game of this launcher" : "not a valid game id" });
      continue;
    }
    if (typeof entry !== "object" || entry === null || Array.isArray(entry)) {
      out.push({ path: gp, message: "must be an object" });
      continue;
    }
    checkEntry(out, opt.item as Obj[], entry as Obj, gp, opts, false);
  }
}
