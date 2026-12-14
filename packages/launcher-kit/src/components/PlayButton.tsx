import { useState } from "react";
import { Download, Gamepad2, LoaderCircle, Play, RotateCw, type LucideIcon } from "lucide-react";
import type { GameController, GameUiState } from "../hooks/useGame";
import { t, type MessageKey } from "../i18n";
import { cn } from "./ui/cn";

export interface PlayButtonProps {
  game: GameController;
  /** Disabled whatever the game state, e.g. while the launcher installs its own update. */
  disabled?: boolean;
  /** Show an icon for the state before the label: play, download, retry, a spinner while busy. */
  icon?: boolean;
  /** `rect` (default): a flat button with square corners. `hex`: angled ends inside an outline ring. */
  shape?: "rect" | "hex";
  /** The label when ready (default `play.ready`, "PLAY"); e.g. `play.start` ("START"). */
  readyLabel?: MessageKey;
  /**
   * Pressed in `idle` (nothing installed yet) instead of `game.update()`: e.g. to confirm a private channel's download
   * size first. `error` and `ready` are unaffected, and so is `idle` with `game.available` set (an installed game with
   * a newer release found: `game.installed` and `game.available` both set), which updates.
   */
  onInstall?: () => void;
  /** Sizes the button (with `hex`, the ring around it). */
  className?: string;
}

const HEX = "[clip-path:polygon(14%_0,86%_0,100%_50%,86%_100%,14%_100%,0_50%)]";

const ICONS: Record<GameUiState, LucideIcon> = {
  idle: Download,
  checking: LoaderCircle,
  updating: LoaderCircle,
  ready: Play,
  running: Gamepad2,
  error: RotateCw,
};

/**
 * The big action button: UPDATE (idle) · CHECKING… · UPDATING… · PLAY · RUNNING · RETRY (after an
 * error, retries the update). PLAY first checks for a newer release: STARTING…, or UPDATING… while it installs one.
 * Disabled while busy, and while `disabled`.
 */
export function PlayButton({ game, disabled = false, icon = false, shape = "rect", readyLabel = "play.ready", onInstall, className }: PlayButtonProps) {
  const [playing, setPlaying] = useState(false);
  const { state } = game;
  // Play updates first when it finds a newer release: that shows as UPDATING…, the rest of Play as STARTING….
  const starting = playing && state !== "updating";
  const busy = playing || state === "checking" || state === "updating" || state === "running";
  const label = starting ? t("play.launching") : state === "ready" ? t(readyLabel) : t(`play.${state}`);
  const Icon = starting ? LoaderCircle : ICONS[state];
  const spinning = Icon === LoaderCircle;

  const onClick = async () => {
    if (disabled) return;
    if (state === "ready") {
      setPlaying(true);
      try {
        await game.play();
      } finally {
        setPlaying(false);
      }
    } else if (state === "idle" && onInstall && !(game.available !== undefined && game.installed)) {
      onInstall();
    } else if (state === "idle" || state === "error") {
      await game.update();
    }
  };

  const button = (
    <button
      type="button"
      disabled={busy || disabled}
      onClick={onClick}
      data-state={starting ? "launching" : state}
      data-shape={shape}
      data-lk-fill="play"
      className={cn(
        "font-display w-full cursor-pointer bg-accent bg-linear-to-b from-white/25 from-0% to-transparent to-50% py-3.5 text-center font-extrabold tracking-[0.14em] text-accent-foreground uppercase transition-colors outline-none hover:bg-accent-hover focus-visible:ring-2 focus-visible:ring-foreground/70 disabled:cursor-default disabled:opacity-55 disabled:hover:bg-accent",
        // A hexagon's className sizes the ring around it, text size included; the button inherits it.
        shape === "rect" ? "rounded-[2px] text-xl shadow-[0_10px_30px_-6px_var(--accent-glow)]" : cn(HEX, "h-full"),
        icon && "inline-flex items-center justify-center gap-3",
        shape === "rect" && className,
      )}
    >
      {icon && (
        <Icon
          aria-hidden
          data-icon
          className={cn("size-[1.1em] shrink-0", spinning && "animate-spin", Icon === Play && "fill-current")}
          strokeWidth={2.5}
        />
      )}
      {label}
    </button>
  );
  if (shape === "rect") return button;
  return (
    <span
      className={cn(
        "inline-block bg-[color-mix(in_srgb,var(--accent)_65%,white)] p-[3px] text-xl drop-shadow-[0_8px_22px_var(--accent-glow)]",
        HEX,
        className,
      )}
    >
      {button}
    </span>
  );
}
