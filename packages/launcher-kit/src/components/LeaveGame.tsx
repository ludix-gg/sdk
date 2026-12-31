import { useState } from "react";
import { core, toLudixError } from "../core";
import { t, useLanguage } from "../i18n";
import { channelErrorText } from "../i18n/errors";
import { ConfirmDialog } from "./ConfirmDialog";
import { Button } from "./ui/button";

export interface LeaveGameProps {
  gameId: string;
  gameName: string;
  disabled?: boolean;
}

/** "Leave Vega Rift", for a private game: asks first, then the game leaves the launcher. Its files stay (`KeptFiles`). */
export function LeaveGame({ gameId, gameName, disabled }: LeaveGameProps) {
  useLanguage();
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  const leave = async () => {
    setAsking(false);
    setError(undefined);
    setBusy(true);
    try {
      await core.leaveGame(gameId);
    } catch (e) {
      setError(channelErrorText(toLudixError(e), gameName));
    } finally {
      setBusy(false);
    }
  };

  const text = t("channels.leave", { label: gameName });
  return (
    <div className="border-b border-foreground/8 py-3 last:border-b-0">
      <Button variant="secondary" size="sm" disabled={disabled || busy} onClick={() => setAsking(true)}>
        {text}
      </Button>
      {asking && (
        <ConfirmDialog
          message={t("channels.confirmLeave", { label: gameName })}
          confirmLabel={text}
          onCancel={() => setAsking(false)}
          onConfirm={() => void leave()}
        />
      )}
      {error && (
        <p role="alert" className="mt-1.5 text-xs text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}
