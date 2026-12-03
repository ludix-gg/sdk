import { useEffect, useState } from "react";
import { t } from "../i18n";
import type { NewsItem } from "../news/mock";
import { openExternal, safeUrl } from "./Links";
import { useNews } from "../hooks/useContent";
import { cn } from "./ui/cn";

export interface NewsCardsProps {
  /** The items, or a loader (e.g. `async () => mockNews()`). Without one, the launcher's news (`useNews`). */
  source?: NewsItem[] | (() => Promise<NewsItem[]>);
  /** Most cards shown; default 3. */
  max?: number;
  className?: string;
}

function ago(iso: string, now = Date.now()): string {
  const days = Math.round((now - new Date(iso).getTime()) / 86_400_000);
  const rtf = new Intl.RelativeTimeFormat("en", { numeric: "auto" });
  if (Number.isNaN(days)) return "";
  if (Math.abs(days) < 7) return rtf.format(-days, "day");
  if (Math.abs(days) < 30) return rtf.format(-Math.round(days / 7), "week");
  return rtf.format(-Math.round(days / 30), "month");
}

/** News cards for the bottom-left of the Hero layout: the launcher's news, or `source`. */
export function NewsCards({ source, ...rest }: NewsCardsProps) {
  return source === undefined ? <LiveCards {...rest} /> : <SourceCards source={source} {...rest} />;
}

function LiveCards(props: Omit<NewsCardsProps, "source">) {
  return <Cards items={useNews().items} {...props} />;
}

function SourceCards({ source, ...rest }: NewsCardsProps & { source: NonNullable<NewsCardsProps["source"]> }) {
  const [items, setItems] = useState<NewsItem[]>(Array.isArray(source) ? source : []);

  useEffect(() => {
    if (Array.isArray(source)) {
      setItems(source);
      return;
    }
    let live = true;
    source().then(
      (list) => live && setItems(list),
      () => live && setItems([]),
    );
    return () => {
      live = false;
    };
  }, [source]);

  return <Cards items={items} {...rest} />;
}

function Cards({ items, max = 3, className }: Omit<NewsCardsProps, "source"> & { items: NewsItem[] }) {
  if (items.length === 0) return null;
  return (
    <section aria-label={t("news.title")} className={cn("flex gap-2", className)}>
      {items.slice(0, max).map((n) => {
        const href = n.url ? safeUrl(n.url)?.href : undefined;
        const body = (
          <>
            <div
              className="mb-1.5 h-16 rounded bg-cover bg-center"
              style={{ backgroundImage: n.image ? `url("${n.image.replace(/["\\\n]/g, encodeURIComponent)}")` : n.gradient }}
            />
            <b className="block text-sm leading-tight">{n.title}</b>
            <i className="text-xs not-italic text-foreground/60">{ago(n.date)}</i>
          </>
        );
        const card = "flex-1 rounded-lg border border-white/10 bg-white/7 p-2 backdrop-blur-sm";
        return href ? (
          <a key={n.id} href={href} target="_blank" rel="noreferrer noopener" onClick={openExternal} className={cn(card, "hover:bg-white/12")}>
            {body}
          </a>
        ) : (
          <article key={n.id} className={card}>
            {body}
          </article>
        );
      })}
    </section>
  );
}
