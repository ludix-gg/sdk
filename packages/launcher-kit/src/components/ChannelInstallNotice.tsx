import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { core, toLudixError, type ChannelInstallInfo } from "../core";
import { formatBytes } from "../format";
import { useChannels } from "../hooks/useChannels";
import { languageInfo, ltr, t, useLanguage } from "../i18n";
import { channelErrorText, noBuildError } from "../i18n/errors";
import { Button } from "./ui/button";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "./ui/dialog";

export interface ChannelInstallNoticeProps {
  gameId: string;
  /** The channel; left out for the game's default one (a private game that was just added). */
  channel?: string;
  /** The game's name, shown when `channel` is left out. */
  gameName?: string;
  /** Install was pressed (the dialog then closes): start the channel's update, e.g. `useGame(gameId, channel).update()`. */
  onInstall: () => void;
  /** Closed without installing (✕, Esc, a click outside), or after Install. */
  onClose: () => void;
  className?: string;
}

/** "Beta" for a channel the launcher lists, else its name with a capital first letter. */
export function channelLabel(all: readonly { name: string; label: string }[], channel: string): string {
  return all.find((c) => c.name === channel)?.label ?? channel.charAt(0).toUpperCase() + channel.slice(1);
}

/**
 * Before a channel's first install, as a dialog: "Beta needs 12.4 GB. 80 GB free on D:", with Install and Change folder.
 * When live's folder can't have a sibling (a drive root), only Change folder is offered until the player picks one.
 * Change folder uses `@tauri-apps/plugin-dialog` (`dialog:allow-open`, as Settings → Game).
 */
export function ChannelInstallNotice({ gameId, channel: given, gameName, onInstall, onClose, className }: ChannelInstallNoticeProps) {
  useLanguage();
  const { all } = useChannels(gameId);
  // Known once the launcher listed the game's channels.
  const channel = given ?? all.find((c) => c.default)?.name;
  const label = given === undefined ? (gameName ?? gameId) : channelLabel(all, given);
  const [info, setInfo] = useState<ChannelInstallInfo>();
  const [error, setError] = useState<string>();
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    if (channel === undefined) return;
    let live = true;
    setInfo(undefined);
    core.channelInstallInfo(gameId, channel).then(
      (i) => live && setInfo(i),
      (e) => live && setError(channelErrorText(toLudixError(e), label)),
    );
    return () => {
      live = false;
    };
  }, [gameId, channel]);

  const changeFolder = async () => {
    if (channel === undefined) return;
    setError(undefined);
    setPicking(true);
    try {
      const picked = await open({ directory: true, title: t("game.chooseFolder"), defaultPath: info?.dir ?? undefined });
      if (typeof picked !== "string") return;
      await (given === undefined ? core.setInstallDir(gameId, picked) : core.setChannelDir(gameId, channel, picked));
      setInfo(await core.channelInstallInfo(gameId, channel));
    } catch (e) {
      setError(channelErrorText(toLudixError(e), label));
    } finally {
      setPicking(false);
    }
  };

  const sizes =
    info && !info.needsChoice && info.neededBytes !== null && info.freeBytes !== null && info.drive !== null
      ? t("channels.needs", {
          label,
          size: formatBytes(info.neededBytes),
          free: formatBytes(info.freeBytes),
          drive: ltr(info.drive),
        })
      : undefined;
  const noBuild = info?.noBuild && noBuildError(info.noBuild).message;
  // Install waits for the folder to be known; after a failed look-up it is still offered (the update says what's wrong).
  const canInstall = (info !== undefined && !info.needsChoice && !info.noBuild) || (info === undefined && error !== undefined);

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent
        dir={languageInfo().dir}
        closeLabel={t("releaseNotes.close")}
        aria-describedby={sizes ? "channel-install-sizes" : undefined}
        className={cn("flex w-[min(86vw,440px)] flex-col gap-3 px-6 pt-5 pb-5", className)}
      >
        <DialogTitle className="pe-8 text-base font-bold">{label}</DialogTitle>
        {sizes && (
          <DialogDescription id="channel-install-sizes" className="text-sm text-foreground/80">
            {sizes}
          </DialogDescription>
        )}
        {(error ?? noBuild) && (
          <p role="alert" className="text-xs text-destructive">
            {error ?? noBuild}
          </p>
        )}
        <div className="flex flex-wrap justify-end gap-2 pt-1">
          {!noBuild && (
            <Button variant="secondary" disabled={picking} onClick={() => void changeFolder()}>
              {t("channels.changeFolder")}
            </Button>
          )}
          {canInstall && (
            <Button
              disabled={picking}
              onClick={() => {
                onInstall();
                onClose();
              }}
            >
              {t("channels.install")}
            </Button>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
