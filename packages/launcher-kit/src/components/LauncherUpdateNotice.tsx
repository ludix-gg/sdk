import type { LauncherUpdateController } from "../hooks/useLauncherUpdate";
import { ltr, t } from "../i18n";
import { errorText } from "../i18n/errors";
import { cn } from "./ui/cn";

export interface LauncherUpdateNoticeProps {
  launcher: LauncherUpdateController;
  /**
   * Disables Retry and Update now, e.g. while the game is updating or running (the launcher restarts to install, which
   * would cut the update short).
   */
  retryDisabled?: boolean;
  className?: string;
}

const ACTION =
  "cursor-pointer rounded px-1.5 py-0.5 font-semibold text-accent underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent/60 disabled:cursor-default disabled:opacity-55 disabled:hover:no-underline";

/**
 * One line above the progress bar about the launcher's own update: "Updating the launcher to 1.2.0…"
 * while it installs, a non-blocking "Launcher update failed · Retry" after a failed install (the
 * game update goes ahead regardless), and "Launcher 1.2.0 is ready · Update now" after the player
 * picked Later in the update dialog. Nothing otherwise.
 */
export function LauncherUpdateNotice({ launcher, retryDisabled, className }: LauncherUpdateNoticeProps) {
  const version = ltr(launcher.available?.version ?? "");
  if (launcher.installing) {
    return (
      <p role="status" className={cn("text-xs text-foreground/70", className)}>
        {t("selfUpdate.installing", { version })}
      </p>
    );
  }
  const failed = launcher.installFailed;
  if (!failed && !(launcher.deferred && launcher.available)) return null;
  return (
    <p
      role="status"
      title={failed && launcher.error ? (errorText(launcher.error).detail ?? launcher.error.message) : undefined}
      className={cn("flex items-center gap-2 text-xs text-foreground/70", className)}
    >
      <span className="min-w-0 truncate">{failed ? t("selfUpdate.failed") : t("selfUpdate.ready", { version })}</span>
      <button type="button" disabled={retryDisabled} onClick={() => void launcher.install()} className={cn("shrink-0", ACTION)}>
        {failed ? t("selfUpdate.retry") : t("selfUpdate.updateNow")}
      </button>
    </p>
  );
}
