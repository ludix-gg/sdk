import { BLOCKS } from "./blocks";
import { Ajv2020, type ValidateFunction } from "ajv/dist/2020.js";
import configSchema from "../../../spec/config.schema.json";
import templateSchema from "../../../spec/template.schema.json";

export interface CheckError {
  /** JSON pointer to the offending value, e.g. `/options/2/default`. */
  path: string;
  message: string;
}

const ajv = new Ajv2020({ allErrors: true, strict: true });
const validateTemplate = ajv.compile(templateSchema);
const validateConfig = ajv.compile(configSchema);
/** One launch option (an entry of a `launchOptions` value), against the template schema's definition. */
export const validateLaunchOption = ajv.getSchema(`${templateSchema.$id}#/$defs/launchOption`) as ValidateFunction;

export function schemaErrors(v: ValidateFunction, data: unknown, base = ""): CheckError[] {
  if (v(data)) return [];
  return (v.errors ?? []).map((e) => ({ path: base + e.instancePath, message: e.message ?? "invalid" }));
}

import { AT_MOST_ONE, checkCustomOption, checkUnsupported } from "./check-custom";
import { codePointLength, compileLaunchPattern, patternDialectProblem } from "./pattern";
import { gameArgsErrors, launchVarsErrors, optionSettingsErrors, registryKeyErrors, systemArgsErrors, type SystemStarts } from "./settings";

export type Obj = Record<string, unknown>;

/** Longest URL a value may hold (`MAX_URL_LENGTH` in templates/ludix_templates/validate.py). */
export const MAX_URL_LENGTH = 2048;

export function checkChoices(
  out: CheckError[],
  path: string,
  choices: { id: string }[],
  def: unknown,
) {
  const seen = new Set<string>();
  choices.forEach((c, i) => {
    if (seen.has(c.id)) out.push({ path: `${path}/choices/${i}/id`, message: "duplicate choice id" });
    seen.add(c.id);
  });
  if (def !== undefined && !seen.has(def as string)) {
    out.push({ path: `${path}/default`, message: "default is not one of the choices" });
  }
}

/** Rules beyond the schema for launch options; `indices` limits them to the entries that passed the schema. */
export function checkLaunchOptions(out: CheckError[], path: string, list: Obj[], indices?: Set<number>) {
  const ids = new Set<string>();
  list.forEach((lo, i) => {
    if (indices && !indices.has(i)) return;
    const p = `${path}/${i}`;
    if (ids.has(lo.id as string)) out.push({ path: `${p}/id`, message: "duplicate launch option id" });
    ids.add(lo.id as string);
    if (lo.kind === "select") checkChoices(out, p, lo.choices as { id: string }[], lo.default);
    if (lo.kind === "text") {
      // Patterns always match the whole value, in the dialect every consumer reads the same way.
      const problem = patternDialectProblem(lo.pattern as string);
      const re = compileLaunchPattern(lo.pattern as string);
      if (problem) out.push({ path: `${p}/pattern`, message: `pattern is not usable: ${problem}` });
      else if (!re) out.push({ path: `${p}/pattern`, message: "pattern is not a valid regex" });
      const d = lo.default as string;
      if (codePointLength(d) > (lo.maxLength as number)) {
        out.push({ path: `${p}/default`, message: "default is longer than maxLength" });
      } else if (re && !re.test(d)) {
        out.push({ path: `${p}/default`, message: "default does not match pattern" });
      }
    }
    optionSettingsErrors(out, p, lo);
  });
}

/** An http(s) URL of at most `MAX_URL_LENGTH` characters (`is_http_url` in validate.py). */
export function isHttpUrl(v: unknown): boolean {
  return typeof v === "string" && codePointLength(v) <= MAX_URL_LENGTH && /^https?:\/\/\S+$/.test(v);
}

/** Validates one list entry (a default or a value) against the list's item field definitions. */
export function checkListEntry(out: CheckError[], path: string, entry: unknown, fields: Obj[]) {
  if (typeof entry !== "object" || entry === null || Array.isArray(entry)) {
    out.push({ path, message: "entry must be an object" });
    return;
  }
  const e = entry as Obj;
  const known = new Set(fields.map((f) => f.key as string));
  for (const k of Object.keys(e)) {
    if (!known.has(k)) out.push({ path: `${path}/${k}`, message: "unknown field" });
  }
  for (const f of fields) {
    const k = f.key as string;
    const v = e[k];
    const p = `${path}/${k}`;
    if (v === undefined) {
      if (f.required) out.push({ path: p, message: "required field missing" });
      continue;
    }
    switch (f.type) {
      case "text":
        if (typeof v !== "string" || codePointLength(v) > (f.maxLength as number)) {
          out.push({ path: p, message: "must be a string within maxLength" });
        }
        break;
      case "color":
        if (typeof v !== "string" || !/^#[0-9a-fA-F]{6}$/.test(v)) {
          out.push({ path: p, message: "must be a #rrggbb colour" });
        }
        break;
      case "url":
        if (!isHttpUrl(v)) out.push({ path: p, message: "must be an http or https URL" });
        break;
      case "bool":
        if (typeof v !== "boolean") out.push({ path: p, message: "must be a boolean" });
        break;
      case "select":
        if (!(f.choices as { id: string }[]).some((ch) => ch.id === v)) {
          out.push({ path: p, message: "must be one of the choices" });
        }
        break;
    }
  }
}

function checkLinks(out: CheckError[], path: string, o: Obj) {
  if ((o.maxItems as number) > 5) {
    out.push({ path: `${path}/maxItems`, message: "links list allows at most 5 items" });
  }
  const item = o.item as Obj[];
  const label = item.find((f) => f.key === "label");
  const url = item.find((f) => f.key === "url");
  if (item.length !== 2 || label?.type !== "text" || url?.type !== "url") {
    out.push({ path: `${path}/item`, message: "links item must be exactly {label: text, url: url}" });
  }
}

function checkOptions(out: CheckError[], path: string, options: Obj[]) {
  const keys = new Set<string>();
  let launchOptionsCount = 0;
  let topLaunchOptions = false;
  const counts = new Map<string, number>();
  options.forEach((o, i) => {
    const p = `${path}/${i}`;
    if (keys.has(o.key as string)) out.push({ path: `${p}/key`, message: "duplicate option key" });
    keys.add(o.key as string);
    const type = o.type as string;
    if (AT_MOST_ONE.has(type)) {
      counts.set(type, (counts.get(type) ?? 0) + 1);
      if (counts.get(type)! > 1) out.push({ path: p, message: `at most one ${type} option is allowed` });
    }
    checkCustomOption(out, p, o);
    switch (o.type) {
      case "text":
        if (typeof o.default === "string" && codePointLength(o.default) > (o.maxLength as number)) {
          out.push({ path: `${p}/default`, message: "default is longer than maxLength" });
        }
        break;
      case "select":
        checkChoices(out, p, o.choices as { id: string }[], o.default);
        break;
      case "list":
        checkOptions(out, `${p}/item`, o.item as Obj[]);
        if (o.key === "links") checkLinks(out, p, o);
        if (Array.isArray(o.default)) {
          if (o.default.length > (o.maxItems as number)) {
            out.push({ path: `${p}/default`, message: "default has more entries than maxItems" });
          }
          o.default.forEach((en, j) => checkListEntry(out, `${p}/default/${j}`, en, o.item as Obj[]));
        }
        break;
      case "launchOptions":
        topLaunchOptions = true;
        if (++launchOptionsCount > 1) {
          out.push({ path: p, message: "at most one launchOptions option is allowed" });
        }
        if (Array.isArray(o.default)) checkLaunchOptions(out, `${p}/default`, o.default as Obj[]);
        break;
      case "perGame":
        // The schema allows only key "games" and no perGame inside `item`, so there is at most one.
        checkOptions(out, `${p}/item`, o.item as Obj[]);
        break;
    }
  });
  // The window size says which arrangement of the blocks is built, so each choice needs one.
  const windowSize = options.findIndex((o) => o.key === "windowSize");
  if (windowSize >= 0 && counts.has("blocks")) {
    const o = options[windowSize]!;
    const p = `${path}/${windowSize}`;
    if (o.type !== "select") out.push({ path: p, message: "must be a select option" });
    else {
      (o.choices as { id: string }[]).forEach((c, i) => {
        if (!Object.hasOwn(BLOCKS.windowSizes, c.id)) out.push({ path: `${p}/choices/${i}/id`, message: "not a window size blocks can be arranged for" });
      });
      if (o.default === undefined) out.push({ path: p, message: "needs a default" });
    }
  }
  // Launch options are either per game or for the first game, not both.
  options.forEach((o, i) => {
    if (o.type === "perGame" && topLaunchOptions && (o.item as Obj[]).some((f) => f.type === "launchOptions")) {
      out.push({ path: `${path}/${i}`, message: "launch options are per game here; remove the top-level launchOptions option" });
    }
  });
}

/**
 * Validates a template.json: the JSON Schema first, then the rules JSON Schema
 * cannot express (unique keys and ids, defaults among choices, defaults within
 * their own limits). Returns an empty list when the template is valid.
 */
export function checkTemplate(template: unknown): CheckError[] {
  const errors = schemaErrors(validateTemplate, template);
  if (errors.length > 0) return errors;
  const out: CheckError[] = [];
  checkOptions(out, "/options", (template as { options: Obj[] }).options);
  checkUnsupported(out, template as Obj);
  return out;
}

/** Validates a build config.json (shape only; values are checked against the template by the build). */
export function checkConfig(config: unknown): CheckError[] {
  const errors = schemaErrors(validateConfig, config);
  if (errors.length > 0) return errors;
  const out: CheckError[] = [];
  const seen = new Set<string>();
  type Game = { id: string; args?: string[]; registryKey?: string; launchVars?: unknown; systems?: SystemStarts };
  (config as { system: { games: Game[] } }).system.games.forEach((g, i) => {
    if (seen.has(g.id)) out.push({ path: `/system/games/${i}/id`, message: "duplicate game id" });
    seen.add(g.id);
    const varKeys = launchVarsErrors(out, `/system/games/${i}/launchVars`, g.launchVars);
    // Setting ids are checked against the game's options by `checkValues({games})` and the build.
    if (g.args) gameArgsErrors(out, `/system/games/${i}/args`, g.args, undefined, varKeys);
    systemArgsErrors(out, `/system/games/${i}`, g.systems, undefined, varKeys);
    if (g.registryKey != null) registryKeyErrors(out, `/system/games/${i}/registryKey`, g.registryKey);
  });
  return out;
}
