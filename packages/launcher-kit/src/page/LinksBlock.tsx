import type { CSSProperties } from "react";
import { BrandIcon, brandOf, linkIcon, openExternal, safeUrl, type Link } from "../components/Links";
import { cn } from "../components/ui/cn";
import { t } from "../i18n";
import { BLOCKS } from "../blocks";
import { usePage, type BlockViewProps } from "./context";

const ITEM = {
  text: "font-semibold tracking-[0.16em] uppercase opacity-80 hover:opacity-100",
  buttons: "gap-1.5 rounded-md border border-foreground/10 px-3 py-1.5 hover:brightness-125",
  edge: "w-full gap-2.5 border border-foreground/12 border-s-[3px] border-s-accent px-3.5 py-2 font-semibold tracking-[0.06em] hover:brightness-125",
} as const;

/** Links: the game's or the block's own, http(s) only, opened in the player's browser. */
export function LinksBlock({ s, color }: BlockViewProps) {
  const { game } = usePage();
  const list: readonly Partial<Link>[] = (s.source === "own" ? s.links : game.links) ?? [];
  const max = BLOCKS.types.links!.settings.links!.max!;
  const shown = list
    .map((l) => ({ label: l.label?.trim() ?? "", url: l.url ?? "", u: safeUrl(l.url ?? "") }))
    .filter((l) => l.u !== null && l.label !== "")
    .slice(0, max);
  if (shown.length === 0) return null;
  const look = s.look as keyof typeof ITEM;
  const fill: CSSProperties = look === "text" ? {} : { background: color("buttonColor") };
  return (
    <nav aria-label={t("about.links")} className={cn("flex min-w-0 max-w-full", s.arrange === "column" ? "flex-col" : "items-center")} style={{ gap: s.gap }}>
      {shown.map((l, i) => {
        const brand = brandOf(l.u!);
        return (
          <a
            key={`${l.label}|${l.url}`}
            href={l.u!.href}
            target="_blank"
            rel="noreferrer noopener"
            onClick={openExternal}
            title={l.label}
            className={cn("inline-flex min-w-0 items-center whitespace-nowrap transition", ITEM[look], s.firstAccent && i === 0 && "text-accent opacity-100")}
            style={fill}
          >
            {s.icons && (brand ? <BrandIcon brand={brand} /> : linkIcon(l))}
            <span className={cn("min-w-0 truncate", s.icons && look === "text" && "ms-1.5")}>
              <bdi>{l.label}</bdi>
            </span>
          </a>
        );
      })}
    </nav>
  );
}
