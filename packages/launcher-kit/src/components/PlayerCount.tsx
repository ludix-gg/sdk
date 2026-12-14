import { Users } from "lucide-react";
import type { GameStatusDto } from "../core";
import { formatCount } from "../format";
import { useGameStatus } from "../hooks/useGameStatus";
import { t, useLanguage } from "../i18n";
import { cn } from "./ui/cn";
import { withCaption } from "./WidgetCaption";

export interface PlayerCountProps {
  /** A game's own count (its project's `status.json`) instead of the launcher's. */
  gameId?: string;
  /** Show "1,204 / 2,000 players" when the game server sends a maximum (default true). */
  showMax?: boolean;
  /** `badge` (default): an icon and one line. `big`: the number large with the words under it. */
  variant?: "badge" | "big";
  /** Milliseconds between reads (default 60 000). */
  refreshMs?: number;
  /** A heading above the count (hidden with it). */
  label?: string;
  className?: string;
}

/** The count's text, or null when there is none to show: only while the server is online and a count is fresh. */
export function playerCountLabel(s: GameStatusDto | null, showMax = true): string | null {
  if (!s || s.status !== "online" || !s.players) return null;
  const { online, max } = s.players;
  if (showMax && max !== undefined) return t("players.ofMax", { players: formatCount(online), max: formatCount(max) });
  return online === 1 ? t("players.onlineOne") : t("players.online", { players: formatCount(online) });
}

/**
 * How many players are online, as the owner's game server pushes it (`status.json`). Shows nothing while no count is
 * published, once it went stale (the server drops it), or while the server is not online.
 */
export function PlayerCount({ gameId, showMax = true, variant = "badge", refreshMs, label, className }: PlayerCountProps) {
  useLanguage();
  const { status } = useGameStatus({ gameId, ...(refreshMs === undefined ? {} : { refreshMs }) });
  const text = playerCountLabel(status, showMax);
  if (!text || !status?.players) return null;
  if (variant === "big") {
    return withCaption(
      label,
      <div className={cn("flex flex-col", className)}>
        <span className="text-3xl font-semibold tabular-nums text-foreground">{formatCount(status.players.online)}</span>
        <span className="text-xs tracking-[0.1em] uppercase text-foreground/65">
          {t("players.label")}
        </span>
      </div>,
    );
  }
  return withCaption(
    label,
    <span className={cn("inline-flex items-center gap-1.5 text-xs text-foreground/85", className)}>
      <Users aria-hidden className="size-3.5 shrink-0" />
      {text}
    </span>,
  );
}
