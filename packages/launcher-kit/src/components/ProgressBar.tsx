import type { GameController } from "../hooks/useGame";
import { formatBytePair, formatBytes, formatDuration } from "../format";
import { t } from "../i18n";
import { errorText } from "../i18n/errors";
import { fillStyle } from "./ProgressLine";
import { cn } from "./ui/cn";

export interface ProgressBarProps {
  game: GameController;
  className?: string;
}

/**
 * Update progress: the bar, then `Updating · 412 / 660 MB` and `8.4 MB/s · 30 s left`. While
 * checking the bar is indeterminate. Renders nothing unless checking or updating; an error is
 * shown in its place.
 */
export function ProgressBar({ game, className }: ProgressBarProps) {
  const { state, progress, error } = game;

  if (state === "error" && error) {
    return (
      <p role="alert" title={errorText(error).detail} className={cn("text-xs text-destructive", className)}>
        {t("error.title")}: {errorText(error).text}
      </p>
    );
  }
  if (state !== "checking" && state !== "updating") return null;

  const pct = progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : undefined;
  let left: string;
  if (!progress) left = t("progress.checking");
  else if (progress.phase === "deleting") left = t("progress.deleting");
  else left = t("progress.downloading", formatBytePair(progress.done, progress.total));
  const right: string[] = [];
  if (progress && progress.phase === "downloading" && progress.bytesPerSec > 0) {
    right.push(t("progress.speed", { speed: formatBytes(progress.bytesPerSec) }));
    if (progress.etaSec !== undefined) right.push(t("progress.eta", { eta: formatDuration(progress.etaSec) }));
  }

  return (
    <div className={cn("w-full", className)}>
      <div
        role="progressbar"
        aria-label={t("progress.label")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        className="h-1.5 overflow-hidden rounded-full bg-white/12"
      >
        <div
          data-lk-fill="bar"
          className={cn(
            "h-full rounded-full bg-linear-to-r rtl:-scale-x-100 from-accent to-accent-hover transition-[width] duration-300",
            pct === undefined && "w-1/3 animate-pulse",
          )}
          style={pct === undefined ? undefined : fillStyle(pct)}
        />
      </div>
      <div className="mt-1 flex justify-between gap-3 text-xs text-foreground/70">
        <span>{left}</span>
        {right.length > 0 && <span>{right.join(" · ")}</span>}
      </div>
    </div>
  );
}
