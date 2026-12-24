import { useSyncExternalStore } from "react";
import { en, type MessageKey } from "./en";
import { BUILT_IN, usableOverrides, type TextOverrides } from "./text";

export type { MessageKey };
export type { LauncherTextSpec, TextOverrides } from "./text";
export { launcherTextProblems, launcherTextSpec, MAX_TEXT_LENGTH, overrideProblem, placeholdersOf, RENAMED } from "./text";

/** The launcher's languages. Every one has every key (`Record<MessageKey, string>`), so adding one is a table. */
export type LanguageId = "en" | "he" | "es" | "pt-BR" | "de" | "fr" | "pl" | "tr" | "ru";

export interface Language {
  id: LanguageId;
  /** The language's own name, as the picker shows it. */
  label: string;
  dir: "ltr" | "rtl";
  /** The `Intl` locale for numbers and dates. */
  locale: string;
}

const ENGLISH: Language = { id: "en", label: "English", dir: "ltr", locale: "en-US" };

/** The launcher's languages, in picker order. */
export const LANGUAGES: readonly Language[] = [
  ENGLISH,
  { id: "he", label: "עברית", dir: "rtl", locale: "he-IL" },
  { id: "es", label: "Español", dir: "ltr", locale: "es-ES" },
  { id: "pt-BR", label: "Português (Brasil)", dir: "ltr", locale: "pt-BR" },
  { id: "de", label: "Deutsch", dir: "ltr", locale: "de-DE" },
  { id: "fr", label: "Français", dir: "ltr", locale: "fr-FR" },
  { id: "pl", label: "Polski", dir: "ltr", locale: "pl-PL" }, // logical-css-ok: a locale, not padding-left
  { id: "tr", label: "Türkçe", dir: "ltr", locale: "tr-TR" },
  { id: "ru", label: "Русский", dir: "ltr", locale: "ru-RU" },
];

const TABLES: Readonly<Record<LanguageId, Record<MessageKey, string>>> = BUILT_IN;

function known(id: string): id is LanguageId {
  return Object.hasOwn(TABLES, id);
}

/** The launcher language a system language tag maps to (`es-MX` → `es`, `iw` → `he`, `pt-PT` → `pt-BR`), if any. */
function fromSystem(tag: string): LanguageId | undefined {
  if (known(tag)) return tag;
  const primary = tag.toLowerCase().split(/[-_]/)[0];
  if (primary === "iw") return "he";
  if (primary === "pt") return "pt-BR";
  return LANGUAGES.find((l) => l.id === primary)?.id;
}

/**
 * The language to show: the player's stored choice (`pref`, empty for none) if it maps to a launcher language, else
 * the first system language (`navigator.languages`) that does, else the customer's `fallback`, else English. All three
 * match loosely (`he-IL` → `he`, a template option's `pt-br` → `pt-BR`).
 */
export function resolveLanguage(pref: string, system: readonly string[], fallback: string): LanguageId {
  for (const tag of [pref, ...system, fallback]) {
    const id = tag ? fromSystem(tag) : undefined;
    if (id) return id;
  }
  return "en";
}

let fallbackTag = "en";

/** Remember the customer's fallback (`useLauncherLanguage` does), so the picker's "System default" agrees with it. */
export function rememberFallbackLanguage(tag: string): void {
  fallbackTag = tag;
}

/** The customer's fallback the root hook was given (`en` until then). */
export function fallbackLanguage(): string {
  return fallbackTag;
}

let current: LanguageId = "en";
let overrides: TextOverrides = {};
// Bumped on every change of language or overrides: `useLanguage`'s snapshot, so a change of overrides alone re-renders.
let revision = 0;
const listeners = new Set<() => void>();

function changed(): void {
  revision++;
  for (const l of listeners) l();
}

/** Switch the launcher's language; everything rendered with `useLanguage` (or a parent of it) re-renders. */
export function setLanguage(id: LanguageId): void {
  if (id === current) return;
  current = id;
  changed();
}

/**
 * The customer's replacements for the launcher's text (a template's `textOverrides` value): `t` shows them in their
 * language. A text that breaks a rule (`launcherTextProblems`) is ignored, so the built-in one shows. Re-renders like
 * a language switch.
 */
export function setTextOverrides(value: unknown): void {
  overrides = usableOverrides(value);
  changed();
}

export function getLanguage(): LanguageId {
  return current;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const getRevision = () => revision;

/** The current language, re-rendering the component when it (or the text overrides) changes. */
export function useLanguage(): LanguageId {
  useSyncExternalStore(subscribe, getRevision, getRevision);
  return current;
}

/** The `LANGUAGES` entry of `id` (default: the current language). */
export function languageInfo(id: LanguageId = current): Language {
  return LANGUAGES.find((l) => l.id === id) ?? ENGLISH;
}

/** Set `lang` and `dir` on `root` (default `<html>`), so the layout and the browser's text handling follow. */
export function applyDocumentLanguage(id: LanguageId, root: HTMLElement = document.documentElement): void {
  root.lang = id;
  root.dir = languageInfo(id).dir;
}

/**
 * The UI string for `key`: the customer's override in the current language, else the built-in text of the current
 * language, else English; each `{name}` replaced by `vars[name]`.
 */
export function t(key: MessageKey, vars?: Record<string, string | number>): string {
  const msg = overrides[current]?.[key] ?? TABLES[current][key] ?? en[key];
  if (!vars) return msg;
  return msg.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

/**
 * `text` isolated left to right (Unicode LRI … PDI) when the current language is right to left, so a version, size or
 * time inside a Hebrew sentence keeps its order (`412 / 660 MB`, not `MB 660 / 412`); unchanged otherwise.
 */
export function ltr(text: string): string {
  return languageInfo().dir === "rtl" ? `\u2066${text}\u2069` : text;
}

/** `Intl` options every launcher number uses: Latin digits in every language. */
export const LATIN_DIGITS = { numberingSystem: "latn" } as const;
