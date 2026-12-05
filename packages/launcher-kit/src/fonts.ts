/** The display font a template's `titleFont` option picks: the wordmark, headings and the Play label. */
export type TitleFont = "fantasy" | "scifi" | "modern";

/**
 * CSS font-family stacks; the fonts are bundled by `styles.css` (@fontsource, OFL), never loaded from the web. Each has
 * a Hebrew face second (only its Hebrew subset is bundled), so Hebrew text keeps the title font's feel.
 */
export const TITLE_FONTS: Record<TitleFont, string> = {
  fantasy: '"Cinzel", "Frank Ruhl Libre", "Times New Roman", serif',
  scifi: '"Orbitron", "Heebo", "Segoe UI", sans-serif',
  modern: '"Inter Tight", "Heebo", "Segoe UI", sans-serif',
};

/** Set `--lk-display` (the `font-display` utility) on `el` (default `<html>`); unknown values use `modern`. */
export function applyTitleFont(font: unknown, el: HTMLElement = document.documentElement): void {
  const f = typeof font === "string" && font in TITLE_FONTS ? (font as TitleFont) : "modern";
  el.style.setProperty("--lk-display", TITLE_FONTS[f]);
}
