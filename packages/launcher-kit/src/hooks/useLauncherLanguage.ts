import { useLayoutEffect } from "react";
import { applyDocumentLanguage, fallbackLanguage, LANGUAGES, rememberFallbackLanguage, resolveLanguage, setLanguage, setTextOverrides, useLanguage, type LanguageId } from "../i18n";
import { core } from "../core";
import { usePrefs } from "./usePrefs";

/** The system's languages, most preferred first (WebView2: the Windows display language). */
export function systemLanguages(): readonly string[] {
  if (typeof navigator === "undefined") return [];
  return navigator.languages?.length ? navigator.languages : navigator.language ? [navigator.language] : [];
}

let previewPick: LanguageId | undefined;
let lastPref = "";

/** True for one of the launcher's language ids (`en`, `he`, `es`, `pt-BR`). */
export function isLanguageId(v: unknown): v is LanguageId {
  return typeof v === "string" && LANGUAGES.some((l) => l.id === v);
}

/**
 * Previews only (the console editor, the site's embeds): show `id` as if the player had chosen it, over any stored
 * choice; `undefined` goes back to the usual order. Never saved.
 */
export function setPreviewLanguage(id: LanguageId | undefined): void {
  previewPick = id;
  switchLanguage(lastPref, fallbackLanguage());
}

/** The language a preview shows (`setPreviewLanguage`), if any. */
export function previewLanguage(): LanguageId | undefined {
  return previewPick;
}

/**
 * Show the launcher in `pref` (the player's stored choice, empty for none), else the system language, else
 * `fallback` (the customer's): switches the kit's text and sets `<html lang dir>`. Returns the language shown.
 */
export function switchLanguage(pref: string, fallback: string): LanguageId {
  lastPref = pref;
  const id = previewPick ?? resolveLanguage(pref, systemLanguages(), fallback);
  setLanguage(id);
  applyDocumentLanguage(id);
  return id;
}

/**
 * Call once at the template's root, with the customer's fallback language (the template's `language` option) and
 * their text overrides (its `textOverrides` value, if the template has one): applies the player's stored choice once
 * the prefs load (the system language until then). Changes made in Settings switch at once through the picker.
 * Returns the current language, re-rendering when it (or the overrides) changes.
 */
export function useLauncherLanguage(fallback: string, overrides?: unknown): LanguageId {
  const { prefs, loadError } = usePrefs();
  const stored = prefs?.language ?? "";
  const loaded = prefs !== undefined || loadError !== undefined;
  // Read by the picker's "System default" while rendering, so set it before any child renders.
  rememberFallbackLanguage(fallback);
  // Before paint: the first frame is already in the system language (and direction).
  useLayoutEffect(() => {
    const id = switchLanguage(stored, fallback);
    // The core asks some questions itself (an invite link's native dialog): in the language the page shows. An older
    // core, or a preview without one, doesn't have the command.
    core.setUiLanguage(id).catch(() => {});
  }, [stored, fallback, loaded]);
  // A preview sends new values as new objects; compare by content so an unchanged value doesn't re-render.
  const overridesKey = JSON.stringify(overrides ?? {});
  useLayoutEffect(() => {
    setTextOverrides(JSON.parse(overridesKey));
  }, [overridesKey]);
  return useLanguage();
}
