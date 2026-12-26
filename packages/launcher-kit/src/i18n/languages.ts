// The value of a template's `languages` option: which languages the launcher offers, the fallback and whether the
// picker shows flags. Rust twin: `languages_problems` in crates/spec/src/template/languages.rs; shared cases in
// spec/vectors/languages.json.
import { codePointLength } from "../pattern";
import { FLAG_CODES, KNOWN_LANGUAGES, READY_MADE, type KnownLanguage } from "./language-data";

export interface OfferedLanguage {
  /** A language tag (`fr`, `pt-BR`). */
  id: string;
  /** Its name in the picker; required for a language without built-in texts, and it wins over the built-in name. */
  name?: string;
  /** Required for a language without built-in texts, and it wins over the built-in direction. */
  dir?: "ltr" | "rtl";
  /** Absent for the language's default flag, null for none. */
  flag?: string | null;
}

/** A `languages` value. Without one a launcher offers the ready-made languages, English first, without flags. */
export interface LanguagesValue {
  /** In picker order. */
  offered: OfferedLanguage[];
  /** One of `offered`: shown when neither the player's choice nor the system's languages are offered. */
  fallback: string;
  /** Show flags in the picker (default false). */
  flags?: boolean;
}

export const MAX_LANGUAGES = 20;
export const MAX_LANGUAGE_NAME = 40;
/** Languages a `textOverrides` value may hold in a template with a `languages` option (more than are offered: texts of
 * a language taken off the list are kept). */
export const MAX_TEXT_LANGUAGES = 40;

const TAG = /^[A-Za-z0-9][A-Za-z0-9_-]{0,34}$/;
// Control characters, line separators and the invisible direction marks, which could reorder the text around a name.
// eslint-disable-next-line no-control-regex
const UNSAFE = /[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/;
/** Characters with nothing to see. Inside a word some are needed (Persian, emoji), so only a name of nothing else is empty. */
const INVISIBLE = /[\s\u00ad\u180e\u200b-\u200d\u2060\ufeff]/g;
const FLAGS = new Set(FLAG_CODES);

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const token = (s: string) => s.replace(/~/g, "~0").replace(/\//g, "~1");

/** True for a language tag the launcher's preferences can store. */
export const isLanguageTag = (v: unknown): v is string => typeof v === "string" && TAG.test(v);

/** What `sdk/spec/languages.json` holds: the known languages, which have built-in texts, the flags and the limits. */
export interface LanguagesSpec {
  readyMade: string[];
  known: KnownLanguage[];
  flags: string[];
  maxOffered: number;
  maxName: number;
  maxTextLanguages: number;
}

export function languagesSpec(): LanguagesSpec {
  return {
    readyMade: [...READY_MADE],
    known: KNOWN_LANGUAGES.map((l) => ({ ...l })),
    flags: [...FLAG_CODES],
    maxOffered: MAX_LANGUAGES,
    maxName: MAX_LANGUAGE_NAME,
    maxTextLanguages: MAX_TEXT_LANGUAGES,
  };
}

/** The problems of a `languages` value, with paths under `base` (`/values/languages`). Empty when it is good. */
export function languagesProblems(value: unknown, base: string): { path: string; message: string }[] {
  if (!isObj(value)) return [{ path: base, message: "must be an object of languages" }];
  const out: { path: string; message: string }[] = [];
  const add = (path: string, message: string) => out.push({ path: `${base}${path}`, message });
  const unknown = (o: Record<string, unknown>, path: string, fields: string[]) => {
    for (const k of Object.keys(o)) if (!fields.includes(k)) add(`${path}/${token(k)}`, "unknown field");
  };
  unknown(value, "", ["offered", "fallback", "flags"]);
  const ids = new Set<string>();
  const seen = new Set<string>();
  const { offered, fallback, flags } = value;
  if (offered === undefined) add("/offered", "required value missing");
  else if (!Array.isArray(offered)) add("/offered", "must be a list");
  else {
    if (offered.length === 0) add("/offered", "needs at least one language");
    if (offered.length > MAX_LANGUAGES) add("/offered", `at most ${MAX_LANGUAGES} languages allowed`);
    offered.forEach((e: unknown, i) => {
      const p = `/offered/${i}`;
      if (!isObj(e)) return add(p, "must be an object");
      unknown(e, p, ["id", "name", "dir", "flag"]);
      const { id, name, dir, flag } = e;
      let own = false;
      if (id === undefined) add(`${p}/id`, "required value missing");
      else if (!isLanguageTag(id)) add(`${p}/id`, "must be a language tag");
      else {
        const lower = id.toLowerCase();
        const ready = READY_MADE.find((r) => r.toLowerCase() === lower);
        if (ready && ready !== id) add(`${p}/id`, `must be written ${ready}`);
        else if (seen.has(lower)) add(`${p}/id`, "is listed twice");
        else ids.add(id);
        seen.add(lower);
        own = !ready;
      }
      if (name === undefined) {
        if (own) add(`${p}/name`, "required value missing");
      } else if (typeof name !== "string" || codePointLength(name) > MAX_LANGUAGE_NAME) {
        add(`${p}/name`, `must be a string of at most ${MAX_LANGUAGE_NAME} characters`);
      } else if (UNSAFE.test(name)) add(`${p}/name`, "has a control character");
      else if (name.replace(INVISIBLE, "") === "") add(`${p}/name`, "is empty");
      if (dir === undefined) {
        if (own) add(`${p}/dir`, "required value missing");
      } else if (dir !== "ltr" && dir !== "rtl") add(`${p}/dir`, "must be ltr or rtl");
      if (flag !== undefined && flag !== null && !(typeof flag === "string" && FLAGS.has(flag))) add(`${p}/flag`, "is not a known flag");
    });
  }
  if (fallback === undefined) add("/fallback", "required value missing");
  else if (typeof fallback !== "string" || !ids.has(fallback)) add("/fallback", "must be one of the offered languages");
  if (flags !== undefined && typeof flags !== "boolean") add("/flags", "must be a boolean");
  return out;
}

/** A language the launcher offers. */
export interface Language {
  id: string;
  /** The language's own name, as the picker shows it. */
  label: string;
  dir: "ltr" | "rtl";
  /** The `Intl` locale for numbers and dates. */
  locale: string;
  /** Its flag's code, null for none. The picker shows it only when the customer turned flags on. */
  flag: string | null;
}

const LOCALES: Readonly<Record<string, string>> = { en: "en-US", he: "he-IL", es: "es-ES", "pt-BR": "pt-BR" };

/** `id` as an `Intl` locale, or English's when the system has no data for it. */
function localeOf(id: string): string {
  if (Object.hasOwn(LOCALES, id)) return LOCALES[id]!;
  try {
    return Intl.NumberFormat.supportedLocalesOf(id.replace(/_/g, "-"))[0] ?? "en-US";
  } catch {
    return "en-US"; // not a tag Intl can read
  }
}

/** The languages with built-in texts, in picker order: what a launcher offers without a `languages` value. */
export const LANGUAGES: readonly Language[] = READY_MADE.map((id) => {
  const { name, dir, flag } = KNOWN_LANGUAGES.find((l) => l.id === id)!;
  return { id, label: name, dir, locale: localeOf(id), flag };
});

/** The languages a `languages` value offers, in its order; `LANGUAGES` without a value or for one with problems. */
export function languagesOf(value: unknown): readonly Language[] {
  if (value === undefined || languagesProblems(value, "").length > 0) return LANGUAGES;
  return (value as LanguagesValue).offered.map(({ id, name, dir, flag }) => {
    const known = KNOWN_LANGUAGES.find((l) => l.id === id);
    return {
      id,
      label: name ?? known?.name ?? id,
      dir: dir ?? known?.dir ?? "ltr",
      locale: localeOf(id),
      flag: flag === undefined ? (known?.flag ?? null) : flag,
    };
  });
}

/** Older or broader codes of a language: Hebrew's old one, and Norwegian's for Bokmål. */
const ALIAS: Readonly<Record<string, string>> = { iw: "he", no: "nb" };

function parts(tag: string): { language: string; script?: string; region?: string } {
  const [first = "", ...rest] = tag.replace(/_/g, "-").split("-");
  const language = ALIAS[first.toLowerCase()] ?? first.toLowerCase();
  const region = rest.find((r) => /^([a-z]{2}|\d{3})$/i.test(r))?.toUpperCase();
  try {
    return { language, region, script: new Intl.Locale([language, ...rest].join("-")).maximize().script };
  } catch {
    return { language, region };
  }
}

/**
 * The one of `offered` that a language tag means: the same tag in any case, else one of the same language, preferring
 * the same region, then the same script (`zh-TW` → `zh-Hant`), then one for no region in particular.
 */
export function matchLanguage(tag: string, offered: readonly Pick<Language, "id">[]): string | undefined {
  const exact = offered.find((l) => l.id.toLowerCase() === tag.toLowerCase());
  if (exact) return exact.id;
  const want = parts(tag);
  let best: { id: string; score: number } | undefined;
  for (const { id } of offered) {
    const have = parts(id);
    if (!want.language || have.language !== want.language) continue;
    const score = (want.region && have.region === want.region ? 4 : 0) + (have.script === want.script ? 2 : 0) + (have.region ? 0 : 1);
    if (!best || score > best.score) best = { id, score };
  }
  return best?.id;
}
