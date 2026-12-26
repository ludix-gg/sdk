import type { MouseEvent, ReactNode } from "react";
import { BookOpen, Globe, MessagesSquare, Trophy, Vote } from "lucide-react";
import { core } from "../core";
import { t } from "../i18n";
import { cn } from "./ui/cn";

export interface Link {
  label: string;
  url: string;
}

export interface LinksProps {
  links: readonly Link[] | undefined;
  /**
   * `pill` (default): bordered buttons. `text`: uppercase spaced labels, the first in the accent colour (top
   * bars). `stack`: a column of full-width buttons with an accent edge and an icon (a side rail).
   */
  variant?: "pill" | "text" | "stack";
  className?: string;
}

/** At most this many links are shown. */
export const MAX_LINKS = 5;

export type Brand = "discord" | "youtube" | "x" | "facebook" | "twitch" | "tiktok";

// Brand marks (lucide has none for these, or only deprecated ones); 24×24, currentColor.
const PATHS: Record<Brand, string> = {
  discord:
    "M20.32 4.37A19.8 19.8 0 0 0 15.4 2.8a13.7 13.7 0 0 0-.63 1.3 18.3 18.3 0 0 0-5.5 0 12.6 12.6 0 0 0-.64-1.3 19.7 19.7 0 0 0-4.92 1.53C.6 9.05-.24 13.6.18 18.1a19.9 19.9 0 0 0 6.03 3.05c.49-.66.92-1.36 1.3-2.1a12.9 12.9 0 0 1-2.04-.98l.5-.39a14.2 14.2 0 0 0 12.07 0l.5.39c-.65.39-1.33.71-2.05.98.38.74.81 1.44 1.3 2.1a19.8 19.8 0 0 0 6.03-3.05c.5-5.2-.84-9.72-3.5-13.73ZM8.02 15.33c-1.18 0-2.16-1.08-2.16-2.42 0-1.33.95-2.42 2.16-2.42 1.21 0 2.18 1.1 2.16 2.42 0 1.34-.95 2.42-2.16 2.42Zm7.97 0c-1.18 0-2.15-1.08-2.15-2.42 0-1.33.95-2.42 2.15-2.42 1.22 0 2.18 1.1 2.16 2.42 0 1.34-.94 2.42-2.16 2.42Z",
  youtube:
    "M23.5 6.2a3 3 0 0 0-2.1-2.1C19.5 3.6 12 3.6 12 3.6s-7.5 0-9.4.5A3 3 0 0 0 .5 6.2 31.4 31.4 0 0 0 0 12a31.4 31.4 0 0 0 .5 5.8 3 3 0 0 0 2.1 2.1c1.9.5 9.4.5 9.4.5s7.5 0 9.4-.5a3 3 0 0 0 2.1-2.1A31.4 31.4 0 0 0 24 12a31.4 31.4 0 0 0-.5-5.8ZM9.6 15.6V8.4l6.3 3.6-6.3 3.6Z",
  x: "M18.9 1.2h3.7l-8 9.2L24 22.8h-7.4l-5.8-7.6-6.6 7.6H.5l8.6-9.8L0 1.2h7.6l5.2 6.9 6.1-6.9Zm-1.3 19.4h2L6.5 3.3H4.3l13.3 17.3Z",
  facebook:
    "M24 12.07C24 5.4 18.63 0 12 0S0 5.4 0 12.07C0 18.1 4.39 23.1 10.13 24v-8.44H7.08v-3.49h3.05V9.41c0-3.02 1.79-4.69 4.53-4.69 1.31 0 2.68.23 2.68.23v2.97h-1.51c-1.49 0-1.96.93-1.96 1.88v2.27h3.33l-.53 3.49h-2.8V24C19.61 23.1 24 18.1 24 12.07Z",
  twitch: "M2.15 0 .55 4.1v16.4h5.6V24h3.2l3.2-3.5h4.8l6.4-6.4V0H2.15Zm19.25 13-3.6 3.6h-5.6l-3.2 3.2v-3.2H4.15V2.1h17.25V13ZM17.8 5.8v6.3h-2.1V5.8h2.1Zm-5.6 0v6.3h-2.1V5.8h2.1Z",
  tiktok:
    "M16.6 5.82A4.28 4.28 0 0 1 15.54 3h-3.09v12.4a2.59 2.59 0 0 1-2.59 2.5c-1.42 0-2.6-1.16-2.6-2.6 0-1.72 1.66-3.01 3.37-2.48V9.66c-3.45-.46-6.47 2.22-6.47 5.64 0 3.33 2.76 5.7 5.69 5.7 3.14 0 5.69-2.55 5.69-5.7V9.01a7.35 7.35 0 0 0 4.3 1.38V7.3s-1.88.09-3.24-1.48Z",
};

const HOSTS: [RegExp, Brand][] = [
  [/(^|\.)(discord\.gg|discord\.com|discordapp\.com)$/, "discord"],
  [/(^|\.)(youtube\.com|youtu\.be)$/, "youtube"],
  [/(^|\.)(x\.com|twitter\.com)$/, "x"],
  [/(^|\.)(facebook\.com|fb\.com)$/, "facebook"],
  [/(^|\.)(twitch\.tv)$/, "twitch"],
  [/(^|\.)(tiktok\.com)$/, "tiktok"],
];

/** Label keywords → a lucide icon, for links that are not a known brand. */
const KEYWORDS: [RegExp, typeof Globe, string][] = [
  [/forum|community|board/i, MessagesSquare, "forum"],
  [/wiki|guide|help|faq/i, BookOpen, "wiki"],
  [/vote/i, Vote, "vote"],
  [/rank|ladder|leader/i, Trophy, "rank"],
];

/** The URL if it is http(s), else null. */
export function safeUrl(url: string): URL | null {
  try {
    const u = new URL(url);
    return u.protocol === "http:" || u.protocol === "https:" ? u : null;
  } catch {
    return null;
  }
}

/**
 * Click handler for an external link: the webview can't open new windows, so the core opens
 * the URL in the system browser (http/https only, checked again there).
 */
export function openExternal(e: MouseEvent<HTMLAnchorElement>): void {
  e.preventDefault();
  const url = safeUrl(e.currentTarget.href);
  if (url) core.openUrl(url.href).catch(() => {});
}

export function brandOf(u: URL): Brand | undefined {
  const host = u.hostname.toLowerCase();
  return HOSTS.find(([re]) => re.test(host))?.[1];
}

export function BrandIcon({ brand }: { brand: Brand }): ReactNode {
  return (
    <svg data-icon={brand} viewBox="0 0 24 24" fill="currentColor" aria-hidden className="size-4 shrink-0">
      <path d={PATHS[brand]} />
    </svg>
  );
}

/** The icon for a link: its brand by hostname, else a label keyword (forum, wiki, vote, rank), else a globe. */
export function linkIcon(link: Link): ReactNode {
  const u = safeUrl(link.url);
  const brand = u ? brandOf(u) : undefined;
  if (brand) return <BrandIcon brand={brand} />;
  const hit = KEYWORDS.find(([re]) => re.test(link.label));
  const [Icon, name] = hit ? [hit[1], hit[2]] : [Globe, "globe"];
  return <Icon data-icon={name} aria-hidden className="size-4 shrink-0" />;
}

const NAV: Record<NonNullable<LinksProps["variant"]>, string> = {
  pill: "flex flex-wrap gap-2",
  text: "flex items-center gap-6",
  // min-w-0 / max-w-full: a narrow side bar bounds the buttons, so long labels truncate instead of spilling out.
  stack: "flex min-w-0 max-w-full flex-col gap-2",
};

const ITEM: Record<NonNullable<LinksProps["variant"]>, string> = {
  pill: "inline-flex items-center gap-1.5 rounded-md border border-foreground/10 bg-foreground/8 px-3 py-1.5 text-sm text-foreground/90 backdrop-blur-sm transition-colors hover:bg-foreground/15 hover:text-foreground",
  text: "inline-flex items-center text-xs font-semibold tracking-[0.16em] whitespace-nowrap uppercase text-foreground/80 transition-colors hover:text-foreground",
  stack:
    "flex h-[38px] w-full min-w-0 max-w-full items-center gap-2.5 overflow-hidden border border-foreground/12 border-s-[3px] border-s-accent bg-background/60 px-3.5 text-[13px] font-semibold tracking-[0.06em] whitespace-nowrap text-foreground/90 backdrop-blur-sm transition-colors hover:bg-background/75 hover:text-foreground",
};

/**
 * The server's links as buttons: at most 5, http(s) only, opened in a new window. Discord,
 * YouTube, X/Twitter and Facebook get their icon.
 */
export function Links({ links, variant = "pill", className }: LinksProps) {
  const shown = (links ?? [])
    .map((l) => ({ ...l, u: safeUrl(l.url) }))
    .filter((l): l is Link & { u: URL } => l.u !== null && l.label.trim() !== "")
    .slice(0, MAX_LINKS);
  if (shown.length === 0) return null;
  return (
    <nav aria-label={t("about.links")} className={cn(NAV[variant], className)}>
      {shown.map((l, i) => {
        const brand = brandOf(l.u);
        return (
          <a
            key={`${l.label}|${l.url}`}
            href={l.u.href}
            target="_blank"
            rel="noreferrer noopener"
            onClick={openExternal}
            title={variant === "stack" ? l.label : undefined}
            className={cn(ITEM[variant], variant === "text" && i === 0 && "text-accent hover:text-accent")}
          >
            {variant === "stack" ? linkIcon(l) : variant === "pill" && brand && <BrandIcon brand={brand} />}
            <span className="min-w-0 truncate">
              <bdi>{l.label}</bdi>
            </span>
          </a>
        );
      })}
    </nav>
  );
}

/** `values.links` of a template config, if it is a list of `{label, url}`. */
export function linksOf(values: Record<string, unknown>): Link[] {
  const v = values.links;
  if (!Array.isArray(v)) return [];
  return v.filter(
    (l): l is Link => typeof l === "object" && l !== null && typeof l.label === "string" && typeof l.url === "string",
  );
}
