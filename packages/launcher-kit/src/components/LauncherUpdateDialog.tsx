import { ArrowDownToLine, LoaderCircle, RotateCw } from "lucide-react";
import type { LauncherUpdateController } from "../hooks/useLauncherUpdate";
import { languageInfo, ltr, t, useLanguage } from "../i18n";
import { fillStyle } from "./ProgressLine";
import { Button } from "./ui/button";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "./ui/dialog";

export interface LauncherUpdateDialogProps {
  update: LauncherUpdateController;
  /**
   * The game is updating or running: Update now waits (it is disabled, with a line saying why) and Later is the way
   * out. The launcher restarts to install, which would cut a game update short.
   */
  busy?: boolean;
  className?: string;
}

/**
 * The launcher's own update, in a dialog in the page's theme: "A new launcher version is ready", the version, a big
 * Update now and a Later. Asks in prompt mode (`useLauncherUpdate({ mode: "prompt" })`); in every mode it is up while
 * the update installs, with the download's progress and then "Restarting the launcher…", so the launcher closing to
 * restart doesn't look like a crash. Nothing can close it then. After a failed install it offers Retry and Later; the
 * reason stays out of the player's way. Render it once, anywhere in the page.
 */
export function LauncherUpdateDialog({ update, busy = false, className }: LauncherUpdateDialogProps) {
  useLanguage();
  const open = Boolean(update.prompting) || update.installing;
  if (!open) return null;

  const { installing, restarting, progress, installFailed } = update;
  const v = update.available?.version;
  const version = v ? ltr(v) : "";
  const pct = progress?.total ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100)) : undefined;

  return (
    <Dialog open onOpenChange={(o) => !o && !installing && update.later?.()}>
      <DialogContent
        dir={languageInfo().dir}
        closeLabel={t("selfUpdate.later")}
        closable={false}
        data-lk-launcher-update={restarting ? "restarting" : installing ? "installing" : installFailed ? "failed" : "ready"}
        className={cn("flex w-[min(88vw,420px)] flex-col items-center gap-4 px-7 pt-8 pb-6 text-center", className)}
      >
        <span aria-hidden className="grid size-14 place-items-center rounded-full bg-accent/15 text-accent [&_svg]:size-7">
          {installing ? <LoaderCircle className="animate-spin" /> : <ArrowDownToLine />}
        </span>
        <div className="flex flex-col gap-1.5">
          <DialogTitle className="text-lg font-bold">{t("selfUpdate.title")}</DialogTitle>
          <DialogDescription className="text-sm text-foreground/70">
            {version ? t("selfUpdate.body", { version }) : t("selfUpdate.bodyNoVersion")}
          </DialogDescription>
        </div>

        {installing ? (
          <div className="flex w-full flex-col gap-2" role="status">
            <p className="text-sm font-medium">{restarting ? t("selfUpdate.restarting") : t("selfUpdate.downloading")}</p>
            <div
              role="progressbar"
              aria-label={restarting ? t("selfUpdate.restarting") : t("selfUpdate.downloading")}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={restarting ? 100 : pct}
              className="h-1.5 w-full overflow-hidden rounded-full bg-foreground/10"
            >
              <div
                data-lk-fill="bar"
                className={cn(
                  "h-full rounded-full bg-accent rtl:-scale-x-100 transition-[width] duration-300",
                  !restarting && pct === undefined && "w-1/3 animate-pulse",
                )}
                style={!restarting && pct === undefined ? undefined : fillStyle(restarting ? 100 : (pct ?? 0))}
              />
            </div>
          </div>
        ) : (
          <>
            {installFailed && (
              <p role="alert" className="text-sm text-destructive">
                {t("selfUpdate.failed")}
              </p>
            )}
            {busy && <p className="text-xs text-foreground/60">{t("selfUpdate.busy")}</p>}
            <div className="flex w-full flex-col gap-2 pt-1">
              <Button
                data-lk-fill="play"
                disabled={busy}
                onClick={() => void update.install()}
                className="h-12 w-full rounded-lg text-base font-bold"
              >
                {installFailed ? <RotateCw /> : <ArrowDownToLine />}
                {installFailed ? t("selfUpdate.retry") : t("selfUpdate.updateNow")}
              </Button>
              <Button variant="ghost" onClick={() => update.later?.()} className="w-full">
                {t("selfUpdate.later")}
              </Button>
            </div>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
