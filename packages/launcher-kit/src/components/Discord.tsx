import type { CSSProperties } from "react";
import { core, type DiscordWidgetDto } from "../core";
import { formatCount } from "../format";
import { useContent } from "../hooks/useContent";
import { t, useLanguage } from "../i18n";
import { mockDiscord } from "../news/mock";
import { BrandIcon } from "./Links";
import { cn } from "./ui/cn";

export interface DiscordProps {
  /**
   * The server's invite: `https://discord.gg/<code>`, `https://discord.com/invite/<code>`, `discord.gg/<code>` or the
   * bare code. Without one the widget's own invite is used, if the server set one.
   */
  invite?: string;
  /**
   * The server id (17–20 digits), to show its name and how many members are online. The server's owner must turn on
   * Server Settings › Widget. Without it (or with the widget off) the card shows only `label` and the Join button.
   */
  serverId?: string;
  /** The card's heading when there is no widget name (default: "Discord"). */
  label?: string;
  /** Re-read the widget every this many ms (default 5 minutes). */
  refreshMs?: number;
  /**
   * `row` (default): icon, name and Join on one line. `stacked`: Join on its own full-width line below the name, for a
   * narrow column. `auto`: `row`, switching to `stacked` when the card is narrower than 16rem (a container query).
   */
  variant?: "row" | "stacked" | "auto";
  className?: string;
  style?: CSSProperties;
}

const CODE = /^[A-Za-z0-9-]{1,64}$/;

/** An invite as `https://discord.com/invite/<code>`; null for anything that is not a plain Discord invite. */
export function discordInvite(invite: string | undefined): string | null {
  const s = invite?.trim();
  if (!s) return null;
  if (CODE.test(s)) return `https://discord.com/invite/${s}`;
  let u: URL;
  try {
    u = new URL(/^[a-z][a-z0-9+.-]*:/i.test(s) ? s : `https://${s}`);
  } catch {
    return null;
  }
  if (
    (u.protocol !== "https:" && u.protocol !== "http:") ||
    u.username ||
    u.password ||
    u.port
  )
    return null;
  const host = u.hostname.toLowerCase().replace(/^www\./, "");
  const path = u.pathname.replace(/\/+$/, "");
  const code =
    host === "discord.gg"
      ? path.slice(1)
      : host === "discord.com" || host === "discordapp.com"
        ? path.match(/^\/invite\/([^/]+)$/)?.[1]
        : undefined;
  return code && CODE.test(code) ? `https://discord.com/invite/${code}` : null;
}

/** Whether `id` looks like a Discord server id (a snowflake: 17–20 digits). */
export function isDiscordServerId(id: string | undefined): id is string {
  return !!id && /^\d{17,20}$/.test(id.trim());
}

/**
 * A Discord server's public widget (`core.discordWidget`), re-read every `refreshMs`; null without a valid server id, or
 * while the server's widget is off. `mockDiscord()` outside Tauri.
 */
export function useDiscordWidget(
  serverId: string | undefined,
  refreshMs = 300_000,
) {
  const id = isDiscordServerId(serverId) ? serverId.trim() : "";
  const { data, loading, error } = useContent<DiscordWidgetDto | null>(
    () => (id ? core.discordWidget(id) : Promise.resolve(null)),
    () => (id ? mockDiscord() : null),
    null,
    refreshMs,
    id,
  );
  return { widget: id ? data : null, loading, error };
}

/**
 * A Discord card: the server's name and how many members are online (when its widget is on) and a Join button that
 * opens the invite in the player's browser. Nothing from Discord is loaded into the launcher; the core reads the
 * widget's name and count. Shows nothing without an invite or a widget.
 */
export function Discord({
  invite,
  serverId,
  label,
  refreshMs,
  variant = "row",
  className,
  style,
}: DiscordProps) {
  useLanguage();
  const { widget } = useDiscordWidget(serverId, refreshMs);
  const link = discordInvite(invite) ?? discordInvite(widget?.instantInvite);
  if (!link && !widget) return null;
  const name = widget?.name || label?.trim() || "Discord";
  return (
    <div
      data-variant={variant}
      style={style}
      className={cn(
        "rounded-lg border border-foreground/10 bg-background/50 p-3 backdrop-blur-sm",
        variant === "auto" && "@container",
        className,
      )}
    >
      <div
        className={cn(
          "flex items-center gap-3",
          variant !== "row" && "flex-wrap",
        )}
      >
        <span
          aria-hidden
          className="flex size-10 shrink-0 items-center justify-center rounded-md bg-[#5865f2] text-white"
        >
          <BrandIcon brand="discord" />
        </span>
        <div className="min-w-0 flex-1">
          <p className="truncate text-sm font-semibold text-foreground">
            <bdi>{name}</bdi>
          </p>
          {widget && (
            <p className="flex items-center gap-1.5 text-xs text-foreground/70">
              <span
                aria-hidden
                className="size-1.5 rounded-full bg-emerald-400"
              />
              {t("discord.online", {
                count: formatCount(widget.presenceCount),
              })}
            </p>
          )}
        </div>
        {link && (
          <button
            type="button"
            onClick={() => core.openUrl(link).catch(() => {})}
            className={cn(
              "shrink-0 rounded-md bg-[#5865f2] px-3 py-1.5 text-xs font-semibold text-white transition-colors hover:bg-[#4752c4]",
              variant === "stacked" && "basis-full",
              variant === "auto" && "@max-[16rem]:basis-full",
            )}
          >
            {t("discord.join")}
          </button>
        )}
      </div>
    </div>
  );
}
