import type { CSSProperties } from "react";
import { Play } from "lucide-react";
import { core } from "../core";
import { t, useLanguage } from "../i18n";
import { safeUrl } from "./Links";
import { cn } from "./ui/cn";

export interface TrailerProps {
  /** The trailer: a YouTube link (watch, youtu.be, shorts, embed), a Vimeo link, or any http(s) video page or file. */
  url: string | undefined;
  /**
   * The picture shown with the play button, e.g. a template image option (bundled with the launcher). Without one the
   * widget shows `gradient`. Remote pictures (such as YouTube's thumbnails) are not loaded: the launcher page loads
   * images only from itself and the CDN.
   */
  poster?: string;
  /** Background when there is no poster (CSS). */
  gradient?: string;
  /** A caption under the play button, e.g. "Season 4 trailer". Default: "Watch trailer". */
  title?: string;
  className?: string;
  style?: CSSProperties;
}

/** Where a trailer link points. */
export type TrailerSource = { kind: "youtube"; id: string; href: string } | { kind: "vimeo"; id: string; href: string } | { kind: "video"; href: string };

const YT_ID = /^[A-Za-z0-9_-]{11}$/;

/**
 * Read a trailer link. YouTube and Vimeo links become their canonical watch page (`youtube.com/watch?v=…`,
 * `vimeo.com/…`), so a link with tracking or playlist parameters still opens the video; other http(s) links are kept
 * as they are. Null for an empty or non-http(s) link.
 */
export function trailerSource(url: string | undefined): TrailerSource | null {
  const u = url?.trim() ? safeUrl(url.trim()) : null;
  if (!u) return null;
  const host = u.hostname.toLowerCase().replace(/^(www\.|m\.)/, "");
  const parts = u.pathname.split("/").filter(Boolean);
  let yt: string | null | undefined;
  if (host === "youtu.be") yt = parts[0];
  else if (host === "youtube.com" || host === "youtube-nocookie.com" || host === "music.youtube.com") {
    yt = parts[0] === "watch" || parts.length === 0 ? u.searchParams.get("v") : ["embed", "shorts", "live", "v"].includes(parts[0]!) ? parts[1] : null;
  }
  if (yt && YT_ID.test(yt)) return { kind: "youtube", id: yt, href: `https://www.youtube.com/watch?v=${yt}` };
  if (host === "vimeo.com" || host === "player.vimeo.com") {
    const id = parts.find((p) => /^\d+$/.test(p));
    if (id) return { kind: "vimeo", id, href: `https://vimeo.com/${id}` };
  }
  return { kind: "video", href: u.href };
}

/** A trailer for previews: a made-up YouTube link (it does not have to play; the preview only shows the card). */
export function mockTrailer(): { url: string; title: string } {
  return { url: "https://www.youtube.com/watch?v=aaaaaaaaaaa", title: "Season 3 trailer" };
}

const DEFAULT_GRADIENT = "linear-gradient(135deg,#1d1b2e,#46306e)";

/**
 * A trailer card: the poster (or a gradient) with a play button. Pressing it opens the video in the player's browser;
 * nothing from the video site is loaded into the launcher.
 */
export function Trailer({ url, poster, gradient = DEFAULT_GRADIENT, title, className, style }: TrailerProps) {
  useLanguage();
  const src = trailerSource(url);
  if (!src) return null;
  const caption = title?.trim() || t("trailer.play");
  return (
    <button
      type="button"
      aria-label={caption}
      data-source={src.kind}
      onClick={() => core.openUrl(src.href).catch(() => {})}
      className={cn(
        "group relative flex aspect-video w-full items-end overflow-hidden rounded-lg border border-foreground/10 text-start",
        className,
      )}
      style={poster ? style : { background: gradient, ...style }}
    >
      {poster && <img src={poster} alt="" className="absolute inset-0 size-full object-cover" />}
      <span className="absolute inset-0 bg-gradient-to-t from-background/70 via-background/10 to-transparent" aria-hidden />
      <span
        aria-hidden
        className="absolute inset-0 m-auto flex size-14 items-center justify-center rounded-full bg-accent text-accent-foreground shadow-lg transition-transform group-hover:scale-110"
      >
        <Play className="size-6 translate-x-0.5" fill="currentColor" />
      </span>
      <span className="relative m-3 truncate text-sm font-semibold text-foreground">
        <bdi>{caption}</bdi>
      </span>
    </button>
  );
}
