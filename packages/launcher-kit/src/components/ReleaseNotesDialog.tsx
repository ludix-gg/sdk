import type { ReleaseNoteDto } from "../core";
import { t } from "../i18n";
import { ReleaseNotes } from "./ReleaseNotes";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface ReleaseNotesDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The notes to show; without them the game channel's notes are fetched. */
  notes?: ReleaseNoteDto[];
  /** The game whose notes are fetched; default the first game. */
  gameId?: string;
  /** The CDN images must come from; default the baked one. */
  cdn?: string;
  className?: string;
}

/** Every release's notes in a dialog: what `WhatsNew`'s "All release notes" opens in a template without a notes page. */
export function ReleaseNotesDialog({ open, onOpenChange, notes, gameId, cdn, className }: ReleaseNotesDialogProps) {
  if (!open) return null;
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent
        closeLabel={t("releaseNotes.close")}
        aria-describedby={undefined}
        className={cn("flex max-h-[min(82vh,600px)] w-[min(80vw,600px)] flex-col", className)}
      >
        <DialogTitle className="px-6 pt-5 pr-12 text-base font-bold">{t("releaseNotes.title")}</DialogTitle>
        <div className="min-h-0 flex-1 overflow-y-auto px-6 pt-2 pb-6">
          <ReleaseNotes
            notes={notes}
            gameId={gameId}
            cdn={cdn}
            fallback={<p className="text-sm text-foreground/60">{t("releaseNotes.none")}</p>}
          />
        </div>
      </DialogContent>
    </Dialog>
  );
}
