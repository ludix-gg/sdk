import { useEffect } from "react";
import { applyDocumentLanguage, resolveLanguage, setLanguage, useLanguage, type LanguageId } from "../i18n";
import { usePrefs } from "./usePrefs";

/** The system's languages, most preferred first (WebView2: the Windows display language). */
export function systemLanguages(): readonly string[] {
  if (typeof navigator === "undefined") return [];
  return navigator.languages?.length ? navigator.languages : navigator.language ? [navigator.language] : [];
}

/**
 * Show the launcher in `pref` (the player's stored choice, empty for none), else the system language, else
 * `fallback` (the customer's): switches the kit's text and sets `<html lang dir>`. Returns the language shown.
 */
export function switchLanguage(pref: string, fallback: string): LanguageId {
  const id = resolveLanguage(pref, systemLanguages(), fallback);
  setLanguage(id);
  applyDocumentLanguage(id);
  return id;
}

/**
 * Call once at the template's root, with the customer's fallback language (the template's `language` option):
 * applies the player's stored choice once the prefs load (the system language until then). Changes made in
 * Settings switch at once through the picker. Returns the current language, re-rendering when it changes.
 */
export function useLauncherLanguage(fallback: string): LanguageId {
  const { prefs, loadError } = usePrefs();
  const stored = prefs?.language ?? "";
  const loaded = prefs !== undefined || loadError !== undefined;
  useEffect(() => {
    switchLanguage(stored, fallback);
  }, [stored, fallback, loaded]);
  return useLanguage();
}
