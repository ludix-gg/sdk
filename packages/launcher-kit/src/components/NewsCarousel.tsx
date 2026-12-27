import { useEffect, useState, type CSSProperties } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { languageInfo, t, useLanguage } from "../i18n";
import type { NewsItem } from "../news/mock";
import { ago, newsBackground, NewsLink, newsShade, useNewsItems, type NewsSource } from "./NewsCards";
import { titleStyle } from "../fonts";
import { cn } from "./ui/cn";

export interface NewsCarouselProps {
  /** The items, or a loader. Without one, the launcher's news (`useNews`). */
  source?: NewsSource;
  /** Without `source`: this game's news instead of the launcher's. */
  gameId?: string;
  /** Most items in the rotation; default 5. */
  max?: number;
  /** Auto-advance interval in ms; default 8000. Paused while hovered. */
  intervalMs?: number;
  /** How one item gives way to the next: `fade` (default, a crossfade) or `slide` (the banners move sideways). */
  transition?: "fade" | "slide";
  /** The display font (a `font` option's id): a title with letters it lacks is all in the Windows font. */
  titleFont?: string;
  /** The arrows and "1 / 5" (default true). */
  pager?: boolean;
  /** The posts' dates (default true). */
  dates?: boolean;
  /** How dark the picture gets under the title, 0 to 100 (default 90). */
  shade?: number;
  /** The banner's corners in px (default 2). */
  corners?: number;
  /** A colour for the titles. */
  titleColor?: string;
  className?: string;
}

/**
 * One news banner at a time: the image (or gradient) with a shade, the title and date, and a pager ("1 / 5",
 * previous and next). Every banner stays mounted (so images are loaded once) and the change is animated: a
 * crossfade, or a slide with `transition="slide"`; reduced motion switches at once. The slide loops: a copy of the
 * last banner sits before the first and a copy of the first after the last, so going on from the last keeps moving
 * the same way, and the track resets to the real banner once the move ends. Only the current banner is reachable
 * (the others are `inert`). Renders nothing without news, so a layout must look finished without it.
 */
function reducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function NewsCarousel({ source, gameId, max = 5, intervalMs = 8000, transition = "fade", titleFont, pager = true, dates = true, shade, corners, titleColor, className }: NewsCarouselProps) {
  const items = useNewsItems(source, gameId).slice(0, max);
  /** The banner shown: 0..n-1, or -1 / n while the slide is on a copy (the last before the first, the first after the last). */
  const [pos, setPos] = useState(0);
  /** True for the one render that moves the track from a copy back to its real banner, unanimated. */
  const [instant, setInstant] = useState(false);
  const [hover, setHover] = useState(false);
  // A row runs from the right edge in a right-to-left language, so the track slides the other way.
  const rtl = languageInfo(useLanguage()).dir === "rtl";
  // On a direction switch the track jumps to its mirrored place rather than sliding across the whole row.
  const [shownRtl, setShownRtl] = useState(rtl);
  if (shownRtl !== rtl) {
    setShownRtl(rtl);
    setInstant(true);
  }
  const n = items.length;
  const mod = (x: number) => ((x % n) + n) % n;
  // Only an animated slide visits the copies; a crossfade or reduced motion goes straight to the banner.
  const loops = transition === "slide" && !reducedMotion();
  const go = (d: number) => {
    setInstant(false);
    // From a copy (a click before the reset), step from its real banner.
    setPos((p) => {
      const q = (p < 0 || p >= n ? mod(p) : p) + d;
      return loops ? q : mod(q);
    });
  };

  useEffect(() => {
    if (n < 2 || hover) return;
    const id = setInterval(() => go(1), intervalMs);
    return () => clearInterval(id);
  }, [n, hover, intervalMs]); // eslint-disable-line react-hooks/exhaustive-deps

  if (n === 0) return null;
  const i = mod(pos);
  const slide = transition === "slide";
  const settle = () => {
    if (pos < 0 || pos >= n) {
      setInstant(true);
      setPos(mod(pos));
    }
  };
  const look = { titleFont, dates, shade, titleColor };
  const btn =
    "grid size-7 cursor-pointer place-items-center border border-foreground/20 bg-background/60 text-foreground/80 transition-colors hover:border-accent hover:text-foreground [&_svg]:size-4";

  return (
    <div
      data-carousel
      data-transition={transition}
      aria-label={t("news.title")}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      className={cn("flex min-h-0 flex-col gap-2.5", className)}
    >
      <div className="relative min-h-0 flex-1 overflow-hidden rounded-[2px] border border-foreground/12 bg-background" style={corners === undefined ? undefined : { borderRadius: corners }}>
        <div
          data-track
          className={cn(
            "absolute inset-0",
            transition === "slide" && "flex transition-transform duration-600 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none",
          )}
          style={slide ? { transform: `translateX(${(rtl ? 1 : -1) * (pos + 1) * 100}%)`, ...(instant ? { transitionDuration: "0s" } : {}) } : undefined}
          onTransitionEnd={(e) => slide && e.target === e.currentTarget && settle()}
        >
          {slide && n > 1 && <Copy {...look} item={items[n - 1]!} />}
          {items.map((item, k) => (
            <NewsLink
              key={item.id}
              item={item}
              inert={k !== pos}
              data-slide
              className={cn(
                "block overflow-hidden",
                transition === "slide"
                  ? "relative h-full w-full shrink-0"
                  : cn("absolute inset-0 transition-opacity duration-700 ease-out motion-reduce:transition-none", k === i ? "opacity-100" : "opacity-0"),
              )}
            >
              <Banner item={item} {...look} />
            </NewsLink>
          ))}
          {slide && n > 1 && <Copy {...look} item={items[0]!} />}
        </div>
      </div>
      {pager && n > 1 && (
        <div data-pager className="flex items-center justify-end gap-2 text-xs font-semibold text-foreground/75">
          <span className="me-1 tabular-nums">
            {i + 1} / {n}
          </span>
          <button type="button" aria-label={t("nav.previous")} onClick={() => go(-1)} className={btn}>
            <ChevronLeft className="rtl:-scale-x-100" />
          </button>
          <button type="button" aria-label={t("nav.next")} onClick={() => go(1)} className={btn}>
            <ChevronRight className="rtl:-scale-x-100" />
          </button>
        </div>
      )}
    </div>
  );
}

interface Look {
  titleFont?: string;
  dates: boolean;
  shade?: number;
  titleColor?: string;
}

function Banner({ item, titleFont, dates, shade, titleColor }: { item: NewsItem } & Look) {
  const title: CSSProperties = { ...(titleFont === undefined ? {} : titleStyle(titleFont, item.title)), ...(titleColor ? { color: titleColor } : {}) };
  return (
    <>
      <span className="absolute inset-0 bg-cover bg-center" style={{ background: newsBackground(item), backgroundSize: "cover", backgroundPosition: "center" }} />
      <span className="absolute inset-x-0 bottom-0 bg-gradient-to-b from-transparent to-background/90 px-4 pt-10 pb-3.5" style={newsShade(shade)}>
        <b className="font-display block truncate text-xl leading-tight font-extrabold" style={title}><bdi>{item.title}</bdi></b>
        {dates && <i className="text-xs text-foreground/65 not-italic">{ago(item.date)}</i>}
      </span>
    </>
  );
}

/** A banner's look for the slide's loop: never reachable, only seen while the track passes over it. */
function Copy({ item, ...look }: { item: NewsItem } & Look) {
  return (
    <div aria-hidden inert className="relative h-full w-full shrink-0 overflow-hidden">
      <Banner item={item} {...look} />
    </div>
  );
}
