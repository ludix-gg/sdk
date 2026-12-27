import catalogue from "../../../spec/fonts.json";
import { FONT_LETTERS } from "./font-coverage";
import { ownLanguageText } from "./i18n";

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

/** The CSS font-family stack of a catalogue font: the font, its Hebrew fallback, then a system family. */
export function fontStack(f: FontInfo): string {
  const generic = SERIF.has(f.family) ? '"Times New Roman", serif' : '"Segoe UI", sans-serif';
  const hebrew = f.hebrew && f.hebrew !== f.family ? `, "${f.hebrew}"` : "";
  return `"${f.family}"${hebrew}, ${generic}`;
}

/** The Windows font: it has the letters of most alphabets, and Windows picks one font per alphabet for the others. */
export const SYSTEM_STACK = '"Segoe UI", sans-serif';

const letters = new Map<string, readonly (readonly [number, number])[]>();
function lettersOf(family: string) {
  let r = letters.get(family);
  if (!r) {
    r = (FONT_LETTERS[family] ?? "").split(" ").filter(Boolean).map((x) => {
      const [from, to = from] = x.split("-").map((h) => parseInt(h, 16));
      return [from!, to!] as const;
    });
    letters.set(family, r);
  }
  return r;
}

const LETTER = /[\p{L}\p{M}\p{N}]/u;
/** Alphabets whose letters join, or hang from one line: space between them breaks words apart. */
const JOINED =
  /[\p{Script=Arabic}\p{Script=Syriac}\p{Script=Mongolian}\p{Script=Nko}\p{Script=Devanagari}\p{Script=Bengali}\p{Script=Gurmukhi}]/u;

/** Whether `f` (with its Hebrew companion) has every letter of `text`, in capitals too: titles are often set in them. */
export function fontCovers(f: FontInfo, text: string): boolean {
  const ranges = [...lettersOf(f.family), ...lettersOf(f.hebrew)];
  for (const ch of new Set((text + text.toUpperCase()).normalize("NFC"))) {
    const c = ch.codePointAt(0)!;
    if (LETTER.test(ch) && !ranges.some(([from, to]) => c >= from && c <= to)) return false;
  }
  return true;
}

function fontFor(role: FontRole, id: unknown): FontInfo {
  return FONTS.find((x) => x.id === id) ?? FONTS.find((x) => x.id === DEFAULTS[role])!;
}

/**
 * The style of a title in the customer's own words (the server name) set in display font `id`. When the font lacks any
 * of its letters, the whole title is in the Windows font, never letter by letter. When it has them all, the title keeps
 * the font even while the Windows font stands in for the current language (empty when it doesn't).
 */
export function titleStyle(id: unknown, title: string): { fontFamily?: string; letterSpacing?: number } {
  const font = fontFor("display", id);
  const fontFamily = !fontCovers(font, title) ? SYSTEM_STACK : languageStack(font) === SYSTEM_STACK ? fontStack(font) : undefined;
  return {
    ...(fontFamily === undefined ? {} : { fontFamily }),
    ...(JOINED.test(title) ? { letterSpacing: 0 } : {}),
  };
}

/** The stack for the launcher's texts in the current language: `font`, or the Windows font when it lacks letters. */
function languageStack(font: FontInfo): string {
  const text = ownLanguageText();
  return text === undefined || fontCovers(font, text) ? fontStack(font) : SYSTEM_STACK;
}

const applied = new Map<FontRole, { font: FontInfo; el: HTMLElement }>();

function setFont(role: FontRole, { font, el }: { font: FontInfo; el: HTMLElement }): void {
  el.style.setProperty(role === "display" ? "--lk-display" : "--lk-body", languageStack(font));
}

/**
 * Applies the fonts again for the current language: a customer's own language whose letters a font lacks is shown in the
 * Windows font. `useLauncherLanguage` and `switchLanguage` call it.
 */
export function refreshLanguageFonts(): void {
  for (const [role, a] of applied) setFont(role, a);
  document.documentElement.toggleAttribute("data-joined-letters", JOINED.test(ownLanguageText() ?? ""));
}

/**
 * Set the display font (`role: "display"`: `--lk-display`, the `font-display` utility) or the text font (`role: "text"`:
 * `--lk-body`, the body and the `font-body` utility) on `el` (default `<html>`) from a `font` option's value. An id not
 * in the catalogue uses the role's default (`modern` / `inter`). While the launcher shows a customer's own language with
 * letters the font lacks, the Windows font stands in for all of it.
 */
export function applyFont(role: FontRole, id: unknown, el: HTMLElement = document.documentElement): void {
  const a = { font: fontFor(role, id), el };
  applied.set(role, a);
  setFont(role, a);
}

/** The catalogue id of a block's font (`title` and `body` are the ones `applyFont` set), if known. */
export function blockFontId(id: unknown): string | undefined {
  if (id === "title" || id === "body") return applied.get(id === "title" ? "display" : "text")?.font.id;
  return typeof id === "string" ? id : undefined;
}

/**
 * The font of a block: `title` and `body` are the launcher's own (as `applyFont` set them), else a font of the
 * catalogue. A `text` in the customer's own words is in the Windows font when the font lacks any of its letters.
 */
export function blockFont(id: unknown, text?: string): { fontFamily: string; letterSpacing?: number } {
  const own = id === "title" ? "display" : id === "body" ? "text" : undefined;
  const font = own ? applied.get(own)?.font : FONTS.find((x) => x.id === id);
  const stack = font && !own ? languageStack(font) : `var(--lk-${id === "title" ? "display" : "body"})`;
  if (text === undefined || !font) return { fontFamily: stack };
  return { fontFamily: stack, ...titleStyle(font.id, text) };
}
