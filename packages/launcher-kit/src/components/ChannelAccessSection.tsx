import { useEffect, useState } from "react";
import { Check } from "lucide-react";
import { core, toLudixError } from "../core";
import { formatBytes } from "../format";
import { endedBytes, useChannels, type ChannelView } from "../hooks/useChannels";
import { t, useLanguage } from "../i18n";
import { channelErrorText } from "../i18n/errors";
import { Button } from "./ui/button";

export interface ChannelAccessSectionProps {
  gameId: string;
}

/**
 * Settings → Game, for a player with private channels: each unlocked channel with "Add desktop shortcut", "Remove Beta
 * from this computer (12.4 GB)" (when installed) and "Leave Beta". A channel whose access ended but whose files are
 * still here keeps only Remove. Nothing without such a channel. There is no field: channels are unlocked only through
 * the invite link.
 */
export function ChannelAccessSection({ gameId }: ChannelAccessSectionProps) {
  useLanguage();
  const { all } = useChannels(gameId);
  const shown = all.filter((c) => !c.default && (c.unlocked || c.installed));
  if (shown.length === 0) return null;
  return (
    <div data-channel-access>
      {shown.map((c) => (
        <ChannelRow key={c.name} gameId={gameId} channel={c} />
      ))}
    </div>
  );
}

function ChannelRow({ gameId, channel: c }: { gameId: string; channel: ChannelView }) {
  const { refresh } = useChannels(gameId);
  const [bytes, setBytes] = useState<number | undefined>(() => (c.unlocked ? undefined : endedBytes(gameId, c.name)));
  const [busy, setBusy] = useState(false);
  const [shortcutDone, setShortcutDone] = useState(false);
  const [error, setError] = useState<string>();

  // The installed size, for Remove; the launcher can tell it only while the channel is unlocked.
  useEffect(() => {
    if (!c.unlocked || !c.installed) return;
    let live = true;
    core.channelInstallInfo(gameId, c.name).then(
      (i) => live && setBytes(i.installedBytes),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [gameId, c.name, c.unlocked, c.installed]);

  const run = async (action: () => Promise<unknown>, after?: () => void) => {
    setError(undefined);
    setBusy(true);
    try {
      await action();
      after?.();
    } catch (e) {
      setError(channelErrorText(toLudixError(e), c.label));
    } finally {
      setBusy(false);
    }
  };

  const removeText =
    bytes !== undefined && bytes > 0
      ? t("channels.remove", { label: c.label, size: formatBytes(bytes) })
      : t("channels.removeNoSize", { label: c.label });

  return (
    <div className="border-b border-white/8 py-3 last:border-b-0">
      <div className="text-sm">{c.label}</div>
      <div className="mt-2 flex flex-wrap gap-2">
        {c.unlocked && (
          <Button
            variant="secondary"
            size="sm"
            disabled={busy || shortcutDone}
            onClick={() => void run(() => core.createChannelShortcut(gameId, c.name), () => setShortcutDone(true))}
          >
            {shortcutDone && <Check aria-hidden />}
            {t("channels.shortcut")}
          </Button>
        )}
        {c.installed && (
          <Button
            variant="secondary"
            size="sm"
            disabled={busy}
            onClick={() => void run(() => core.removeChannel(gameId, c.name), () => void refresh())}
          >
            {removeText}
          </Button>
        )}
        {c.unlocked && (
          <Button
            variant="secondary"
            size="sm"
            disabled={busy}
            onClick={() => void run(() => core.forgetAccess(gameId, c.name), () => void refresh())}
          >
            {t("channels.leave", { label: c.label })}
          </Button>
        )}
      </div>
      {error && (
        <p role="alert" className="mt-1.5 text-xs text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}
