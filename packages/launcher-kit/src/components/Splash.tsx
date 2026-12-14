import { useEffect, useState } from "react";
import { cn } from "./ui/cn";

/** A `splashDuration` select value → milliseconds: `short` 1 s, `normal` 2 s, `long` 3 s (unknown: `normal`). */
export function splashMs(duration: unknown): number {
  return duration === "short" ? 1000 : duration === "long" ? 3000 : 2000;
}

export interface SplashProps {
  /** The `splashImage` (a bundled file's URL). Empty: no splash at all. */
  image: string | undefined;
  /** The `splashBackground` colour behind the image (default: the theme's background). */
  background?: string;
  /** The shortest time the splash shows, in ms (see `splashMs`). */
  minMs?: number;
  /** False while the launcher is still starting; the splash stays up until this is true and `minMs` has passed. */
  ready?: boolean;
  /** Fade-out time in ms (default 250; 0 with reduced motion). */
  fadeMs?: number;
  className?: string;
}

/**
 * A splash screen over the whole window while the launcher starts: the owner's image centred on their colour, shown for
 * at least `minMs` and until `ready`, then faded out and removed. Without an image it renders nothing.
 */
export function Splash({ image, background, minMs = 2000, ready = true, fadeMs = 250, className }: SplashProps) {
  const [minDone, setMinDone] = useState(false);
  const [gone, setGone] = useState(false);
  const leaving = minDone && ready;
  const reduced = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  const fade = reduced ? 0 : fadeMs;

  useEffect(() => {
    const id = setTimeout(() => setMinDone(true), minMs);
    return () => clearTimeout(id);
  }, [minMs]);

  useEffect(() => {
    if (!leaving) return;
    const id = setTimeout(() => setGone(true), fade);
    return () => clearTimeout(id);
  }, [leaving, fade]);

  if (!image || gone) return null;
  return (
    <div
      data-splash={leaving ? "leaving" : "shown"}
      aria-hidden
      className={cn("fixed inset-0 z-[100] flex items-center justify-center bg-background transition-opacity", className)}
      style={{ ...(background ? { background } : {}), transitionDuration: `${fade}ms`, opacity: leaving ? 0 : 1 }}
    >
      <img src={image} alt="" draggable={false} className="max-h-[60%] max-w-[70%] object-contain select-none" />
    </div>
  );
}
