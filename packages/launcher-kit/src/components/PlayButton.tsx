import { useState } from "react";
import type { GameController } from "../hooks/useGame";
import { t } from "../i18n";
import { cn } from "./ui/cn";

export interface PlayButtonProps {
  game: GameController;
  /** Disabled whatever the game state, e.g. while the launcher installs its own update. */
  disabled?: boolean;
  className?: string;
}

/**
 * The big action button: UPDATE (idle) · CHECKING… · UPDATING… · PLAY · RUNNING · RETRY (after an
 * error, retries the update). Disabled while busy, and while `disabled`.
 */
export function PlayButton({ game, disabled = false, className }: PlayButtonProps) {
  const [starting, setStarting] = useState(false);
  const { state } = game;
  const busy = starting || state === "checking" || state === "updating" || state === "running";
  const label = starting ? t("play.launching") : t(`play.${state}`);

  const onClick = async () => {
    if (disabled) return;
    if (state === "ready") {
      setStarting(true);
      try {
        await game.play();
      } finally {
        setStarting(false);
      }
    } else if (state === "idle" || state === "error") {
      await game.update();
    }
  };

  return (
    <button
      type="button"
      disabled={busy || disabled}
      onClick={onClick}
      className={cn(
        "w-full cursor-pointer rounded-lg bg-accent py-3.5 text-center text-xl font-extrabold tracking-[0.06em] text-accent-foreground shadow-[0_4px_18px_var(--accent-glow)] transition-colors outline-none hover:bg-accent-hover focus-visible:ring-2 focus-visible:ring-white/70 disabled:cursor-default disabled:opacity-55 disabled:hover:bg-accent",
        className,
      )}
    >
      {label}
    </button>
  );
}
