import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { Download, Gamepad2, LoaderCircle, Play, RotateCw, type LucideIcon } from "lucide-react";
import type { GameController, GameUiState } from "../hooks/useGame";
import { t, useLanguage, type MessageKey } from "../i18n";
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
  /** The accent's glow under the button (default true). */
  glow?: boolean;
  /** Sizes the button (with `hex`, the ring around it). */
  className?: string;
  style?: CSSProperties;
}

/**
 * The smallest the label shrinks to, in CSS px. A label that doesn't fit the button at its size shrinks, down to this;
 * one still too long there (a long custom text) ends in "…", with the whole text as the tooltip and the button's name.
 */
export const PLAY_LABEL_MIN_PX = 12;

const HEX = "[clip-path:polygon(14%_0,86%_0,100%_50%,86%_100%,14%_100%,0_50%)]";

// What the button's label can be, besides the ready label: one size for all of them, so it doesn't change between states.
const OTHER_LABELS: readonly MessageKey[] = ["play.idle", "play.checking", "play.updating", "play.running", "play.error", "play.launching"];
// The icon's gap (`gap-3`), which doesn't scale with the text.
const GAP_PX = 12;

/**
 * Shrink `box` (the icon and the label) to fit `button` with the longest of `labels`, measured at the button's own
 * size: sets `box`'s font size in em (nothing when they fit), and the button's tooltip when `label` is cut short.
 */
function fitLabel(button: HTMLElement, box: HTMLElement, labels: readonly string[], label: string): void {
  box.style.fontSize = "";
  const cs = getComputedStyle(button);
  const avail = button.clientWidth - (parseFloat(cs.paddingLeft) || 0) - (parseFloat(cs.paddingRight) || 0);
  if (!(avail > 0)) return; // not laid out (yet)
  const base = parseFloat(getComputedStyle(box).fontSize) || 16;
  const icon = box.querySelector("[data-icon]");
  // Its layout width, not its box on screen: a spinning icon's box is up to √2 wider mid-turn.
  const iconW = icon ? parseFloat(getComputedStyle(icon).width) || 0 : 0;
  const gap = icon ? GAP_PX : 0;
  const probe = document.createElement("span");
  probe.setAttribute("data-play-fit-probe", "");
  probe.setAttribute("aria-hidden", "true");
  probe.style.cssText = "position:absolute;visibility:hidden;white-space:nowrap;pointer-events:none";
  box.appendChild(probe);
  const width = (text: string) => {
    probe.textContent = text;
    return probe.getBoundingClientRect().width;
  };
  const widest = Math.max(...labels.map(width));
  const own = width(label);
  probe.remove();
  const min = Math.min(1, PLAY_LABEL_MIN_PX / base);
  // Text and icon scale with the font size (letter spacing is in em too); a hair under, for sub-pixel rounding.
  const need = widest + iconW > 0 ? ((avail - gap) / (widest + iconW)) * 0.99 : 1;
  const scale = Math.max(min, Math.min(1, need));
  if (scale < 1) box.style.fontSize = `${Math.floor(scale * 1000) / 1000}em`;
  if ((own + iconW) * scale + gap > avail) button.title = label;
  else button.removeAttribute("title");
}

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
 * Disabled while busy, and while `disabled`. A label too long for the button shrinks to fit (all states to one size, the
 * longest label's, down to `PLAY_LABEL_MIN_PX`); the button's own size never changes.
 */
export function PlayButton({ game, disabled = false, icon = false, shape = "rect", readyLabel = "play.ready", onInstall, glow = true, className, style }: PlayButtonProps) {
  const [playing, setPlaying] = useState(false);
  const { state } = game;
  // Play updates first when it finds a newer release: that shows as UPDATING…, the rest of Play as STARTING….
  const starting = playing && state !== "updating";
  const busy = playing || state === "checking" || state === "updating" || state === "running";
  const label = starting ? t("play.launching") : state === "ready" ? t(readyLabel) : t(`play.${state}`);
  const Icon = starting ? LoaderCircle : ICONS[state];
  const spinning = Icon === LoaderCircle;
  const language = useLanguage();
  const labels = [t(readyLabel), ...OTHER_LABELS.map((k) => t(k))];
  const labelsKey = labels.join("\n");
  const buttonRef = useRef<HTMLButtonElement>(null);
  const boxRef = useRef<HTMLSpanElement>(null);
  const fitRef = useRef<() => void>(() => {});
  fitRef.current = () => {
    if (buttonRef.current && boxRef.current) fitLabel(buttonRef.current, boxRef.current, labelsKey.split("\n"), label);
  };

  // Before paint, so a long label never shows cut off first; again when the button resizes and when fonts load.
  useLayoutEffect(() => fitRef.current(), [labelsKey, label, icon, shape, language]);
  useLayoutEffect(() => {
    const fit = () => fitRef.current();
    const observer = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(fit);
    if (buttonRef.current) observer?.observe(buttonRef.current);
    const fonts = typeof document !== "undefined" ? document.fonts : undefined;
    fonts?.addEventListener?.("loadingdone", fit);
    return () => {
      observer?.disconnect();
      fonts?.removeEventListener?.("loadingdone", fit);
    };
  }, []);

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
      ref={buttonRef}
      type="button"
      disabled={busy || disabled}
      onClick={onClick}
      data-state={starting ? "launching" : state}
      data-shape={shape}
      data-lk-fill="play"
      style={shape === "rect" ? style : { color: style?.color, fontFamily: style?.fontFamily, letterSpacing: style?.letterSpacing }}
      className={cn(
        "font-display inline-flex w-full cursor-pointer items-center justify-center bg-accent bg-linear-to-b from-white/25 from-0% to-transparent to-50% py-3.5 text-center font-extrabold text-accent-foreground uppercase transition-colors outline-none hover:bg-accent-hover focus-visible:ring-2 focus-visible:ring-foreground/70 disabled:cursor-default disabled:opacity-55 disabled:hover:bg-accent",
        // A hexagon's className sizes the ring around it, text size included; the button inherits it.
        // Room at the ends: a hexagon's angled ends cut into the text's corners.
        shape === "rect" ? cn("rounded-[2px] px-[0.5em] text-xl", glow && "shadow-[0_10px_30px_-6px_var(--accent-glow)]") : cn(HEX, "h-full px-[7%]"),
        shape === "rect" && className,
      )}
    >
      {/* The letter spacing is set here, not on the button: an em spacing inherits as px, and wouldn't shrink with the label. */}
      <span ref={boxRef} data-play-fit className="inline-flex max-w-full min-w-0 items-center justify-center gap-3 tracking-[0.14em]">
        {icon && (
          <Icon
            aria-hidden
            data-icon
            className={cn("size-[1.1em] shrink-0", spinning && "animate-spin", Icon === Play && "fill-current")}
            strokeWidth={2.5}
          />
        )}
        <span data-label className="min-w-0 truncate">
          {label}
        </span>
      </span>
    </button>
  );
  if (shape === "rect") return button;
  return (
    <span
      style={style}
      className={cn(
        "inline-block bg-[color-mix(in_srgb,var(--accent)_65%,white)] p-[3px] text-xl",
        glow && "drop-shadow-[0_8px_22px_var(--accent-glow)]",
        HEX,
        className,
      )}
    >
      {button}
    </span>
  );
}
