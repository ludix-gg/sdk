// The live template preview on the site (ludix.gg): the real page, built with `vite build --mode preview`, in an
// iframe. Only a template's preview module imports this; a production launcher never does.
import { applyTitleFont, TITLE_FONTS, type TitleFont } from "../fonts";
import { applyAccent } from "../theme";
import { isLanguageId, previewLanguage, setPreviewLanguage } from "../hooks/useLauncherLanguage";

/** The launcher window, in CSS pixels; the iframe is exactly this size and scaled by the site. */
export const PREVIEW_WINDOWS = {
  standard: { width: 1100, height: 688 },
  compact: { width: 960, height: 550 },
  wide: { width: 1280, height: 760 },
  mini: { width: 560, height: 480 },
} as const;

export type PreviewWindowSize = keyof typeof PREVIEW_WINDOWS;

/** Page options the site may set in the iframe's URL; absent when not given or not valid. */
export interface PreviewOverrides {
  windowSize?: PreviewWindowSize;
  accent?: string;
  titleFont?: TitleFont;
  serverName?: string;
  tagline?: string;
  showName?: boolean;
}

const HEX = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i;

function hex(v: unknown): string | undefined {
  return typeof v === "string" && HEX.test(v) ? "#" + v.replace(/^#/, "") : undefined;
}

function font(v: unknown): TitleFont | undefined {
  return typeof v === "string" && Object.hasOwn(TITLE_FONTS, v) ? (v as TitleFont) : undefined;
}

function text(v: string | null, max: number): string | undefined {
  const t = v?.trim();
  return t && [...t].length <= max ? t : undefined;
}

/** The overrides in `search` (default the page's): windowSize, accent, titleFont, serverName (≤40), tagline (≤60), showName=0|1. */
export function previewOverridesFromUrl(
  search: string = typeof location === "undefined" ? "" : location.search,
): PreviewOverrides {
  const q = new URLSearchParams(search);
  const ws = q.get("windowSize");
  const show = q.get("showName");
  const o: PreviewOverrides = {
    windowSize: ws && Object.hasOwn(PREVIEW_WINDOWS, ws) ? (ws as PreviewWindowSize) : undefined,
    accent: hex(q.get("accent")),
    titleFont: font(q.get("titleFont")),
    serverName: text(q.get("serverName"), 40),
    tagline: text(q.get("tagline"), 60),
    showName: show === "1" ? true : show === "0" ? false : undefined,
  };
  return Object.fromEntries(Object.entries(o).filter(([, v]) => v !== undefined)) as PreviewOverrides;
}

export interface PreviewEmbedOptions {
  /** The template id, echoed in the ready message. */
  template: string;
  /** The template's version (its template.json), echoed in the ready message when given. */
  templateVersion?: string;
  /** The page's window size (after overrides); unknown values report the standard window. */
  windowSize: string;
  /** The window in CSS pixels, for a template with its own size (no `windowSize` option); wins over `windowSize`. */
  window?: { width: number; height: number };
  /** Where the ready message goes; default `window.parent` when the page is framed, else nowhere. */
  parent?: Pick<Window, "postMessage">;
  /** The page's demo game; default the folder it is served from (`previews/<template>/<game>/`). */
  game?: string;
  /** Loads another URL in place of this page; default `location.replace`. */
  navigate?: (url: string) => void;
}

const GAME = /^[a-z0-9][a-z0-9-]{0,31}$/;

/** The folder the page is served from: `nova` for `/previews/hero/nova/` and `/previews/hero/nova/index.html`. */
function folderGame(): string | undefined {
  const parts = location.pathname.split("/");
  parts.pop(); // the file name, or "" after a trailing slash
  const g = parts.pop();
  return g && GAME.test(g) ? g : undefined;
}

/**
 * Listen for `{type: "ludix-preview", game?, accent?, titleFont?, language?}` from the site, and post
 * `{type: "ludix-preview-ready", template, game, window: {width, height}}` to the parent once the Play button is
 * on the page. `accent`, `titleFont` and `language` (`en`, `he`, `es`, `pt-BR`; also `?lang=` on the page's URL) apply live. Another `game` reloads the frame through the template's chooser
 * (`../index.html?game=<game>`), keeping the page's URL options and carrying this message's accent and font, since each demo
 * game is its own build. Returns a function that removes both.
 */
export function installPreviewEmbed({
  template,
  templateVersion,
  windowSize,
  window: ownWindow,
  parent,
  game = folderGame(),
  navigate = (url) => location.replace(url),
}: PreviewEmbedOptions): () => void {
  const onMessage = (e: MessageEvent) => {
    const d: unknown = e.data;
    if (!d || typeof d !== "object" || (d as { type?: unknown }).type !== "ludix-preview") return;
    const { accent, titleFont, game: next, language } = d as { accent?: unknown; titleFont?: unknown; game?: unknown; language?: unknown };
    if (isLanguageId(language)) setPreviewLanguage(language);
    const a = hex(accent);
    const f = font(titleFont);
    if (typeof next === "string" && GAME.test(next) && next !== game) {
      const q = new URLSearchParams(location.search);
      if (a) q.set("accent", a);
      if (f) q.set("titleFont", f);
      q.set("game", next);
      const lang = previewLanguage();
      if (lang) q.set("lang", lang);
      navigate(`../index.html?${q}`); // named: next dev and some hosts serve no folder index
      return;
    }
    if (a) applyAccent(a);
    if (f) applyTitleFont(f);
  };
  window.addEventListener("message", onMessage);
  const lang = new URLSearchParams(location.search).get("lang");
  if (isLanguageId(lang)) setPreviewLanguage(lang);

  const target = parent ?? (window.parent !== window ? window.parent : undefined);
  let observer: MutationObserver | undefined;
  if (target) {
    const size = ownWindow ?? PREVIEW_WINDOWS[Object.hasOwn(PREVIEW_WINDOWS, windowSize) ? (windowSize as PreviewWindowSize) : "standard"];
    const ready = () => {
      if (!document.querySelector("button[data-state]")) return false;
      observer?.disconnect();
      observer = undefined;
      const version = templateVersion ? { templateVersion } : {};
      target.postMessage({ type: "ludix-preview-ready", template, ...version, game, window: { ...size } }, "*");
      return true;
    };
    if (!ready()) {
      observer = new MutationObserver(() => void ready());
      observer.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-state"] });
    }
  }

  return () => {
    window.removeEventListener("message", onMessage);
    observer?.disconnect();
  };
}
