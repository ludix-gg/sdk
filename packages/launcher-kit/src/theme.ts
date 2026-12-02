import type { CSSProperties } from "react";

/** Accent used when a template's colour is missing or not a hex colour. */
export const DEFAULT_ACCENT = "#8b5cf6";

export interface AccentVars {
  "--accent": string;
  "--accent-foreground": string;
  "--accent-hover": string;
  "--accent-glow": string;
}

type Rgb = [number, number, number];

function parseHex(hex: unknown): Rgb | null {
  if (typeof hex !== "string") return null;
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return null;
  let h = m[1]!;
  if (h.length === 3) h = [...h].map((c) => c + c).join("");
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as Rgb;
}

const toHex = (rgb: Rgb) => `#${rgb.map((c) => c.toString(16).padStart(2, "0")).join("")}`;

/** WCAG relative luminance, 0 (black) to 1 (white). */
function luminance([r, g, b]: Rgb): number {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

/**
 * CSS variables for an accent colour: the colour, its text colour (white, or near-black on a
 * light accent), a hover shade 15% towards white and a glow (the colour at 45% opacity). A
 * template sets them on its root: `<div style={accentVars(values.accentColor)}>`.
 */
export function accentVars(hex: unknown): AccentVars & CSSProperties {
  const rgb = parseHex(hex) ?? parseHex(DEFAULT_ACCENT)!;
  const hover = rgb.map((c) => Math.round(c + (255 - c) * 0.15)) as Rgb;
  return {
    "--accent": toHex(rgb),
    "--accent-foreground": luminance(rgb) > 0.4 ? "#0b0a12" : "#ffffff",
    "--accent-hover": toHex(hover),
    "--accent-glow": `rgba(${rgb.join(", ")}, 0.45)`,
  };
}

/**
 * Set the accent variables on `el` (default: `<html>`). Prefer this over a root `style` when
 * the page uses the kit's dialogs or selects: they render in portals under `<body>`, outside
 * the template's root element, and only inherit variables set on `<html>`.
 */
export function applyAccent(hex: unknown, el: HTMLElement = document.documentElement): void {
  for (const [k, v] of Object.entries(accentVars(hex))) el.style.setProperty(k, v);
}
