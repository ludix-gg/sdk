import { languageInfo, t, useLanguage } from "../i18n";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface ConfirmDialogProps {
  /** The one plain sentence that says what the action does. */
  message: string;
  /** The confirm button: the action's own label. */
  confirmLabel: string;
  onConfirm: () => void;
  /** Cancel, Esc and a click outside. */
  onCancel: () => void;
}

/** A plain "are you sure": the sentence, Cancel, and the action's own button. Cancel does nothing else. */
export function ConfirmDialog({ message, confirmLabel, onConfirm, onCancel }: ConfirmDialogProps) {
  useLanguage();
  return (
    <Dialog open onOpenChange={(o) => !o && onCancel()}>
      <DialogContent
        dir={languageInfo().dir}
        closeLabel={t("releaseNotes.close")}
        aria-describedby={undefined}
        className="flex w-[min(86vw,440px)] flex-col gap-3 px-6 pt-5 pb-5"
      >
        <DialogTitle className="pe-8 text-base font-bold">{message}</DialogTitle>
        <div className="flex flex-wrap justify-end gap-2 pt-1">
          <Button variant="secondary" onClick={onCancel}>
            {t("channels.cancel")}
          </Button>
          <Button onClick={onConfirm}>{confirmLabel}</Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
