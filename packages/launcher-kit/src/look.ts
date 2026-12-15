import { useLayoutEffect, useState } from "react";

/** A `theme` option's value. */
export type ThemeMode = "dark" | "light" | "system";
/** What the page shows: `system` resolved through the computer's setting. */
export type EffectiveTheme = "dark" | "light";

const LIGHT_QUERY = "(prefers-color-scheme: light)";

function systemTheme(): EffectiveTheme {
  return typeof matchMedia === "function" && matchMedia(LIGHT_QUERY).matches ? "light" : "dark";
}

/** `mode` resolved: `system` follows the computer; anything unknown is dark (a template without a theme option). */
export function effectiveTheme(mode: unknown): EffectiveTheme {
  if (mode === "light") return "light";
  if (mode === "system") return systemTheme();
  return "dark";
}

/** Sets data-theme on `el` now and, for `system`, on each change; returns the effective theme and a stop function. */
function follow(mode: unknown, el: HTMLElement, onChange?: (theme: EffectiveTheme) => void): [EffectiveTheme, () => void] {
  const now = effectiveTheme(mode);
  el.dataset.theme = now;
  if (mode !== "system" || typeof matchMedia !== "function") return [now, () => {}];
  const mq = matchMedia(LIGHT_QUERY);
  const listener = () => {
    const t: EffectiveTheme = mq.matches ? "light" : "dark";
    el.dataset.theme = t;
    onChange?.(t);
  };
  mq.addEventListener("change", listener);
  return [now, () => mq.removeEventListener("change", listener)];
}

let stopApplied: (() => void) | null = null;

/**
 * Set `data-theme="dark" | "light"` on `el` (default `<html>`) from a `theme` option's value. With `system` it follows
 * the computer's setting live and calls `onChange` with each new effective theme (re-apply the palette there). A later
 * `applyTheme` call replaces the earlier one's listener (a `useTheme` keeps its own). Returns the effective theme now.
 * Use one of the two per element.
 */
export function applyTheme(
  mode: unknown,
  el: HTMLElement = document.documentElement,
  onChange?: (theme: EffectiveTheme) => void,
): EffectiveTheme {
  stopApplied?.();
  const [now, stop] = follow(mode, el, onChange);
  stopApplied = stop;
  return now;
}

/**
 * The effective theme of a `theme` value for React: sets it on `el` (default `<html>`) like `applyTheme` and
 * re-renders when `system` flips. Each hook has its own listener, removed on unmount. Pass the result to
 * `applyPalette`.
 */
export function useTheme(mode: unknown, el?: HTMLElement): EffectiveTheme {
  const [theme, setTheme] = useState<EffectiveTheme>(() => effectiveTheme(mode));
  useLayoutEffect(() => {
    const [now, stop] = follow(mode, el ?? document.documentElement, setTheme);
    setTheme(now);
    return stop;
  }, [mode, el]);
  return theme;
}

/** A palette role as `template.json` declares it. */
export interface PaletteRole {
  id: string;
  label?: string;
  default: { dark: string; light: string };
}

/** The part of a `palette` option `applyPalette` reads. */
export interface PaletteOption {
  roles: readonly PaletteRole[];
}

/** A `palette` option's value: per mode, role id → `#rrggbb`; missing roles use their default. */
export type PaletteValue = { dark?: Record<string, string>; light?: Record<string, string> };

const HEX = /^#[0-9a-fA-F]{6}$/;

/** The CSS variable of a role: `--lk-<id in kebab-case>` (`mutedForeground` → `--lk-muted-foreground`). */
export function paletteVar(role: string): string {
  return `--lk-${role.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`;
}

/** Role → colour for `mode`: the value's colour when it is `#rrggbb`, else the role's default. */
export function paletteColours(option: PaletteOption, value: unknown, mode: EffectiveTheme): Record<string, string> {
  const own = typeof value === "object" && value !== null ? (value as Record<string, unknown>)[mode] : undefined;
  const set = typeof own === "object" && own !== null ? (own as Record<string, unknown>) : {};
  const out: Record<string, string> = {};
  for (const r of option.roles) {
    const v = set[r.id];
    out[r.id] = typeof v === "string" && HEX.test(v) ? v : r.default[mode];
  }
  return out;
}

/**
 * Set the palette's colour variables for the effective `mode` on `el` (default `<html>`, so dialogs in portals get them
 * too): each role's `--lk-<role>` from the value, else its default. `system` is resolved through the computer's setting.
 */
export function applyPalette(
  option: PaletteOption,
  value: unknown,
  mode: ThemeMode | EffectiveTheme,
  el: HTMLElement = document.documentElement,
): void {
  const effective = mode === "system" ? systemTheme() : mode;
  for (const [role, colour] of Object.entries(paletteColours(option, value, effective))) {
    el.style.setProperty(paletteVar(role), colour);
  }
}
