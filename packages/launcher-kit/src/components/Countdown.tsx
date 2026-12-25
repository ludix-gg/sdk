import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { t, useLanguage } from "../i18n";
import { cn } from "./ui/cn";

export interface CountdownProps {
  /**
   * When the countdown ends: an ISO 8601 date-time with an offset or `Z` (`2027-01-15T18:00:00Z`). A time without an
   * offset is read as UTC, so every player counts down to the same moment. Empty or unreadable: nothing is shown.
   */
  target: string | undefined;
  /** A heading above the numbers, e.g. "Season 4 starts in". */
  label?: string;
  /** Shown instead of the numbers once the target has passed (default: "It's live!"). */
  endedLabel?: string;
  /** Hide the whole widget once the target has passed, instead of showing `endedLabel`. */
  hideWhenEnded?: boolean;
  /** `tiles` (default): a box per unit with its name under it. `inline`: one line, `3d 04:12:09`. */
  variant?: "tiles" | "inline";
  className?: string;
}

/** The parts of a remaining time. */
export interface Remaining {
  days: number;
  hours: number;
  minutes: number;
  seconds: number;
}

const OFFSET = /(Z|[+-]\d{2}(?::?\d{2})?)$/i;

/** The target as epoch milliseconds, or null. A date-time with no offset is UTC; a bare date is midnight UTC. */
export function parseTarget(target: string | undefined): number | null {
  const s = target?.trim();
  if (!s) return null;
  // Date.parse reads an offset-less date-time as local time; players in other zones would see other numbers.
  // "2027-01-15 18:00" is read like "2027-01-15T18:00"; a bare date is UTC midnight already.
  const t = s.replace(/^(\d{4}-\d{2}-\d{2}) (?=\d)/, "$1T");
  const short = t.match(/^(.*T.*[+-]\d{2})$/); // "+05" → "+05:00"
  const full = short ? `${short[1]}:00` : t;
  const iso = /T/.test(full) && !OFFSET.test(full) ? `${full}Z` : full;
  const ms = Date.parse(iso);
  return Number.isFinite(ms) ? ms : null;
}

/** What is left from `now` to `target` (whole seconds, rounded up so the last second still shows 1); null once due. */
export function remaining(target: number, now: number): Remaining | null {
  const left = Math.ceil((target - now) / 1000);
  if (left <= 0) return null;
  return {
    days: Math.floor(left / 86_400),
    hours: Math.floor((left % 86_400) / 3600),
    minutes: Math.floor((left % 3600) / 60),
    seconds: left % 60,
  };
}

const pad = (n: number) => String(n).padStart(2, "0");

/** A countdown target in previews: three days, four hours and twelve minutes from `now`. */
export function mockCountdownTarget(now = Date.now()): string {
  return new Date(now + ((3 * 24 + 4) * 60 + 12) * 60_000).toISOString();
}

/**
 * A countdown to a moment the customer sets (a launch, a season, an event). Ticks every second; once the target has
 * passed it shows `endedLabel` (or nothing with `hideWhenEnded`). The time is the same moment for every player.
 */
export function Countdown({ target, label, endedLabel, hideWhenEnded = false, variant = "tiles", className }: CountdownProps) {
  useLanguage();
  const at = parseTarget(target);
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (at === null) return;
    setNow(Date.now());
    if (Date.now() >= at) return;
    const id = setInterval(() => {
      const n = Date.now();
      setNow(n);
      if (n >= at) clearInterval(id);
    }, 1000);
    return () => clearInterval(id);
  }, [at]);

  // The tiles' row: the seconds tile shows only when all four fit it (a narrow column, or long unit names, keeps three).
  // The row's width must come from its container (a block, or a stretched flex child), not from the tiles: in a
  // shrink-to-fit parent (w-fit, inline-flex, an items-start column) a hidden tile would never come back.
  const rowRef = useRef<HTMLDivElement>(null);
  const [seconds, setSeconds] = useState(true);
  const check = useRef(() => {});
  check.current = () => {
    const row = rowRef.current;
    if (!row || row.clientWidth === 0) return; // no tiles, or not laid out (hidden, or no layout at all)
    const tiles = [...row.children] as HTMLElement[];
    const gap = parseFloat(getComputedStyle(row).columnGap) || 0;
    const all = tiles.reduce((w, el) => w + el.getBoundingClientRect().width, 0) + gap * (tiles.length - 1);
    setSeconds(all <= row.clientWidth + 0.5);
  };
  // Every render (the unit names change with the language), and on resize with one observer for the widget's life.
  useLayoutEffect(() => check.current());
  const tiled = variant === "tiles" && at !== null;
  useLayoutEffect(() => {
    const row = rowRef.current;
    if (!row || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => check.current());
    ro.observe(row);
    return () => ro.disconnect();
  }, [tiled]);

  if (at === null) return null;
  const left = remaining(at, now);
  if (!left && hideWhenEnded) return null;

  const heading = label?.trim() ? (
    <p className="text-xs font-semibold tracking-[0.12em] uppercase text-foreground/70">
      <bdi>{label}</bdi>
    </p>
  ) : null;

  if (!left) {
    return (
      <div role="timer" className={cn("flex flex-col gap-1", className)}>
        {heading}
        <p className="text-lg font-semibold text-accent">
          <bdi>{endedLabel?.trim() || t("countdown.ended")}</bdi>
        </p>
      </div>
    );
  }

  if (variant === "inline") {
    return (
      <div role="timer" className={cn("flex flex-col gap-1", className)}>
        {heading}
        <p dir="ltr" className="font-mono text-lg font-semibold tabular-nums text-foreground">
          {left.days > 0 && `${left.days}d `}
          {pad(left.hours)}:{pad(left.minutes)}:{pad(left.seconds)}
        </p>
      </div>
    );
  }

  const units: [number, string][] = [
    [left.days, t("countdown.days")],
    [left.hours, t("countdown.hours")],
    [left.minutes, t("countdown.minutes")],
    [left.seconds, t("countdown.seconds")],
  ];
  return (
    <div role="timer" className={cn("flex flex-col gap-2", className)}>
      {heading}
      <div ref={rowRef} className="relative flex gap-2">
        {units.map(([n, name], i) => (
          <div
            key={name}
            data-unit={i === 3 ? "seconds" : undefined}
            // Out of the flow but still measured, so the row knows when it fits again.
            aria-hidden={i === 3 && !seconds ? true : undefined}
            className={cn(
              "flex min-w-12 shrink-0 flex-col items-center rounded-md border border-foreground/10 bg-background/40 px-1.5 py-1.5 backdrop-blur-sm",
              i === 3 && !seconds && "invisible absolute",
            )}
          >
            <span className="text-xl font-semibold tabular-nums text-foreground">{pad(n)}</span>
            <span className="text-[10px] tracking-[0.1em] uppercase text-foreground/60">{name}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
