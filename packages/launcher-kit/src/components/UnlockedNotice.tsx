import { useState } from "react";
import { Check } from "lucide-react";
import { core, toLudixError, type ChannelNotice } from "../core";
import { useChannelNotices } from "../hooks/useChannels";
import { languageInfo, t, useLanguage } from "../i18n";
import { channelErrorText } from "../i18n/errors";
import { ChannelInstallNotice, channelLabel } from "./ChannelInstallNotice";
import { Button } from "./ui/button";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface UnlockedNoticeProps {
  /** Install was pressed (after the install notice): start that channel's update. The channel is already selected. */
  onInstall: (gameId: string, channel: string) => void;
  /**
   * Install was pressed for a private game an invite link just added (after the install notice): start its update on the
   * default channel. Without it such a game's notice only says that it was added.
   */
  onInstallGame?: (gameId: string) => void;
  className?: string;
}

type Shown = Extract<ChannelNotice, { type: "unlocked" | "unlock-failed" | "channel-locked" | "game-added" }>;

const isShown = (n: ChannelNotice): n is Shown => n.type !== "access-ended" && n.type !== "game-ended";

/**
 * What an invite link did, as a dialog: "Beta unlocked" with Install (then `ChannelInstallNotice`) and Add desktop
 * shortcut; or "Vega Rift is now in your launcher" with Install and Not now; or why the link couldn't be used; or that a `--channel` shortcut named a channel that isn't unlocked here.
 * One at a time, oldest first, including the ones raised before the page loaded.
 */
export function UnlockedNotice({ onInstall, onInstallGame, className }: UnlockedNoticeProps) {
  useLanguage();
  const { notices, dismiss } = useChannelNotices();
  const [installing, setInstalling] = useState<{ game: string; name?: string; channel?: string }>();
  const [shortcut, setShortcut] = useState<"idle" | "busy" | "done">("idle");
  const [error, setError] = useState<string>();

  if (installing) {
    return (
      <ChannelInstallNotice
        gameId={installing.game}
        gameName={installing.name}
        channel={installing.channel}
        onInstall={() => (installing.channel === undefined ? onInstallGame?.(installing.game) : onInstall(installing.game, installing.channel))}
        onClose={() => setInstalling(undefined)}
        className={className}
      />
    );
  }

  const notice = notices.find(isShown);
  if (!notice) return null;

  const close = () => {
    dismiss(notice);
    setShortcut("idle");
    setError(undefined);
  };

  const addShortcut = async (game: string, channel: string) => {
    setError(undefined);
    setShortcut("busy");
    try {
      await core.createChannelShortcut(game, channel);
      setShortcut("done");
    } catch (e) {
      setShortcut("idle");
      setError(channelErrorText(toLudixError(e), notice.type === "unlocked" ? notice.label : undefined));
    }
  };

  const title =
    notice.type === "unlocked"
      ? t("channels.unlocked", { label: notice.label })
      : notice.type === "channel-locked"
        ? t("channels.locked", { label: channelLabel([], notice.channel) })
        : notice.type === "game-added"
          ? t("games.added", { game: notice.name })
          : notice.message;
  const good = notice.type === "unlocked" || notice.type === "game-added";

  return (
    <Dialog open onOpenChange={(o) => !o && close()}>
      <DialogContent
        dir={languageInfo().dir}
        closeLabel={t("releaseNotes.close")}
        aria-describedby={undefined}
        className={cn("flex w-[min(86vw,440px)] flex-col gap-3 px-6 pt-5 pb-5", className)}
      >
        <DialogTitle className={cn("pe-8", good ? "text-base font-bold" : "text-sm font-normal")}>
          {title}
        </DialogTitle>
        {error && (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        )}
        {notice.type === "unlocked" && (
          <div className="flex flex-wrap justify-end gap-2 pt-1">
            <Button
              variant="secondary"
              disabled={shortcut !== "idle"}
              onClick={() => void addShortcut(notice.game, notice.channel)}
            >
              {shortcut === "done" && <Check aria-hidden />}
              {t("channels.shortcut")}
            </Button>
            <Button
              onClick={() => {
                close();
                setInstalling({ game: notice.game, channel: notice.channel });
              }}
            >
              {t("channels.install")}
            </Button>
          </div>
        )}
        {notice.type === "game-added" && (notice.channel !== undefined || onInstallGame) && (
          <div className="flex flex-wrap justify-end gap-2 pt-1">
            <Button variant="secondary" onClick={close}>
              {t("games.notNow")}
            </Button>
            <Button
              onClick={() => {
                close();
                setInstalling({ game: notice.game, name: notice.name, channel: notice.channel });
              }}
            >
              {t("channels.install")}
            </Button>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
