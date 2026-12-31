import { useCallback, useEffect, useState } from "react";
import { core, toLudixError, type KeptFiles as Kept } from "../core";
import { formatBytes } from "../format";
import { useChannelNotices } from "../hooks/useChannels";
import { t, useLanguage } from "../i18n";
import { channelErrorText } from "../i18n/errors";
import { ConfirmDialog } from "./ConfirmDialog";
import { SettingsRow } from "./SettingsRow";
import { Button } from "./ui/button";

/**
 * Settings → Launcher: "Files kept from Vega Rift (12.4 GB)" with Remove (asks first), for each private game that left the
 * launcher and still has files on this computer. Nothing without one.
 */
export function KeptFiles() {
  useLanguage();
  const [kept, setKept] = useState<Kept[]>([]);
  const [asking, setAsking] = useState<Kept>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ game: string; text: string }>();
  // A game can end, or its files be removed from that notice, while the settings are open.
  const { notices } = useChannelNotices();

  const read = useCallback(
    () =>
      core.keptFiles().then(
        (list) => setKept(Array.isArray(list) ? list : []),
        () => {}, // an older launcher
      ),
    [],
  );
  useEffect(() => void read(), [read, notices]);

  const remove = async (k: Kept) => {
    setAsking(undefined);
    setError(undefined);
    setBusy(true);
    try {
      await core.removeKeptFiles(k.game);
    } catch (e) {
      setError({ game: k.game, text: channelErrorText(toLudixError(e), k.name) });
    }
    await read();
    setBusy(false);
  };

  return (
    <>
      {kept.map((k) => (
        <SettingsRow
          key={k.game}
          label={t("games.keptFiles", { game: k.name, size: formatBytes(k.installedBytes) })}
          error={error?.game === k.game ? error.text : undefined}
        >
          <Button variant="secondary" size="sm" disabled={busy} onClick={() => setAsking(k)}>
            {t("games.remove")}
          </Button>
        </SettingsRow>
      ))}
      {asking && (
        <ConfirmDialog
          message={t("games.confirmRemove", { game: asking.name })}
          confirmLabel={t("games.remove")}
          onCancel={() => setAsking(undefined)}
          onConfirm={() => void remove(asking)}
        />
      )}
    </>
  );
}
