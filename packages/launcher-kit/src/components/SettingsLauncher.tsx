import { useState } from "react";
import type { Prefs } from "../core";
import { usePrefs } from "../hooks/usePrefs";
import { LANGUAGES, t } from "../i18n";
import { SettingsRow } from "./SettingsRow";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Switch } from "./ui/switch";

export interface Language {
  id: string;
  label: string;
}

export interface SettingsLauncherProps {
  /** Languages offered (default: the kit's, English only in v1). */
  languages?: readonly Language[];
  /** Used when the player has not picked one. */
  defaultLanguage?: string;
}

type Key = "closeOnPlay" | "language" | "autostart";

/** Settings → Launcher: close on Play, language, start with Windows. */
export function SettingsLauncher({ languages = LANGUAGES, defaultLanguage = "en" }: SettingsLauncherProps) {
  const { prefs, loadError, save } = usePrefs();
  const [errors, setErrors] = useState<Partial<Record<Key, string>>>({});
  const disabled = !prefs;

  const set = async <K extends Key>(key: K, value: Prefs[K]) => {
    setErrors((e) => ({ ...e, [key]: undefined }));
    const err = await save({ [key]: value });
    if (err) setErrors((e) => ({ ...e, [key]: err.message }));
  };

  return (
    <div>
      {loadError && (
        <p role="alert" className="py-2 text-xs text-destructive">
          {t("prefs.loadFailed", { message: loadError.message })}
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
      <SettingsRow
        label={t("launcher.language")}
        htmlFor="pref-language"
        help={t("launcher.languageHelp")}
        error={errors.language}
      >
        <Select
          value={prefs?.language || defaultLanguage}
          disabled={disabled}
          onValueChange={(v) => void set("language", v)}
        >
          <SelectTrigger id="pref-language">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {languages.map((l) => (
              <SelectItem key={l.id} value={l.id}>
                {l.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </SettingsRow>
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
    </div>
  );
}
