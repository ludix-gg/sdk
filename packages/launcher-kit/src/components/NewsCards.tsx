import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { LATIN_DIGITS, languageInfo, t } from "../i18n";
import type { NewsItem } from "../news/mock";
import { openExternal, safeUrl } from "./Links";
import { useNews } from "../hooks/useContent";
import { cn } from "./ui/cn";

/** The items, or a loader (e.g. `async () => mockNews()`). Without one, the launcher's news (`useNews`). */
export type NewsSource = NewsItem[] | (() => Promise<NewsItem[]>);

export interface NewsCardsProps {
  source?: NewsSource;
  /** Without `source`: this game's news instead of the launcher's. */
  gameId?: string;
  /** Most items shown; default 3. */
  max?: number;
  /** `cards` (default): image cards side by side. `list`: a row per item with a thumbnail, title and date. */
  variant?: "cards" | "list";
  className?: string;
}

/** "2 days ago", "3 weeks ago". */
export function ago(iso: string, now = Date.now()): string {
  const days = Math.round((now - new Date(iso).getTime()) / 86_400_000);
  const rtf = new Intl.RelativeTimeFormat(languageInfo().locale, { ...LATIN_DIGITS, numeric: "auto" });
  if (Number.isNaN(days)) return "";
  // Chromium's Hebrew dual forms carry the count in brackets ("לפני שבועיים (2)"); the word already says it.
  const format = (v: number, unit: Intl.RelativeTimeFormatUnit) => rtf.format(v, unit).replace(/\s*\(\d+\)$/, "");
  if (Math.abs(days) < 7) return format(-days, "day");
  if (Math.abs(days) < 30) return format(-Math.round(days / 7), "week");
  return format(-Math.round(days / 30), "month");
}

/** A CSS background for an item: its image, else its gradient. */
export function newsBackground(n: NewsItem): string | undefined {
  return n.image ? `url("${n.image.replace(/["\\\n]/g, encodeURIComponent)}")` : n.gradient;
}

/** The shade under a post's title: from nothing to the background's colour at `percent`; undefined keeps the class's. */
export function newsShade(percent: number | undefined): CSSProperties | undefined {
  if (percent === undefined) return undefined;
  return { backgroundImage: `linear-gradient(to bottom, transparent, color-mix(in srgb, var(--lk-background) ${percent}%, transparent))` };
}

/** The items of `source`, or when it is undefined the news of the launcher (or of game `gameId`). */
export function useNewsItems(source: NewsSource | undefined, gameId?: string): NewsItem[] {
  const live = useNews({ gameId }).items;
  const [loaded, setLoaded] = useState<NewsItem[]>(Array.isArray(source) ? source : []);
  useEffect(() => {
    if (source === undefined) return;
    if (Array.isArray(source)) {
      setLoaded(source);
      return;
    }
    let on = true;
    source().then(
      (list) => on && setLoaded(list),
      () => on && setLoaded([]),
    );
    return () => {
      on = false;
    };
  }, [source]);
  if (source === undefined) return live;
  return Array.isArray(source) ? source : loaded;
}

/** An item as a link (opened in the system browser) when it has an http(s) URL, else as an article. */
export function NewsLink({
  item,
  className,
  children,
  inert,
  style,
  "data-slide": slide,
  "data-big": big,
}: {
  item: NewsItem;
  className?: string;
  children: ReactNode;
  /** Out of reach (not focusable, clickable or read), e.g. a carousel banner that is not shown. */
  inert?: boolean;
  style?: CSSProperties;
  "data-slide"?: boolean;
  "data-big"?: boolean;
}) {
  const href = item.url ? safeUrl(item.url)?.href : undefined;
  const common = { className, inert, style, "data-slide": slide || undefined, "data-big": big || undefined };
  return href ? (
    <a href={href} target="_blank" rel="noreferrer noopener" onClick={openExternal} {...common}>
      {children}
    </a>
  ) : (
    <article {...common}>{children}</article>
  );
}

/** News as cards (side by side) or a list with thumbnails: the launcher's news, or `source`. */
export function NewsCards({ source, gameId, max = 3, variant = "cards", className }: NewsCardsProps) {
  const items = useNewsItems(source, gameId).slice(0, max);
  if (items.length === 0) return null;
  if (variant === "list") {
    return (
      <section data-news-cards data-variant="list" aria-label={t("news.title")} className={cn("flex flex-col", className)}>
        {items.map((n) => (
          <NewsLink
            key={n.id}
            item={n}
            className="flex min-w-0 items-center gap-3 border-b border-foreground/10 py-2 text-[13px] hover:bg-foreground/5"
          >
            <span data-thumb className="h-10 w-[70px] shrink-0 bg-cover bg-center" style={{ background: newsBackground(n), backgroundSize: "cover" }} />
            <b className="min-w-0 flex-1 truncate font-medium text-foreground/90"><bdi>{n.title}</bdi></b>
            <i className="shrink-0 text-xs text-foreground/50 not-italic">{ago(n.date)}</i>
          </NewsLink>
        ))}
      </section>
    );
  }
  return (
    <section data-news-cards data-variant="cards" aria-label={t("news.title")} className={cn("flex gap-3", className)}>
      {items.map((n) => (
        <NewsLink
          key={n.id}
          item={n}
          className="relative flex min-w-0 flex-1 flex-col justify-end overflow-hidden rounded-[2px] border border-foreground/12 bg-background hover:border-foreground/25"
        >
          <span className="absolute inset-0 bg-cover bg-center" style={{ background: newsBackground(n), backgroundSize: "cover" }} />
          <span className="relative bg-gradient-to-b from-transparent to-background/90 px-3 pt-6 pb-2.5">
            <b className="block truncate text-sm font-bold"><bdi>{n.title}</bdi></b>
            <i className="text-xs text-foreground/60 not-italic">{ago(n.date)}</i>
          </span>
        </NewsLink>
      ))}
    </section>
  );
}

/** News as plain lines with the date on the right, e.g. under a carousel (`skip={1}`). */
export function NewsList({
  source,
  gameId,
  skip = 0,
  max = 3,
  className,
}: {
  source?: NewsSource;
  gameId?: string;
  skip?: number;
  max?: number;
  className?: string;
}) {
  const items = useNewsItems(source, gameId).slice(skip, skip + max);
  if (items.length === 0) return null;
  return (
    <section data-news-list aria-label={t("news.title")} className={cn("flex flex-col", className)}>
      {items.map((n) => (
        <NewsLink key={n.id} item={n} className="flex min-w-0 gap-3 border-b border-foreground/10 py-2 text-[13px] hover:text-foreground">
          <b className="min-w-0 flex-1 truncate font-medium text-foreground/90"><bdi>{n.title}</bdi></b>
          <i className="shrink-0 text-xs text-foreground/50 not-italic">{ago(n.date)}</i>
        </NewsLink>
      ))}
    </section>
  );
}
