import { useEffect, useState } from "react";
import { games } from "@ludix/sdk";
import { open } from "@tauri-apps/plugin-dialog";
import { core, gameDisplayName, launchOptionsFor, toLudixError, type PublicConfig } from "../core";
import type { GameController } from "../hooks/useGame";
import { usePrefs } from "../hooks/usePrefs";
import { t } from "../i18n";
import { errorText } from "../i18n/errors";
import { ChannelAccessSection } from "./ChannelAccessSection";
import { LeaveGame } from "./LeaveGame";
import { LaunchOptionField } from "./LaunchOptionField";
import { SettingsRow } from "./SettingsRow";
import { Button } from "./ui/button";

export interface SettingsGameProps {
  config: PublicConfig;
  game: GameController;
}

/**
 * Settings → Game: install folder (Change picks a folder, re-points the game and syncs there),
 * check & repair, the private channels this computer unlocked (`ChannelAccessSection`, only when there are any),
 * "Leave Vega Rift" for a private game, and the customer's launch options (first game only, as the core applies them).
 * Change uses `@tauri-apps/plugin-dialog` (registered by the core; grant `dialog:allow-open`).
 */
export function SettingsGame({ config, game }: SettingsGameProps) {
  const prefs = usePrefs();
  const [installDir, setInstallDir] = useState<string>();
  const [dirError, setDirError] = useState<string>();
  const busy = game.state === "checking" || game.state === "updating" || game.state === "running";

  useEffect(() => {
    let live = true;
    games().then(
      (list) => {
        if (live) setInstallDir(list.find((g) => g.id === game.id)?.installDir);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [game.id]);

  const change = async () => {
    setDirError(undefined);
    try {
      const picked = await open({ directory: true, title: t("game.chooseFolder"), defaultPath: installDir });
      if (typeof picked !== "string") return;
      const info = await core.setInstallDir(game.id, picked);
      setInstallDir(info.installDir);
      void game.update();
    } catch (e) {
      setDirError(errorText(toLudixError(e)).text);
    }
  };

  const options = launchOptionsFor(config, game.id);
  const name = gameDisplayName(config, game.id);
  const isPrivate = config.games.find((g) => g.id === game.id)?.private === true;

  return (
    <div>
      <SettingsRow label={t("game.installDir")} help={installDir ?? t("game.installDirUnknown")} error={dirError}>
        <Button variant="secondary" size="sm" disabled={busy} onClick={() => void change()}>
          {t("game.change")}
        </Button>
      </SettingsRow>
      <SettingsRow label={t("game.repair")} help={t("game.repairHelp")}>
        <Button variant="secondary" size="sm" disabled={busy} onClick={() => void game.repair()}>
          {t("game.verify")}
        </Button>
      </SettingsRow>
      <ChannelAccessSection gameId={game.id} gameName={name} canLeave={!isPrivate} />
      {prefs.loadError && (
        <p role="alert" className="py-2 text-xs text-destructive">
          {t("prefs.loadFailed", { message: errorText(prefs.loadError).text })}
        </p>
      )}
      {options.map((o) => (
        <LaunchOptionField key={o.id} gameId={game.id} option={o} prefs={prefs} />
      ))}
      {isPrivate && <LeaveGame gameId={game.id} gameName={name ?? game.id} disabled={busy} />}
    </div>
  );
}
