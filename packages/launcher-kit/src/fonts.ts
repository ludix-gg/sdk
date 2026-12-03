/** The display font a template's `titleFont` option picks: the wordmark, headings and the Play label. */
export type TitleFont = "fantasy" | "scifi" | "modern";

/** CSS font-family stacks; the fonts are bundled by `styles.css` (@fontsource, OFL), never loaded from the web. */
export const TITLE_FONTS: Record<TitleFont, string> = {
  fantasy: '"Cinzel", "Times New Roman", serif',
  scifi: '"Orbitron", "Segoe UI", sans-serif',
  modern: '"Inter Tight", "Segoe UI", sans-serif',
};

/** Set `--lk-display` (the `font-display` utility) on `el` (default `<html>`); unknown values use `modern`. */
export function applyTitleFont(font: unknown, el: HTMLElement = document.documentElement): void {
  const f = typeof font === "string" && font in TITLE_FONTS ? (font as TitleFont) : "modern";
  el.style.setProperty("--lk-display", TITLE_FONTS[f]);
}
