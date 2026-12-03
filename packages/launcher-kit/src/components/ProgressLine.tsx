import type { GameController } from "../hooks/useGame";
import type { LauncherUpdateController } from "../hooks/useLauncherUpdate";
import { formatBytePair, formatBytes, formatDuration } from "../format";
import { t } from "../i18n";
import { LauncherUpdateNotice } from "./LauncherUpdateNotice";
import { cn } from "./ui/cn";

export interface ProgressLineProps {
  game: GameController;
  /** The launcher's own update, for its notice above the line. */
  update?: LauncherUpdateController;
  className?: string;
}

/**
 * The status column next to Play: the launcher-update notice (when there is one), a phase line ("Updating · 312
 * / 580 MB" with speed and time left, "Checking for updates…", "Up to date", or the error) and a thin accent bar.
 * The line and bar are always there, so the layout keeps its height in every state.
 */
export function ProgressLine({ game, update, className }: ProgressLineProps) {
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
      right.push(t("progress.speed", { speed: formatBytes(progress.bytesPerSec) }));
      if (progress.etaSec !== undefined) right.push(t("progress.eta", { eta: formatDuration(progress.etaSec) }));
    }
  }

  return (
    <div className={cn("flex w-full min-w-0 flex-col", className)}>
      {update && <LauncherUpdateNotice launcher={update} retryDisabled={busy} className="mb-1 truncate" />}
      {state === "error" && error ? (
        <p data-phase role="alert" className="mb-1.5 truncate text-xs text-destructive">
          {t("error.title")}: {error.message}
        </p>
      ) : (
        <div data-phase className="mb-1.5 flex min-w-0 justify-between gap-3 text-xs whitespace-nowrap text-foreground/70">
          <span className="min-w-0 truncate">{left}</span>
          {right.length > 0 && <span className="shrink-0">{right.join(" · ")}</span>}
        </div>
      )}
      <div
        data-bar
        role="progressbar"
        aria-label={t("progress.label")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={state === "ready" ? 100 : pct}
        className="h-1 overflow-hidden bg-white/10"
      >
        <div
          className={cn(
            "h-full bg-accent shadow-[0_0_10px_var(--accent-glow)] transition-[width] duration-300",
            busy && pct === undefined && "w-1/3 animate-pulse",
          )}
          style={busy && pct === undefined ? undefined : { width: `${state === "ready" || state === "running" ? 100 : (pct ?? 0)}%` }}
        />
      </div>
    </div>
  );
}
