import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { core } from "../core";
import { formatCount } from "../format";
import { t } from "../i18n";
import { cn } from "./ui/cn";

export interface ServerStatusProps {
  /**
   * Returns `{online: boolean, players?: number}`. Empty or absent: nothing is shown. Inside the
   * launcher the core fetches the baked `statusUrl` itself (`server_status`), so the endpoint needs no
   * CORS headers and the page no network access; this URL is fetched directly only outside Tauri
   * (a browser preview such as `pnpm dev`).
   */
  url?: string;
  /** Re-fetch interval; default one minute. */
  refreshMs?: number;
  /** Per-request timeout; default 5 s. */
  timeoutMs?: number;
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

async function fetchStatus(url: string, timeoutMs: number): Promise<Status | null> {
  if (isTauri()) {
    try {
      return parse(await core.serverStatus());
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

/**
 * Server status badge for the title bar. Any failure (network, timeout, HTTP error, bad shape)
 * shows nothing rather than a wrong status.
 */
export function ServerStatus({ url, refreshMs = 60_000, timeoutMs = 5_000, className }: ServerStatusProps) {
  const [status, setStatus] = useState<Status | null>(null);

  useEffect(() => {
    setStatus(null);
    if (!url) return;
    let live = true;
    const load = () =>
      fetchStatus(url, timeoutMs).then((s) => {
        if (live) setStatus(s);
      });
    void load();
    const timer = setInterval(load, refreshMs);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [url, refreshMs, timeoutMs]);

  if (!url || !status) return null;
  return (
    <span className={cn("inline-flex items-center gap-1.5 text-xs text-foreground/85", className)}>
      <span
        aria-hidden
        className={cn("size-1.5 rounded-full", status.online ? "bg-emerald-400" : "bg-foreground/40")}
      />
      {label(status)}
    </span>
  );
}
