// The customer's replacements for the launcher's own text (a template's `launcherText` option, key
// `textOverrides`): the rules every checker applies, and the table they read (sdk/spec/launcher-text.json, which
// `launcherTextSpec()` generates). The rules' twin is `_launcher_text_problems` in templates/ludix_templates/validate.py.
import { codePointLength } from "../pattern";
import { en, type MessageKey } from "./en";
import { es } from "./es";
import { he } from "./he";
import { isLanguageTag, MAX_TEXT_LANGUAGES } from "./languages";
import { ptBR } from "./pt-BR";

/** A language id of the launcher (`en`, `he`, `es`, `pt-BR`). */
type Lang = "en" | "he" | "es" | "pt-BR";

/** Built-in tables, in `LANGUAGES` order. */
export const BUILT_IN: Readonly<Record<Lang, Record<MessageKey, string>>> = { en, he, es, "pt-BR": ptBR };

/** A `textOverrides` value: language id → (key → text). */
export type TextOverrides = Record<string, Partial<Record<MessageKey, string>>>;

/** Longest override, in code points. */
export const MAX_TEXT_LENGTH = 120;

/**
 * Keys the kit renamed: old key → new key. Only grows; the console moves a customer's override along it on Upgrade.
 * A key is removed from the tables only together with an entry here (or a decision to drop overrides of it).
 */
export const RENAMED: Readonly<Record<string, MessageKey>> = {};

const PLACEHOLDER = /\{([A-Za-z0-9_]+)\}/g;
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

/** The `{name}` placeholders of `text`, sorted, each once. */
export function placeholdersOf(text: string): string[] {
  return [...new Set([...text.matchAll(PLACEHOLDER)].map((m) => m[1]!))].sort();
}

/** What `sdk/spec/launcher-text.json` holds: languages, the length limit, every key, renames. */
export interface LauncherTextSpec {
  languages: Lang[];
  maxLength: number;
  keys: Record<string, { placeholders: string[]; text: Record<Lang, string> }>;
  renamed: Record<string, string>;
}

const LANGS = Object.keys(BUILT_IN) as Lang[];

/** The launcher's texts with their placeholders, in every language: `launcher-text.json` and the editor's ready message. */
export function launcherTextSpec(): LauncherTextSpec {
  const keys: LauncherTextSpec["keys"] = {};
  for (const key of Object.keys(en) as MessageKey[]) {
    keys[key] = {
      placeholders: placeholdersOf(en[key]),
      text: Object.fromEntries(LANGS.map((l) => [l, BUILT_IN[l][key]])) as Record<Lang, string>,
    };
  }
  return { languages: [...LANGS], maxLength: MAX_TEXT_LENGTH, keys, renamed: { ...RENAMED } };
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const isKey = (k: string): k is MessageKey => Object.hasOwn(en, k);
const token = (s: string) => s.replace(/~/g, "~0").replace(/\//g, "~1");

/** Why `text` can't replace the built-in text of `key` (a known key), or undefined. */
export function overrideProblem(key: MessageKey, text: unknown): string | undefined {
  if (typeof text !== "string") return "must be a string";
  if (text.trim() === "") return "is empty";
  if (codePointLength(text) > MAX_TEXT_LENGTH) return `is longer than ${MAX_TEXT_LENGTH} characters`;
  if (CONTROL.test(text)) return "has a control character";
  const want = placeholdersOf(en[key]);
  const got = placeholdersOf(text);
  const missing = want.filter((p) => !got.includes(p));
  if (missing.length > 0) return `must keep ${missing.map((p) => `{${p}}`).join(", ")}`;
  const extra = got.find((p) => !want.includes(p));
  if (extra !== undefined) return `{${extra}} is not a placeholder of this text`;
  return undefined;
}

/**
 * The problems of a `textOverrides` value, one per text at most, with paths under `base` (`/values/textOverrides`
 * in `checkValues`). Empty when the value is good. `anyLanguage` (a template with a `languages` option): any language
 * tag may hold texts, not only the built-in languages.
 */
export function launcherTextProblems(
  value: unknown,
  base: string,
  { anyLanguage = false }: { anyLanguage?: boolean } = {},
): { path: string; message: string }[] {
  if (!isObj(value)) return [{ path: base, message: "must be an object of languages" }];
  const out: { path: string; message: string }[] = [];
  if (anyLanguage && Object.keys(value).length > MAX_TEXT_LANGUAGES) {
    out.push({ path: base, message: `at most ${MAX_TEXT_LANGUAGES} languages allowed` });
  }
  for (const [lang, texts] of Object.entries(value)) {
    const lp = `${base}/${token(lang)}`;
    if (anyLanguage ? !isLanguageTag(lang) : !(LANGS as string[]).includes(lang)) {
      out.push({ path: lp, message: anyLanguage ? "must be a language tag" : `is not a launcher language (${LANGS.join(", ")})` });
      continue;
    }
    if (!isObj(texts)) {
      out.push({ path: lp, message: "must be an object of texts" });
      continue;
    }
    for (const [key, text] of Object.entries(texts)) {
      const problem = isKey(key) ? overrideProblem(key, text) : "is not a launcher text";
      if (problem) out.push({ path: `${lp}/${token(key)}`, message: problem });
    }
  }
  return out;
}

/** The good overrides of `value`, anything that breaks a rule left out (so the built-in text shows instead). */
export function usableOverrides(value: unknown): TextOverrides {
  const out: TextOverrides = {};
  if (!isObj(value)) return out;
  for (const [lang, texts] of Object.entries(value)) {
    if (!isLanguageTag(lang) || !isObj(texts)) continue;
    const good: Partial<Record<MessageKey, string>> = {};
    for (const [key, text] of Object.entries(texts)) {
      if (isKey(key) && overrideProblem(key, text) === undefined) good[key] = text as string;
    }
    out[lang] = good;
  }
  return out;
}
