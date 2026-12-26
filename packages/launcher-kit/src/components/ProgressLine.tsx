import type { CSSProperties } from "react";
import type { GameController } from "../hooks/useGame";
import type { LauncherUpdateController } from "../hooks/useLauncherUpdate";
import { formatBytePair, formatDuration, formatSpeed } from "../format";
import { t } from "../i18n";
import { errorText } from "../i18n/errors";
import { LauncherUpdateNotice } from "./LauncherUpdateNotice";
import { cn } from "./ui/cn";

export interface ProgressLineProps {
  game: GameController;
  /** The launcher's own update, for its notice above the line. */
  update?: LauncherUpdateController;
  /**
   * Something else the launcher's restart would cut short, e.g. another game updating in the background (a page with
   * several games). The notice's Update now and Retry wait while this game, or this, is busy.
   */
  busy?: boolean;
  /** The bar's height in px (default 4). */
  thickness?: number;
  /** The phase line above the bar (default true). An error always shows. */
  showText?: boolean;
  /** An error may take a second line rather than be cut short (default false). */
  wrapError?: boolean;
  className?: string;
}

/**
 * The status column next to Play: the launcher-update notice (when there is one), a phase line ("Updating · 312
 * / 580 MB" with speed and time left, "Checking for updates…", "Up to date", or the error) and a thin accent bar.
 * The line and bar are always there, so the layout keeps its height in every state.
 */
/** A progress fill's style at `pct`%: its width, and a background size that makes an accent gradient span the
 * whole bar rather than squeeze into the filled part (see styles.css). */
export function fillStyle(pct: number): CSSProperties {
  return pct > 0 ? { width: `${pct}%`, backgroundSize: `${+(10000 / pct).toFixed(2)}% 100%` } : { width: "0%" };
}

export function ProgressLine({ game, update, busy: othersBusy = false, thickness, showText = true, wrapError = false, className }: ProgressLineProps) {
  const { state, progress, error } = game;
  const busy = state === "checking" || state === "updating";
  const pct = busy && progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : undefined;

  let left: string = " ";
  const right: string[] = [];
  if (state === "ready" || state === "running") left = t("progress.ready");
  else if (busy && !progress) left = t("progress.checking");
  else if (busy && progress?.phase === "deleting") left = t("progress.deleting");
  else if (busy && progress) {
    left = t("progress.downloading", formatBytePair(progress.done, progress.total));
    if (progress.bytesPerSec > 0) {
      right.push(formatSpeed(progress.bytesPerSec));
      if (progress.etaSec !== undefined) right.push(t("progress.eta", { eta: formatDuration(progress.etaSec) }));
    }
  }

  return (
    <div className={cn("flex w-full min-w-0 flex-col", className)}>
      {update && <LauncherUpdateNotice launcher={update} retryDisabled={busy || state === "running" || othersBusy} className="mb-1 truncate" />}
      {state === "error" && error ? (
        <p data-phase role="alert" title={errorText(error).detail} className={cn("mb-1.5 text-xs text-destructive", wrapError ? "line-clamp-2" : "truncate")}>
          {t("error.title")}: {errorText(error).text}
        </p>
      ) : showText && (
        <div data-phase className="mb-1.5 flex min-w-0 flex-wrap justify-between gap-x-3 text-xs whitespace-nowrap text-foreground/70">
          {/* Too narrow for both: speed and time left wrap under the amount rather than cutting it short. */}
          <span className="min-w-0 truncate">{left}</span>
          {right.length > 0 && <span className="shrink-0 tabular-nums">{right.join(" · ")}</span>}
        </div>
      )}
      <div
        data-bar
        role="progressbar"
        aria-label={t("progress.label")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={state === "ready" ? 100 : pct}
        className="h-1 shrink-0 overflow-hidden bg-foreground/10"
        style={thickness === undefined ? undefined : { height: thickness }}
      >
        <div
          data-lk-fill="bar"
          className={cn(
            "h-full bg-accent rtl:-scale-x-100 shadow-[0_0_10px_var(--accent-glow)] transition-[width] duration-300",
            busy && pct === undefined && "w-1/3 animate-pulse",
          )}
          style={busy && pct === undefined ? undefined : fillStyle(state === "ready" || state === "running" ? 100 : (pct ?? 0))}
        />
      </div>
    </div>
  );
}
