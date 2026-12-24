import catalogue from "../../../spec/fonts.json";

/** The display font a template's `titleFont` option picks: the wordmark, headings and the Play label. */
export type TitleFont = "fantasy" | "scifi" | "modern";

/**
 * CSS font-family stacks; the fonts are bundled by `styles.css` (@fontsource, OFL), never loaded from the web. Each has
 * a Hebrew face second (only its Hebrew subset is bundled), so Hebrew text keeps the title font's feel, and a font
 * without Cyrillic (or without Polish and Turkish letters) has Inter or Source Serif 4 third for those letters.
 */
export const TITLE_FONTS: Record<TitleFont, string> = {
  fantasy: '"Cinzel", "Frank Ruhl Libre", "Source Serif 4", "Times New Roman", serif',
  scifi: '"Orbitron", "Heebo", "Inter", "Segoe UI", sans-serif',
  modern: '"Inter Tight", "Heebo", "Segoe UI", sans-serif',
};

/** Set `--lk-display` (the `font-display` utility) on `el` (default `<html>`); unknown values use `modern`. */
export function applyTitleFont(font: unknown, el: HTMLElement = document.documentElement): void {
  const f = typeof font === "string" && font in TITLE_FONTS ? (font as TitleFont) : "modern";
  el.style.setProperty("--lk-display", TITLE_FONTS[f]);
}

/** One font of `sdk/spec/fonts.json`, the catalogue a `font` option picks from. */
export interface FontInfo {
  id: string;
  family: string;
  kind: "display" | "text";
  /** The family Hebrew text falls back to. */
  hebrew: string;
}

/** Every font a `font` option may offer, all bundled by `styles.css`. */
export const FONTS: readonly FontInfo[] = catalogue.fonts as FontInfo[];

/** What `applyFont` sets: the display font (`--lk-display`, headings) or the text font (`--lk-body`). */
export type FontRole = "display" | "text";

const DEFAULTS: Record<FontRole, string> = { display: "modern", text: "inter" };
const SERIF = new Set(["Cinzel", "Playfair Display", "Source Serif 4"]);
/** Fonts with Cyrillic (and Latin Extended): the bundled subsets of `styles.css`. */
const CYRILLIC = new Set(["Inter", "Inter Tight", "Nunito", "Playfair Display", "Source Serif 4"]);

/**
 * The CSS font-family stack of a catalogue font: the font, its Hebrew fallback, a bundled font of the same kind for
 * Cyrillic when it has none (Source Serif 4 for serifs, Inter otherwise; they also cover Orbitron's missing Polish and
 * Turkish letters), then a system family.
 */
export function fontStack(f: FontInfo): string {
  const generic = SERIF.has(f.family) ? '"Times New Roman", serif' : '"Segoe UI", sans-serif';
  const hebrew = f.hebrew && f.hebrew !== f.family ? `, "${f.hebrew}"` : "";
  const cyrillic = CYRILLIC.has(f.family) ? "" : SERIF.has(f.family) ? ', "Source Serif 4"' : ', "Inter"';
  return `"${f.family}"${hebrew}${cyrillic}, ${generic}`;
}

/**
 * Set the display font (`role: "display"`: `--lk-display`, the `font-display` utility) or the text font (`role: "text"`:
 * `--lk-body`, the body and the `font-body` utility) on `el` (default `<html>`) from a `font` option's value. An id not
 * in the catalogue uses the role's default (`modern` / `inter`).
 */
export function applyFont(role: FontRole, id: unknown, el: HTMLElement = document.documentElement): void {
  const f = FONTS.find((x) => x.id === id) ?? FONTS.find((x) => x.id === DEFAULTS[role])!;
  el.style.setProperty(role === "display" ? "--lk-display" : "--lk-body", fontStack(f));
}
