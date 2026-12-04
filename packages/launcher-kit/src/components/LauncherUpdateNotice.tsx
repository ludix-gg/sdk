import type { LauncherUpdateController } from "../hooks/useLauncherUpdate";
import { ltr, t } from "../i18n";
import { errorText } from "../i18n/errors";
import { cn } from "./ui/cn";

export interface LauncherUpdateNoticeProps {
  launcher: LauncherUpdateController;
  /** Disables Retry, e.g. while the game is updating (a relaunch would cut the update short). */
  retryDisabled?: boolean;
  className?: string;
}

/**
 * One line above the progress bar about the launcher's own update: "Updating the launcher to 1.2.0…"
 * while it installs, and a non-blocking "Launcher update failed · Retry" after a failed install (the
 * game update goes ahead regardless). Nothing otherwise.
 */
export function LauncherUpdateNotice({ launcher, retryDisabled, className }: LauncherUpdateNoticeProps) {
  if (launcher.installing) {
    return (
      <p role="status" className={cn("text-xs text-foreground/70", className)}>
        {t("selfUpdate.installing", { version: ltr(launcher.available?.version ?? "") })}
      </p>
    );
  }
  if (!launcher.installFailed) return null;
  return (
    <p role="status" title={launcher.error && (errorText(launcher.error).detail ?? launcher.error.message)} className={cn("flex items-center gap-2 text-xs text-foreground/70", className)}>
      <span>{t("selfUpdate.failed")}</span>
      <button
        type="button"
        disabled={retryDisabled}
        onClick={() => void launcher.install()}
        className="cursor-pointer rounded px-1.5 py-0.5 font-semibold text-accent underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent/60 disabled:cursor-default disabled:opacity-55 disabled:hover:no-underline"
      >
        {t("selfUpdate.retry")}
      </button>
    </p>
  );
}
