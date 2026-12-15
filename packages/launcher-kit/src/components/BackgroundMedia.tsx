import { useEffect, useState } from "react";
import { cn } from "./ui/cn";

export interface BackgroundMediaProps {
  /** A `media` option's value as the template resolves it (a bundled file's URL). Empty: nothing is shown. */
  src: string | undefined;
  /**
   * `video` or `image`; by default a `data:video/…` URL or a `.mp4` / `.webm` file name is a video. A `blob:` URL
   * says neither: pass `kind` for one (the console preview hands media over as blob: or data: URLs).
   */
  kind?: "image" | "video";
  /** A picture to show before a video plays, and instead of it with reduced motion. */
  poster?: string;
  /** How the media fills its box (default `cover`). */
  fit?: "cover" | "contain";
  className?: string;
}

const REDUCED = "(prefers-reduced-motion: reduce)";

/** `video` for a `data:video/…` URL or an `.mp4` / `.webm` file name (query and fragment ignored), else `image`. */
export function mediaKind(src: string): "image" | "video" {
  if (/^data:/i.test(src)) return /^data:video\//i.test(src) ? "video" : "image";
  return /\.(mp4|webm)$/i.test(src.split(/[?#]/)[0] ?? "") ? "video" : "image";
}

function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() => typeof matchMedia === "function" && matchMedia(REDUCED).matches);
  useEffect(() => {
    if (typeof matchMedia !== "function") return;
    const mq = matchMedia(REDUCED);
    const on = () => setReduced(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  return reduced;
}

/**
 * A background picture or looping video filling its box (place it `absolute inset-0` behind the content). A video plays
 * muted, looped and inline, with no controls; when the computer asks for reduced motion it shows a still (the poster, or
 * the video's first frame) instead.
 */
export function BackgroundMedia({ src, kind, poster, fit = "cover", className }: BackgroundMediaProps) {
  const reduced = useReducedMotion();
  if (!src) return null;
  const k = kind ?? mediaKind(src);
  const cls = cn("pointer-events-none size-full select-none", fit === "cover" ? "object-cover" : "object-contain", className);
  if (k === "image") return <img src={src} alt="" aria-hidden draggable={false} className={cls} />;
  if (reduced && poster) return <img src={poster} alt="" aria-hidden draggable={false} className={cls} />;
  return (
    <video
      key={`${src}|${reduced}`}
      src={src}
      poster={poster}
      aria-hidden
      muted
      playsInline
      disablePictureInPicture
      loop={!reduced}
      autoPlay={!reduced}
      preload={reduced ? "metadata" : "auto"}
      className={cls}
    />
  );
}
