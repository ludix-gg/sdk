import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { t } from "../i18n";
import { ago, newsBackground, NewsLink, useNewsItems, type NewsSource } from "./NewsCards";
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
  className?: string;
}

/**
 * One news banner at a time: the image (or gradient) with a shade, the title and date, and a pager ("1 / 5",
 * previous and next). Renders nothing without news, so a layout must look finished without it.
 */
export function NewsCarousel({ source, gameId, max = 5, intervalMs = 8000, className }: NewsCarouselProps) {
  const items = useNewsItems(source, gameId).slice(0, max);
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
  const item = items[i]!;
  const go = (d: number) => setIndex((x) => (((x % n) + d) % n + n) % n);
  const btn =
    "grid size-7 cursor-pointer place-items-center border border-white/20 bg-black/60 text-foreground/80 transition-colors hover:border-accent hover:text-foreground [&_svg]:size-4";

  return (
    <div
      data-carousel
      aria-label={t("news.title")}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      className={cn("flex min-h-0 flex-col gap-2.5", className)}
    >
      <NewsLink
        item={item}
        className="relative block min-h-0 flex-1 overflow-hidden rounded-[2px] border border-white/12 bg-black"
      >
        <span key={item.id} className="absolute inset-0 bg-cover bg-center" style={{ background: newsBackground(item), backgroundSize: "cover", backgroundPosition: "center" }} />
        <span className="absolute inset-x-0 bottom-0 bg-gradient-to-b from-transparent to-black/90 px-4 pt-10 pb-3.5">
          <b className="font-display block truncate text-xl leading-tight font-extrabold">{item.title}</b>
          <i className="text-xs text-foreground/65 not-italic">{ago(item.date)}</i>
        </span>
      </NewsLink>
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
