import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { core, type ReleaseNoteDto } from "../core";
import { useCdn } from "../hooks/useCdn";
import { ltr, t } from "../i18n";
import { SafeMarkdown } from "../markdown";
import { mockReleaseNotes } from "../news/mock";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface WhatsNewProps {
  /** The game whose notes are checked; default the first game. */
  gameId?: string;
  /** The installed version (`useGame().version`): checked again whenever it changes, e.g. after an update. */
  version?: string;
  /** The CDN images must come from; default the baked one (none outside Tauri: no images). */
  cdn?: string;
  /** Adds an "All release notes" button that closes the notice and calls this (e.g. to open a `ReleaseNotes` page). */
  onShowAll?: () => void;
  className?: string;
}

/**
 * A "What's new in 1.5.0" dialog with the installed release's notes, shown once per release: when
 * `core.unseenReleaseNotes()` returns an entry (checked at mount and when `version` changes). Closing it in any way
 * marks the notes seen. Check failures show nothing. Outside Tauri it shows the newest mock entry until dismissed.
 */
export function WhatsNew({ gameId, version, cdn, onShowAll, className }: WhatsNewProps) {
  const [entry, setEntry] = useState<ReleaseNoteDto | null>(() => (isTauri() ? null : (mockReleaseNotes()[0] ?? null)));
  const base = useCdn(cdn);
  const marked = useRef(new Set<string>());

  useEffect(() => {
    if (!isTauri()) return;
    let live = true;
    core.unseenReleaseNotes(gameId).then(
      (e) => {
        if (live && e && !marked.current.has(e.releaseId)) setEntry(e);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [gameId, version]);

  const dismiss = () => {
    if (!entry) return;
    setEntry(null);
    if (!isTauri() || marked.current.has(entry.releaseId)) return;
    marked.current.add(entry.releaseId);
    core.markReleaseNotesSeen(entry.releaseId, gameId).catch(() => {});
  };

  if (!entry) return null;
  return (
    <Dialog open onOpenChange={(open) => !open && dismiss()}>
      <DialogContent
        closeLabel={t("releaseNotes.close")}
        aria-describedby={undefined}
        className={cn("flex max-h-[min(78vh,560px)] w-[min(76vw,560px)] flex-col", className)}
      >
        <DialogTitle className="px-6 pt-5 pe-12 text-base font-bold">
          {t("releaseNotes.whatsNew", { version: ltr(entry.version) })}
        </DialogTitle>
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-2">
          <SafeMarkdown markdown={entry.markdown} cdn={base} />
        </div>
        <div className="flex justify-end gap-2 px-6 pt-2 pb-5">
          {onShowAll && (
            <button
              type="button"
              onClick={() => {
                dismiss();
                onShowAll();
              }}
              className="cursor-pointer rounded-md px-3 py-1.5 text-sm font-semibold text-foreground/80 outline-none hover:bg-foreground/8 hover:text-foreground focus-visible:ring-2 focus-visible:ring-accent/60"
            >
              {t("releaseNotes.showAll")}
            </button>
          )}
          <button
            type="button"
            onClick={dismiss}
            className="cursor-pointer rounded-md bg-accent px-4 py-1.5 text-sm font-semibold text-accent-foreground outline-none hover:bg-accent-hover focus-visible:ring-2 focus-visible:ring-foreground/70"
          >
            {t("releaseNotes.gotIt")}
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
