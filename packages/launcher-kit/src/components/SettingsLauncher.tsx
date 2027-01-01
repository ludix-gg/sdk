import { useState } from "react";
import type { Prefs } from "../core";
import { switchLanguage, systemLanguages } from "../hooks/useLauncherLanguage";
import { usePrefs } from "../hooks/usePrefs";
import { fallbackLanguage, flagsShown, languageInfo, matchLanguage, offeredLanguages, resolveLanguage, t, useLanguage, type Language } from "../i18n";
import { errorText } from "../i18n/errors";
import { Flag } from "./Flag";
import { KeptFiles } from "./KeptFiles";
import { SettingsRow } from "./SettingsRow";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Switch } from "./ui/switch";

export interface SettingsLauncherProps {
  /** Languages listed (default: the ones the launcher offers, `offeredLanguages()`). The row is left out for only one. */
  languages?: readonly (Pick<Language, "id" | "label"> & Partial<Pick<Language, "flag">>)[];
  /** The customer's fallback: shown when the player has not picked one and the system language isn't offered. */
  defaultLanguage?: string;
}

/** The picker's value for "no stored choice" (Radix's Select can't hold an empty value). */
const SYSTEM = "system";

type Key = "closeOnPlay" | "language" | "autostart";

/** Settings → Launcher: close on Play, language, start with Windows, and files kept from private games that ended (`KeptFiles`). */
export function SettingsLauncher({ languages: listed, defaultLanguage: given }: SettingsLauncherProps) {
  const defaultLanguage = given ?? fallbackLanguage();
  const { prefs, loadError, save } = usePrefs();
  const [errors, setErrors] = useState<Partial<Record<Key, string>>>({});
  const disabled = !prefs;

  const set = async <K extends Key>(key: K, value: Prefs[K]) => {
    setErrors((e) => ({ ...e, [key]: undefined }));
    const err = await save({ [key]: value });
    if (err) setErrors((e) => ({ ...e, [key]: errorText(err).text }));
    return err;
  };

  useLanguage();
  const languages = listed ?? offeredLanguages();
  const flags = flagsShown();
  const stored = prefs?.language ?? "";
  const systemName = languageInfo(resolveLanguage("", systemLanguages(), defaultLanguage)).label;
  const pickLanguage = async (value: string) => {
    const language = value === SYSTEM ? "" : value;
    if (!(await set("language", language))) switchLanguage(language, defaultLanguage);
  };

  return (
    <div>
      {loadError && (
        <p role="alert" className="py-2 text-xs text-destructive">
          {t("prefs.loadFailed", { message: errorText(loadError).text })}
        </p>
      )}
      <SettingsRow
        label={t("launcher.closeOnPlay")}
        htmlFor="pref-close-on-play"
        help={t("launcher.closeOnPlayHelp")}
        error={errors.closeOnPlay}
      >
        <Switch
          id="pref-close-on-play"
          checked={prefs?.closeOnPlay ?? false}
          disabled={disabled}
          onCheckedChange={(v) => void set("closeOnPlay", v)}
        />
      </SettingsRow>
      {languages.length > 1 && (
        <SettingsRow
          label={t("launcher.language")}
          htmlFor="pref-language"
          help={t("launcher.languageHelp")}
          error={errors.language}
        >
          <Select
            value={(stored && matchLanguage(stored, languages)) || SYSTEM}
            disabled={disabled}
            onValueChange={(v) => void pickLanguage(v)}
          >
            <SelectTrigger id="pref-language" className="w-full min-w-0">
              <span className="min-w-0 truncate">
                <SelectValue />
              </span>
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={SYSTEM}>{t("launcher.systemDefault", { language: systemName })}</SelectItem>
              {languages.map((l) => (
                <SelectItem key={l.id} value={l.id}>
                  {flags ? (
                    <span className="flex min-w-0 items-center gap-2">
                      <Flag code={l.flag ?? null} />
                      <span className="min-w-0 truncate">{l.label}</span>
                    </span>
                  ) : (
                    l.label
                  )}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </SettingsRow>
      )}
      <SettingsRow
        label={t("launcher.autostart")}
        htmlFor="pref-autostart"
        help={t("launcher.autostartHelp")}
        error={errors.autostart}
      >
        <Switch
          id="pref-autostart"
          checked={prefs?.autostart ?? false}
          disabled={disabled}
          onCheckedChange={(v) => void set("autostart", v)}
        />
      </SettingsRow>
      <KeptFiles />
    </div>
  );
}
