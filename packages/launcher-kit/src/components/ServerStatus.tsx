import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { core, type GameStatusDto } from "../core";
import { useGameStatus } from "../hooks/useGameStatus";
import { formatCount } from "../format";
import { t, useLanguage } from "../i18n";
import { cn } from "./ui/cn";
import { withCaption } from "./WidgetCaption";

export interface ServerStatusProps {
  /**
   * Leave out to show the status the owner publishes from the console (`status.json` on the CDN, with the player
   * count their game server pushes): nothing is shown while none is set.
   *
   * Given, the badge reads the customer's own status endpoint instead (the older way, kept for templates that have a
   * `statusUrl` option). It returns `{online: boolean, players?: number}`. Empty or absent: nothing is shown. Inside the
   * launcher the core fetches the baked `statusUrl` itself (`server_status`), so the endpoint needs no
   * CORS headers and the page no network access; this URL is fetched directly only outside Tauri
   * (a browser preview such as `pnpm dev`). When the URL is a game's own (a `statusUrl` inside a `perGame` option),
   * also pass that game's `gameId`: the core reads the launcher's `statusUrl` without it.
   */
  url?: string;
  /** Re-fetch interval; default one minute. */
  refreshMs?: number;
  /** Per-request timeout; default 5 s (status endpoint only). */
  timeoutMs?: number;
  /**
   * A game's own status instead of the launcher's: its project's `status.json`, or with `url` the baked `statusUrl`
   * of that game.
   */
  gameId?: string;
  /** Published status only: show the owner's message after the badge (default: only as its tooltip). */
  showMessage?: boolean;
  /** A heading above the badge (hidden with it). */
  label?: string;
  /** Show the number of players (default true). */
  showPlayers?: boolean;
  /** The dot's colour while online (default green). */
  dotColor?: string;
  className?: string;
}

interface Status {
  online: boolean;
  players?: number;
}

function parse(v: unknown): Status | null {
  if (typeof v !== "object" || v === null) return null;
  const { online, players } = v as Record<string, unknown>;
  if (typeof online !== "boolean") return null;
  if (players === undefined || players === null) return { online };
  if (typeof players !== "number" || !Number.isInteger(players) || players < 0) return null;
  return { online, players };
}

async function fetchStatus(url: string, timeoutMs: number, gameId?: string): Promise<Status | null> {
  if (isTauri()) {
    try {
      return parse(await core.serverStatus(gameId));
    } catch {
      return null;
    }
  }
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const res = await fetch(url, { signal: ctl.signal, headers: { Accept: "application/json" } });
    if (!res.ok) return null;
    return parse(await res.json());
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

function label(s: Status): string {
  if (!s.online) return t("status.offline");
  if (s.players === undefined) return t("status.online");
  if (s.players === 1) return t("status.onlinePlayer");
  return t("status.onlinePlayers", { players: formatCount(s.players) });
}

/** The status dot: never squeezed, centred on the first line when a narrow column wraps the text. */
const DOT_BOX = "mt-[calc(0.5lh-0.1875rem)] size-1.5 shrink-0 rounded-full";

const DOT: Record<GameStatusDto["status"], string> = {
  online: "bg-emerald-400",
  maintenance: "bg-amber-400",
  offline: "bg-foreground/40",
};

const dotStyle = (online: boolean, color: string | undefined) => (online && color ? { background: color } : undefined);

/** The badge's text for a published status: the player count only while online. */
export function publishedLabel(s: GameStatusDto): string {
  if (s.status === "maintenance") return t("status.maintenance");
  if (s.status === "offline") return t("status.offline");
  return label({ online: true, ...(s.players ? { players: s.players.online } : {}) });
}

function PublishedStatus({ gameId, refreshMs, showMessage = false, label: heading, showPlayers = true, dotColor, className }: ServerStatusProps) {
  useLanguage();
  const { status } = useGameStatus({ gameId, ...(refreshMs === undefined ? {} : { refreshMs }) });
  if (!status) return null;
  return withCaption(
    heading,
    <span
      data-status={status.status}
      title={status.message}
      className={cn("inline-flex max-w-full min-w-0 items-start gap-1.5 text-xs text-foreground/85", className)}
    >
      <span aria-hidden className={cn(DOT_BOX, DOT[status.status])} style={dotStyle(status.status === "online", dotColor)} />
      <span className="min-w-0">{publishedLabel(showPlayers ? status : { ...status, players: undefined })}</span>
      {showMessage && status.message && (
        <span className="min-w-0 truncate text-foreground/65">
          · <bdi>{status.message}</bdi>
        </span>
      )}
    </span>,
  );
}

/**
 * Server status badge for the title bar: the status the owner publishes (no `url`), or a status endpoint's
 * (`url`). Any failure (network, timeout, HTTP error, bad shape) shows nothing rather than a wrong status.
 */
export function ServerStatus(props: ServerStatusProps) {
  return props.url === undefined ? <PublishedStatus {...props} /> : <EndpointStatus {...props} />;
}

function EndpointStatus({ url, gameId, refreshMs = 60_000, timeoutMs = 5_000, label: heading, showPlayers = true, dotColor, className }: ServerStatusProps) {
  const [status, setStatus] = useState<Status | null>(null);

  useEffect(() => {
    setStatus(null);
    if (!url) return;
    let live = true;
    const load = () =>
      fetchStatus(url, timeoutMs, gameId).then((s) => {
        if (live) setStatus(s);
      });
    void load();
    const timer = setInterval(load, refreshMs);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [url, gameId, refreshMs, timeoutMs]);

  if (!url || !status) return null;
  return withCaption(
    heading,
    <span className={cn("inline-flex max-w-full min-w-0 items-start gap-1.5 text-xs text-foreground/85", className)}>
      <span aria-hidden className={cn(DOT_BOX, status.online ? "bg-emerald-400" : "bg-foreground/40")} style={dotStyle(status.online, dotColor)} />
      <span className="min-w-0">{label(showPlayers ? status : { online: status.online })}</span>
    </span>,
  );
}
