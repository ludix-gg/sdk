// A `gradient` option value: `{angle, stops: [{color, at}, …]}`. The same rules as `_check_gradient` in
// templates/ludix_templates/validate.py, with the same messages; the console's form mirrors them.
import type { CheckError } from "./check";

export interface GradientStop {
  /** `#rrggbb`. */
  color: string;
  /** Position along the line, 0 to 100 (%), never before the previous stop. */
  at: number;
}

export interface Gradient {
  /** CSS degrees, 0 to 359 (0 is bottom to top, 90 left to right). */
  angle: number;
  /** 2 to 4 stops. */
  stops: GradientStop[];
}

const COLOR = /^#[0-9a-fA-F]{6}$/;
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const hasExactly = (v: Record<string, unknown>, keys: string[]) =>
  Object.keys(v).length === keys.length && keys.every((k) => Object.hasOwn(v, k));
const wholeIn = (v: unknown, lo: number, hi: number): v is number => Number.isInteger(v) && (v as number) >= lo && (v as number) <= hi;

/** What is wrong with `v` as a gradient value, reported under `path`; empty when it is good. */
export function gradientProblems(v: unknown, path: string): CheckError[] {
  if (!isObj(v) || !hasExactly(v, ["angle", "stops"])) return [{ path, message: "must be a gradient: {angle, stops}" }];
  const out: CheckError[] = [];
  if (!wholeIn(v.angle, 0, 359)) out.push({ path: `${path}/angle`, message: "must be a whole number of degrees from 0 to 359" });
  const stops = v.stops;
  if (!Array.isArray(stops) || stops.length < 2 || stops.length > 4) {
    out.push({ path: `${path}/stops`, message: "must have 2 to 4 stops" });
    return out;
  }
  let prev: number | undefined;
  stops.forEach((s, i) => {
    const sp = `${path}/stops/${i}`;
    if (!isObj(s) || !hasExactly(s, ["color", "at"])) {
      out.push({ path: sp, message: "must be a stop: {color, at}" });
      prev = undefined;
      return;
    }
    if (typeof s.color !== "string" || !COLOR.test(s.color)) out.push({ path: `${sp}/color`, message: "must be a #rrggbb colour" });
    if (!wholeIn(s.at, 0, 100)) {
      out.push({ path: `${sp}/at`, message: "must be a whole number from 0 to 100" });
      prev = undefined;
      return;
    }
    if (prev !== undefined && s.at < prev) out.push({ path: `${sp}/at`, message: "must not be before the previous stop" });
    prev = s.at;
  });
  return out;
}

/** True when `v` is a good gradient value. */
export const isGradient = (v: unknown): v is Gradient => gradientProblems(v, "").length === 0;

/** `linear-gradient(<angle>deg, <color> <at>%, …)`. */
export function gradientCss(g: Gradient): string {
  return `linear-gradient(${g.angle}deg, ${g.stops.map((s) => `${s.color.toLowerCase()} ${s.at}%`).join(", ")})`;
}

function luminance(hex: string): number {
  const lin = (i: number) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(1) + 0.7152 * lin(3) + 0.0722 * lin(5);
}

/**
 * The text colour for text over `g`: black or white, whichever has the better worst-case WCAG contrast across the
 * stops (text can sit over any part of the fill).
 */
export function gradientForeground(g: Gradient): "#000000" | "#ffffff" {
  const ls = g.stops.map((s) => luminance(s.color));
  const white = Math.min(...ls.map((l) => 1.05 / (l + 0.05)));
  const black = Math.min(...ls.map((l) => (l + 0.05) / 0.05));
  return black > white ? "#000000" : "#ffffff";
}

/**
 * Paint Play and the progress bar's fill with `g`: sets `--accent-fill` and `--accent-fill-foreground` and the
 * `data-accent-fill` attribute on `el` (default: `<html>`). Without a good gradient (missing, or removed in the
 * editor) it clears them, and both go back to the solid accent. Call it on every config change.
 */
export function applyAccentGradient(g: Gradient | undefined | null, el: HTMLElement = document.documentElement): void {
  if (g && isGradient(g)) {
    el.style.setProperty("--accent-fill", gradientCss(g));
    el.style.setProperty("--accent-fill-foreground", gradientForeground(g));
    el.setAttribute("data-accent-fill", "");
  } else {
    el.style.removeProperty("--accent-fill");
    el.style.removeProperty("--accent-fill-foreground");
    el.removeAttribute("data-accent-fill");
  }
}
