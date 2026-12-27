import { useEffect, useState } from "react";
import type { Choices, LaunchOption } from "../core";
import type { PrefsController } from "../hooks/usePrefs";
import { t } from "../i18n";
import { errorText } from "../i18n/errors";
import { codePointLength, compileLaunchPattern } from "../pattern";
import { SettingsRow } from "./SettingsRow";
import { Input } from "./ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Switch } from "./ui/switch";
import { cn } from "./ui/cn";

export interface LaunchOptionFieldProps {
  /** The game the option belongs to. */
  gameId: string;
  option: LaunchOption;
  prefs: PrefsController;
  /** On the launcher's page: the control with its name (in a picker, beside a switch, above a box), without the help. */
  bare?: boolean;
}

/** Why `value` is not acceptable for a text option, or null. Mirrors the core's check. */
export function textError(option: Extract<LaunchOption, { kind: "text" }>, value: string): string | null {
  if (codePointLength(value) > option.maxLength) return t("game.tooLong", { max: option.maxLength });
  // The dialect checkTemplate uses; a pattern outside it never reaches a build, and the core re-checks on save.
  const re = compileLaunchPattern(option.pattern);
  if (!re) return null;
  return re.test(value) ? null : t("game.invalidValue");
}

function current(option: LaunchOption, choices: Choices | undefined) {
  const v = choices?.[option.id];
  if (option.kind === "checkbox") return typeof v === "boolean" ? v : option.default;
  return typeof v === "string" ? v : option.default;
}

/** One launch option as a switch, a select or a text box, saved through `set_prefs`. */
export function LaunchOptionField({ gameId, option, prefs, bare = false }: LaunchOptionFieldProps) {
  const [error, setError] = useState<string>();
  const saved = current(option, prefs.prefs?.gameChoices?.[gameId]);
  const [draft, setDraft] = useState(String(saved));
  useEffect(() => setDraft(String(saved)), [saved]);

  const id = `launch-option-${gameId}-${option.id}`;
  const disabled = !prefs.prefs;
  const save = async (value: boolean | string) => {
    setError(undefined);
    const err = await prefs.save({ gameChoices: { [gameId]: { [option.id]: value } } });
    if (err) setError(errorText(err).text);
  };

  let control;
  if (option.kind === "checkbox") {
    control = (
      <Switch
        id={id}
        aria-describedby={bare ? undefined : `${id}-help`}
        checked={saved === true}
        disabled={disabled}
        onCheckedChange={(v) => void save(v)}
      />
    );
  } else if (option.kind === "select") {
    control = (
      <Select value={String(saved)} disabled={disabled} onValueChange={(v) => void save(v)}>
        <SelectTrigger
          id={id}
          aria-label={bare ? option.label : undefined}
          aria-describedby={bare ? undefined : `${id}-help`}
          className={cn("w-full min-w-0", bare && "h-full min-h-11 rounded-[inherit] bg-panel/80 px-3.5 py-1 text-start hover:bg-panel")}
        >
          <span className={cn("min-w-0", bare ? "flex flex-1 flex-col" : "truncate")}>
            {bare && (
              <bdi className="truncate text-[0.72em] font-semibold tracking-[0.14em] uppercase opacity-60 rtl:tracking-normal">{option.label}</bdi>
            )}
            <span className={cn(bare && "truncate text-[length:1em] font-semibold")}>
              <SelectValue />
            </span>
          </span>
        </SelectTrigger>
        <SelectContent>
          {option.choices.map((c) => (
            <SelectItem key={c.id} value={c.id}>
              <bdi>{c.label}</bdi>
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  } else {
    const commit = () => {
      if (draft === saved) {
        setError(undefined);
        return;
      }
      const bad = textError(option, draft);
      if (bad) setError(bad);
      else void save(draft);
    };
    control = (
      <Input
        id={id}
        aria-describedby={bare ? undefined : `${id}-help`}
        aria-invalid={error ? true : undefined}
        className={bare ? "w-full" : "w-44"}
        value={draft}
        disabled={disabled}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
        }}
      />
    );
  }

  if (bare) {
    if (option.kind === "select")
      return (
        <div className="flex h-full min-w-0 flex-col gap-1 rounded-[inherit]">
          {control}
          {error && (
            <p role="alert" className="text-xs text-destructive">
              {error}
            </p>
          )}
        </div>
      );
    return (
      <div className={cn("flex min-w-0", option.kind === "checkbox" ? "items-center justify-between gap-3" : "flex-col gap-1")}>
        <label htmlFor={id} className={cn("min-w-0 truncate", option.kind === "checkbox" ? "text-sm" : "text-xs opacity-75")}>
          <bdi>{option.label}</bdi>
        </label>
        {control}
        {error && (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        )}
      </div>
    );
  }
  return (
    <SettingsRow label={<bdi>{option.label}</bdi>} htmlFor={id} help={t("game.optionHelp")} error={error}>
      {control}
    </SettingsRow>
  );
}
