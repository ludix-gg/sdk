import type { ReactNode } from "react";
import { Countdown } from "./Countdown";
import { Discord } from "./Discord";
import { PlayerCount } from "./PlayerCount";
import { ServerStatus } from "./ServerStatus";
import { Trailer } from "./Trailer";
import { cn } from "./ui/cn";

/** One entry of a `widgets` option's value (`template.json` type `widgets`). */
export type WidgetEntry =
  | { kind: "serverStatus"; slot: string; label?: string }
  | { kind: "playerCount"; slot: string; label?: string }
  | { kind: "countdown"; slot: string; title: string; at: string; done?: string; hideWhenEnded?: boolean }
  | { kind: "discord"; slot: string; invite: string; serverId?: string; label?: string }
  | { kind: "trailer"; slot: string; url: string; title?: string };

export type WidgetKind = WidgetEntry["kind"];

export const WIDGET_KINDS: readonly WidgetKind[] = ["serverStatus", "playerCount", "countdown", "discord", "trailer"];

const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * The entries of a `widgets` value placed in `slot`, in list order. Entries of an unknown kind or with a missing
 * required field are skipped (the build's checks refuse them; a preview may still pass one while it is being edited).
 */
export function widgetsIn(value: unknown, slot: string): WidgetEntry[] {
  if (!Array.isArray(value)) return [];
  const out: WidgetEntry[] = [];
  for (const v of value) {
    if (!isObj(v) || v.slot !== slot) continue;
    const label = str(v.label);
    switch (v.kind) {
      case "serverStatus":
      case "playerCount":
        out.push({ kind: v.kind, slot, ...(label ? { label } : {}) });
        break;
      case "countdown": {
        const title = str(v.title);
        const at = str(v.at);
        if (title === undefined || !at) break;
        const done = str(v.done);
        out.push({ kind: "countdown", slot, title, at, ...(done ? { done } : {}), ...(v.hideWhenEnded === true ? { hideWhenEnded: true } : {}) });
        break;
      }
      case "discord": {
        const invite = str(v.invite);
        if (!invite) break;
        const serverId = str(v.serverId);
        out.push({ kind: "discord", slot, invite, ...(serverId ? { serverId } : {}), ...(label ? { label } : {}) });
        break;
      }
      case "trailer": {
        const url = str(v.url);
        if (!url) break;
        const title = str(v.title);
        out.push({ kind: "trailer", slot, url, ...(title ? { title } : {}) });
        break;
      }
    }
  }
  return out;
}

export interface WidgetsProps {
  /** The `widgets` option's value, as the config holds it. */
  value: unknown;
  /** The slot to render (an id from the option's `slots`). */
  slot: string;
  /** Status widgets read this game's `status.json` instead of the launcher's (Realms: each game's own value and id). */
  gameId?: string;
  /** Show the owner's status message after the server status badge (default true). */
  showMessage?: boolean;
  /** Player count: "1,204 / 2,000 players" when the game server sends a maximum (default true). */
  showMax?: boolean;
  /** Player count's look (default `badge`). */
  playerCountVariant?: "badge" | "big";
  /** Countdown's look (default `tiles`). */
  countdownVariant?: "tiles" | "inline";
  /** Discord's look (default `row`; `stacked` or `auto` for a narrow column). */
  discordVariant?: "row" | "stacked" | "auto";
  /** The column's class; default a vertical stack. */
  className?: string;
  /** Each widget's wrapper class. */
  itemClassName?: string;
}

type Look = Pick<WidgetsProps, "gameId" | "showMessage" | "showMax" | "playerCountVariant" | "countdownVariant" | "discordVariant">;

function widget(w: WidgetEntry, look: Look): ReactNode {
  const { gameId, showMessage = true, showMax = true, playerCountVariant, countdownVariant, discordVariant } = look;
  switch (w.kind) {
    case "serverStatus":
      return <ServerStatus gameId={gameId} label={w.label} showMessage={showMessage} />;
    case "playerCount":
      return <PlayerCount gameId={gameId} label={w.label} showMax={showMax} variant={playerCountVariant} />;
    case "countdown":
      return <Countdown target={w.at} label={w.title} endedLabel={w.done} hideWhenEnded={w.hideWhenEnded} variant={countdownVariant} />;
    case "discord":
      return <Discord invite={w.invite} serverId={w.serverId} label={w.label} variant={discordVariant} />;
    case "trailer":
      return <Trailer url={w.url} title={w.title} />;
  }
}

/**
 * The widgets the owner placed in one slot, in list order. Each widget hides itself when it has nothing to show (no
 * status published, an ended countdown with `hideWhenEnded`, …); with none placed the slot renders nothing.
 */
export function Widgets({ value, slot, className, itemClassName, ...look }: WidgetsProps) {
  const entries = widgetsIn(value, slot);
  if (entries.length === 0) return null;
  return (
    <div data-widgets={slot} className={cn("flex flex-col gap-3", className)}>
      {entries.map((w, i) => (
        <div key={`${i}:${w.kind}`} data-widget={w.kind} className={cn("empty:hidden", itemClassName)}>
          {widget(w, look)}
        </div>
      ))}
    </div>
  );
}
