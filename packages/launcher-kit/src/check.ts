import { Ajv2020 } from "ajv/dist/2020.js";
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

function schemaErrors(v: typeof validateTemplate, data: unknown): CheckError[] {
  if (v(data)) return [];
  return (v.errors ?? []).map((e) => ({ path: e.instancePath, message: e.message ?? "invalid" }));
}

type Obj = Record<string, unknown>;

function regexOk(src: string): RegExp | null {
  try {
    return new RegExp(src);
  } catch {
    return null;
  }
}

function checkChoices(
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

function checkLaunchOptions(out: CheckError[], path: string, list: Obj[]) {
  const ids = new Set<string>();
  list.forEach((lo, i) => {
    const p = `${path}/${i}`;
    if (ids.has(lo.id as string)) out.push({ path: `${p}/id`, message: "duplicate launch option id" });
    ids.add(lo.id as string);
    if (lo.kind === "select") checkChoices(out, p, lo.choices as { id: string }[], lo.default);
    if (lo.kind === "text") {
      const re = regexOk(lo.pattern as string);
      if (!re) out.push({ path: `${p}/pattern`, message: "pattern is not a valid regex" });
      const d = lo.default as string;
      if (d.length > (lo.maxLength as number)) {
        out.push({ path: `${p}/default`, message: "default is longer than maxLength" });
      } else if (re && !re.test(d)) {
        out.push({ path: `${p}/default`, message: "default does not match pattern" });
      }
    }
  });
}

function checkOptions(out: CheckError[], path: string, options: Obj[]) {
  const keys = new Set<string>();
  options.forEach((o, i) => {
    const p = `${path}/${i}`;
    if (keys.has(o.key as string)) out.push({ path: `${p}/key`, message: "duplicate option key" });
    keys.add(o.key as string);
    switch (o.type) {
      case "text":
        if (typeof o.default === "string" && o.default.length > (o.maxLength as number)) {
          out.push({ path: `${p}/default`, message: "default is longer than maxLength" });
        }
        break;
      case "select":
        checkChoices(out, p, o.choices as { id: string }[], o.default);
        break;
      case "list":
        checkOptions(out, `${p}/item`, o.item as Obj[]);
        break;
      case "launchOptions":
        if (Array.isArray(o.default)) checkLaunchOptions(out, `${p}/default`, o.default as Obj[]);
        break;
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
  return out;
}

/** Validates a build config.json (shape only; values are checked against the template by the build). */
export function checkConfig(config: unknown): CheckError[] {
  const errors = schemaErrors(validateConfig, config);
  if (errors.length > 0) return errors;
  const out: CheckError[] = [];
  const seen = new Set<string>();
  (config as { system: { games: { id: string }[] } }).system.games.forEach((g, i) => {
    if (seen.has(g.id)) out.push({ path: `/system/games/${i}/id`, message: "duplicate game id" });
    seen.add(g.id);
  });
  return out;
}
