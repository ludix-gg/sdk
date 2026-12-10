import { useState } from "react";
import { core, toLudixError, type ChannelNotice } from "../core";
import { formatBytes } from "../format";
import { useChannelNotices, useChannels } from "../hooks/useChannels";
import { languageInfo, t, useLanguage } from "../i18n";
import { channelErrorText } from "../i18n/errors";
import { Button } from "./ui/button";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface AccessEndedNoticeProps {
  className?: string;
}

type Ended = Extract<ChannelNotice, { type: "access-ended" }>;

const isEnded = (n: ChannelNotice): n is Ended => n.type === "access-ended";

/**
 * "Your Beta access has ended." as a dialog, when the launcher found that this computer lost a channel (the game is
 * already back on live). With Beta's files installed it offers "Remove Beta files (12.4 GB)" and "Keep for now"; the
 * files stay until the player removes them (also from Settings → Game).
 */
export function AccessEndedNotice({ className }: AccessEndedNoticeProps) {
  useLanguage();
  const { notices, dismiss } = useChannelNotices();
  const notice = notices.find(isEnded);
  const { refresh } = useChannels(notice?.game ?? "");
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState<string>();
  if (!notice) return null;

  const close = () => {
    dismiss(notice);
    setError(undefined);
  };

  const remove = async () => {
    setError(undefined);
    setRemoving(true);
    try {
      await core.removeChannel(notice.game, notice.channel);
      close();
      void refresh();
    } catch (e) {
      setError(channelErrorText(toLudixError(e), notice.label));
    } finally {
      setRemoving(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && close()}>
      <DialogContent
        dir={languageInfo().dir}
        closeLabel={t("releaseNotes.close")}
        aria-describedby={undefined}
        className={cn("flex w-[min(86vw,440px)] flex-col gap-3 px-6 pt-5 pb-5", className)}
      >
        <DialogTitle className="pe-8 text-base font-bold">{t("channels.accessEnded", { label: notice.label })}</DialogTitle>
        {error && (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        )}
        {notice.installedBytes > 0 && (
          <div className="flex flex-wrap justify-end gap-2 pt-1">
            <Button variant="secondary" disabled={removing} onClick={close}>
              {t("channels.keep")}
            </Button>
            <Button disabled={removing} onClick={() => void remove()}>
              {t("channels.removeFiles", { label: notice.label, size: formatBytes(notice.installedBytes) })}
            </Button>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
