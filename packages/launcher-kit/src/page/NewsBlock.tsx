import { useState, type CSSProperties, type ReactNode } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { ago, newsBackground, NewsLink, newsShade } from "../components/NewsCards";
import { NewsCarousel } from "../components/NewsCarousel";
import { cn } from "../components/ui/cn";
import { blockFont, blockFontId } from "../fonts";
import { useNews } from "../hooks/useContent";
import { t } from "../i18n";
import type { NewsItem } from "../news/mock";
import { usePage, type BlockViewProps } from "./context";
import { useFittingPosts } from "./measure";

const ARROW =
  "grid size-7 cursor-pointer place-items-center border border-foreground/20 bg-background/60 text-foreground/80 transition-colors hover:border-accent hover:text-foreground disabled:cursor-default disabled:opacity-40 [&_svg]:size-4";

/** The least height of a post in a column: with less room, the last ones are left out. */
const POST_HEIGHT = 72;

/** The launcher's (or the chosen game's) news. Nothing while there is none. */
export function NewsBlock({ s, node, color }: BlockViewProps) {
  const { games, game } = usePage();
  const all = useNews({ gameId: games.length > 1 ? game.id : undefined }).items.slice(s.skip);
  const [page, setPage] = useState(0);
  const [big, setBig] = useState(0);
  const titleColor = color("color");
  const rows = s.show === "column" || s.show === "list";
  const { list, fits } = useFittingPosts(s.count, `${s.show}|${s.count}|${all.length}`, page);
  const count: number = rows ? fits : s.count;
  if (all.length === 0) return null;

  // Without a height of its own, pictures have a shape of their own.
  const sized = node.height !== undefined && node.height !== "auto";

  if (s.show === "one") {
    return (
      <NewsCarousel
        source={all}
        max={count}
        transition="slide"
        pager={s.pages}
        dates={s.dates}
        shade={s.shade}
        corners={s.cardCorners}
        titleFont={blockFontId(s.font)}
        titleColor={titleColor}
        className={cn("text-base", sized ? "h-full" : "aspect-[16/10]")}
      />
    );
  }

  const pages = s.pages ? Math.ceil(all.length / count) : 1;
  const at = Math.min(page, pages - 1);
  // Rows past the block's height stay in the list, hidden, so it can tell when there is room for them again.
  const shown = all.slice(at * count, at * count + s.count);
  const rest = (i: number): CSSProperties => (i >= count ? { visibility: "hidden" } : {});
  const go = (d: number) => {
    setPage(at + d);
    setBig(0);
  };
  const title = (n: NewsItem): CSSProperties => ({ ...blockFont(s.font, n.title), color: titleColor });
  const card = (n: NewsItem, small = false): ReactNode => (
    <>
      <span className="absolute inset-0 bg-cover bg-center" style={{ background: newsBackground(n), backgroundSize: "cover", backgroundPosition: "center" }} />
      <span className={cn("absolute inset-x-0 bottom-0", small ? "px-2 pt-4 pb-1.5" : "px-3 pt-6 pb-2.5")} style={newsShade(s.shade)}>
        <b className={cn("block truncate leading-tight font-bold", small && "text-[0.75em]")} style={title(n)}>
          <bdi>{n.title}</bdi>
        </b>
        {s.dates && !small && <i className="text-xs text-foreground/65 not-italic">{ago(n.date)}</i>}
      </span>
    </>
  );
  const box: CSSProperties = { borderRadius: s.cardCorners };
  const BOX = "relative block min-w-0 overflow-hidden border border-foreground/12 bg-background hover:border-foreground/25";

  let posts: ReactNode;
  if (s.show === "row") {
    posts = (
      <div className="flex min-h-0 flex-1" style={{ gap: s.gap }}>
        {shown.map((n) => (
          <Post key={n.id} item={n} className={cn(BOX, "flex-1", !sized && "aspect-[16/10]")} style={box}>
            {card(n)}
          </Post>
        ))}
      </div>
    );
  } else if (s.show === "gallery") {
    const chosen = shown[Math.min(big, shown.length - 1)]!;
    posts = (
      <div className="flex min-h-0 flex-1 flex-col" style={{ gap: s.gap }}>
        <Post item={chosen} big className={cn(BOX, sized ? "min-h-0 flex-1" : "aspect-[16/9]")} style={box}>
          {card(chosen)}
        </Post>
        {shown.length > 1 && (
          <div className="flex shrink-0" style={{ gap: s.gap }}>
            {shown.map((n, i) => (
              <button
                key={n.id}
                type="button"
                aria-label={n.title}
                aria-pressed={n === chosen}
                onClick={() => setBig(i)}
                className={cn(BOX, "aspect-[16/9] flex-1 cursor-pointer text-start", n === chosen && "border-accent hover:border-accent")}
                style={box}
              >
                <span className="absolute inset-0 bg-cover bg-center" style={{ background: newsBackground(n), backgroundSize: "cover", backgroundPosition: "center" }} />
              </button>
            ))}
          </div>
        )}
      </div>
    );
  } else {
    // Whole rows only: those past the block's height wrap into a second column, out of sight.
    const lines = s.show === "list";
    posts = (
      <div ref={list} className="flex min-h-0 flex-1 flex-col flex-wrap content-start overflow-hidden" style={lines ? undefined : { rowGap: s.gap, columnGap: 24 }}>
        {shown.map((n, i) =>
          lines ? (
            <Post key={n.id} item={n} style={rest(i)} className="flex w-full min-w-0 items-center gap-3 border-b border-foreground/10 py-2 hover:bg-foreground/5">
              {s.pictures && <span data-thumb className="h-10 w-[70px] shrink-0 bg-cover bg-center" style={{ background: newsBackground(n), backgroundSize: "cover", ...box }} />}
              <b className="min-w-0 flex-1 truncate font-medium opacity-90" style={title(n)}>
                <bdi>{n.title}</bdi>
              </b>
              {s.dates && <i className="shrink-0 text-xs text-foreground/50 not-italic">{ago(n.date)}</i>}
            </Post>
          ) : (
            <Post key={n.id} item={n} className={cn(BOX, "w-full", sized ? "grow" : "aspect-[16/9]")} style={{ ...box, ...rest(i), ...(sized ? { flexBasis: POST_HEIGHT } : {}) }}>
              {card(n)}
            </Post>
          ),
        )}
      </div>
    );
  }

  return (
    <section aria-label={t("news.title")} data-news={s.show} className="flex h-full min-h-0 flex-col gap-2.5">
      {posts}
      {pages > 1 && (
        <div data-pager className="flex shrink-0 items-center justify-end gap-2 text-xs font-semibold text-foreground/75">
          <span className="me-1 tabular-nums">
            {at + 1} / {pages}
          </span>
          <button type="button" aria-label={t("nav.previous")} disabled={at === 0} onClick={() => go(-1)} className={ARROW}>
            <ChevronLeft className="rtl:-scale-x-100" />
          </button>
          <button type="button" aria-label={t("nav.next")} disabled={at === pages - 1} onClick={() => go(1)} className={ARROW}>
            <ChevronRight className="rtl:-scale-x-100" />
          </button>
        </div>
      )}
    </section>
  );
}

function Post({ item, big, className, style, children }: { item: NewsItem; big?: boolean; className: string; style?: CSSProperties; children: ReactNode }) {
  return (
    <NewsLink item={item} className={className} style={style} data-big={big}>
      {children}
    </NewsLink>
  );
}
