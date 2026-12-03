import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { t } from "../i18n";
import { ago, newsBackground, NewsLink, useNewsItems, type NewsSource } from "./NewsCards";
import { cn } from "./ui/cn";

export interface NewsCarouselProps {
  /** The items, or a loader. Without one, the launcher's news (`useNews`). */
  source?: NewsSource;
  /** Most items in the rotation; default 5. */
  max?: number;
  /** Auto-advance interval in ms; default 8000. Paused while hovered. */
  intervalMs?: number;
  /** How one item gives way to the next: `fade` (default, a crossfade) or `slide` (the banners move sideways). */
  transition?: "fade" | "slide";
  className?: string;
}

/**
 * One news banner at a time: the image (or gradient) with a shade, the title and date, and a pager ("1 / 5",
 * previous and next). Every banner stays mounted (so images are loaded once) and the change is animated: a
 * crossfade, or a slide with `transition="slide"`; reduced motion switches at once. Only the current banner is
 * reachable (the others are `inert`). Renders nothing without news, so a layout must look finished without it.
 */
export function NewsCarousel({ source, max = 5, intervalMs = 8000, transition = "fade", className }: NewsCarouselProps) {
  const items = useNewsItems(source).slice(0, max);
  const [index, setIndex] = useState(0);
  const [hover, setHover] = useState(false);
  const n = items.length;

  useEffect(() => {
    if (n < 2 || hover) return;
    const id = setInterval(() => setIndex((i) => (i + 1) % n), intervalMs);
    return () => clearInterval(id);
  }, [n, hover, intervalMs]);

  if (n === 0) return null;
  const i = index % n;
  const go = (d: number) => setIndex((x) => (((x % n) + d) % n + n) % n);
  const btn =
    "grid size-7 cursor-pointer place-items-center border border-white/20 bg-black/60 text-foreground/80 transition-colors hover:border-accent hover:text-foreground [&_svg]:size-4";

  return (
    <div
      data-carousel
      data-transition={transition}
      aria-label={t("news.title")}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      className={cn("flex min-h-0 flex-col gap-2.5", className)}
    >
      <div className="relative min-h-0 flex-1 overflow-hidden rounded-[2px] border border-white/12 bg-black">
        <div
          data-track
          className={cn(
            "absolute inset-0",
            transition === "slide" && "flex transition-transform duration-600 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none",
          )}
          style={transition === "slide" ? { transform: `translateX(${-i * 100}%)` } : undefined}
        >
          {items.map((item, k) => (
            <NewsLink
              key={item.id}
              item={item}
              inert={k !== i}
              data-slide
              className={cn(
                "block overflow-hidden",
                transition === "slide"
                  ? "relative h-full w-full shrink-0"
                  : cn("absolute inset-0 transition-opacity duration-700 ease-out motion-reduce:transition-none", k === i ? "opacity-100" : "opacity-0"),
              )}
            >
              <span className="absolute inset-0 bg-cover bg-center" style={{ background: newsBackground(item), backgroundSize: "cover", backgroundPosition: "center" }} />
              <span className="absolute inset-x-0 bottom-0 bg-gradient-to-b from-transparent to-black/90 px-4 pt-10 pb-3.5">
                <b className="font-display block truncate text-xl leading-tight font-extrabold">{item.title}</b>
                <i className="text-xs text-foreground/65 not-italic">{ago(item.date)}</i>
              </span>
            </NewsLink>
          ))}
        </div>
      </div>
      {n > 1 && (
        <div data-pager className="flex items-center justify-end gap-2 text-xs font-semibold text-foreground/75">
          <span className="mr-1 tabular-nums">
            {i + 1} / {n}
          </span>
          <button type="button" aria-label="Previous" onClick={() => go(-1)} className={btn}>
            <ChevronLeft />
          </button>
          <button type="button" aria-label="Next" onClick={() => go(1)} className={btn}>
            <ChevronRight />
          </button>
        </div>
      )}
    </div>
  );
}
