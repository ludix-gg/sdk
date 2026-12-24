import { useSyncExternalStore } from "react";
import { en, type MessageKey } from "./en";
import { LANGUAGES, languagesOf, matchLanguage, type Language, type LanguagesValue } from "./languages";
import { BUILT_IN, usableOverrides, type TextOverrides } from "./text";

export type { MessageKey };
export type { KnownLanguage } from "./language-data";
export type { Language, LanguagesSpec, LanguagesValue, OfferedLanguage } from "./languages";
export { isLanguageTag, LANGUAGES, languagesOf, languagesProblems, languagesSpec, matchLanguage } from "./languages";
export type { LauncherTextSpec, TextOverrides } from "./text";
export { launcherTextProblems, launcherTextSpec, MAX_TEXT_LENGTH, overrideProblem, placeholdersOf, RENAMED } from "./text";

/** A language id: one of the ready-made ones (`en`, `he`, `es`, `pt-BR`) or a customer's own tag. */
export type LanguageId = string;

const TABLES: Readonly<Record<string, Record<MessageKey, string>>> = BUILT_IN;

let offered: readonly Language[] = LANGUAGES;
let showFlags = false;
let configured: string | undefined;

/**
 * The customer's `languages` value: which languages the launcher offers from now on, and whether the picker shows flags.
 * Without one (or with one that breaks a rule), the ready-made languages without flags. `useLauncherLanguage` calls it.
 */
export function configureLanguages(value?: unknown): void {
  const key = value === undefined ? undefined : JSON.stringify(value);
  if (key === configured) return;
  configured = key;
  offered = languagesOf(value);
  showFlags = offered !== LANGUAGES && (value as LanguagesValue).flags === true;
  changed();
}

/** The languages the launcher offers, in picker order. */
export function offeredLanguages(): readonly Language[] {
  return offered;
}

/** True when the customer turned the picker's flags on. */
export function flagsShown(): boolean {
  return showFlags;
}

/**
 * The language to show: the player's stored choice (`pref`, empty for none) if it maps to an offered language, else
 * the first system language (`navigator.languages`) that does, else the customer's `fallback`, else the first offered.
 * All match loosely (`he-IL` → `he`, a template option's `pt-br` → `pt-BR`; see `matchLanguage`).
 */
export function resolveLanguage(pref: string, system: readonly string[], fallback: string): LanguageId {
  for (const tag of [pref, ...system, fallback]) {
    const id = tag ? matchLanguage(tag, offered) : undefined;
    if (id) return id;
  }
  return offered[0]!.id;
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

/** What the launcher knows of language `id` (default: the current one): the offered entry, else the ready-made one. */
export function languageInfo(id: LanguageId = current): Language {
  return offered.find((l) => l.id === id) ?? LANGUAGES.find((l) => l.id === id) ?? LANGUAGES[0]!;
}

/** Set `lang` and `dir` on `root` (default `<html>`), so the layout and the browser's text handling follow. */
export function applyDocumentLanguage(id: LanguageId, root: HTMLElement = document.documentElement): void {
  root.lang = id;
  root.dir = languageInfo(id).dir;
}

/** `o[k]` of its own: a language tag can be any word, `constructor` too. */
const own = <T,>(o: Readonly<Record<string, T>>, k: string): T | undefined => (Object.hasOwn(o, k) ? o[k] : undefined);

/**
 * The UI string for `key`: the customer's override in the current language, else the built-in text of the current
 * language (a customer's own language has none), else English; each `{name}` replaced by `vars[name]`.
 */
export function t(key: MessageKey, vars?: Record<string, string | number>): string {
  const msg = own(overrides, current)?.[key] ?? own(TABLES, current)?.[key] ?? en[key];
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

/**
 * Everything the launcher shows in a customer's own language (its name and their texts), or undefined for a ready-made
 * language, whose fonts are chosen for it.
 */
export function ownLanguageText(id: LanguageId = current): string | undefined {
  if (Object.hasOwn(TABLES, id)) return undefined;
  return [languageInfo(id).label, ...Object.values(own(overrides, id) ?? {})].join(" ");
}

/** `Intl` options every launcher number uses: Latin digits in every language. */
export const LATIN_DIGITS = { numberingSystem: "latn" } as const;
