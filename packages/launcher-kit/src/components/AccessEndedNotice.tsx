import { useState } from "react";
import { core, gameDisplayName, toLudixError, type ChannelNotice, type PublicConfig } from "../core";
import { formatBytes } from "../format";
import { useChannelNotices, useChannels } from "../hooks/useChannels";
import { languageInfo, t, useLanguage } from "../i18n";
import { channelErrorText } from "../i18n/errors";
import { useGameName } from "../hooks/useGameName";
import { ConfirmDialog } from "./ConfirmDialog";
import { Button } from "./ui/button";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface AccessEndedNoticeProps {
  className?: string;
  /** The game's display name for the Remove confirmation (a template's `serverName`); else the install folder's name. */
  gameName?: string;
  /** The launcher's config: each notice's game is named from it (`gameDisplayName`); `gameName` takes precedence. */
  config?: PublicConfig;
}

type Ended = Extract<ChannelNotice, { type: "access-ended" | "game-ended" }>;

const isEnded = (n: ChannelNotice): n is Ended => n.type === "access-ended" || n.type === "game-ended";

/**
 * "Your Beta access has ended." as a dialog, when the launcher found that this computer lost a channel (the game is
 * already back on live). With Beta's files installed it offers "Remove Beta files (12.4 GB)" and "Keep for now"; the
 * files stay until the player removes them (also from Settings → Game). The same for a private game that left the
 * launcher: "Your access to Vega Rift has ended." (its kept files are also in Settings → Launcher).
 */
export function AccessEndedNotice({ className, gameName, config }: AccessEndedNoticeProps) {
  useLanguage();
  const { notices, dismiss } = useChannelNotices();
  const notice = notices.find(isEnded);
  const { refresh } = useChannels(notice?.game ?? "");
  const [asking, setAsking] = useState(false);
  const ended = notice?.type === "game-ended" ? notice : undefined;
  const game = useGameName(notice?.game ?? "", ended?.name ?? gameName ?? (config && notice ? gameDisplayName(config, notice.game) : undefined), asking);
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState<string>();
  if (!notice) return null;

  // What the files are called: the game's name, or the channel's.
  const label = notice.type === "game-ended" ? notice.name : notice.label;
  const removeText = t("channels.removeFiles", { label, size: formatBytes(notice.installedBytes) });
  const title =
    notice.type === "access-ended"
      ? t("channels.accessEnded", { label })
      : t(notice.removed ? "games.removed" : "games.ended", { game: label });

  const close = () => {
    setAsking(false);
    dismiss(notice);
    setError(undefined);
  };

  const remove = async () => {
    setAsking(false);
    setError(undefined);
    setRemoving(true);
    try {
      if (notice.type === "game-ended") await core.removeKeptFiles(notice.game);
      else await core.removeChannel(notice.game, notice.channel);
      close();
      void refresh();
    } catch (e) {
      setError(channelErrorText(toLudixError(e), label));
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
        <DialogTitle className="pe-8 text-base font-bold">{title}</DialogTitle>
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
            <Button disabled={removing} onClick={() => setAsking(true)}>
              {removeText}
            </Button>
          </div>
        )}
        {asking && (
          <ConfirmDialog
            message={notice.type === "game-ended" ? t("games.confirmRemove", { game: label }) : t("channels.confirmRemove", { game, label })}
            confirmLabel={removeText}
            onCancel={() => setAsking(false)}
            onConfirm={() => void remove()}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}
