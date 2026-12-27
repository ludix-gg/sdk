import { titleStyle } from "../fonts";
import { cn } from "./ui/cn";

export interface LogoProps {
  /** The game's logo image; without one the name is always shown. */
  src?: string;
  /** The server name, shown as a wordmark in the display font. */
  name: string;
  /** Show the wordmark next to the image (default true). Off when the logo already contains the name. */
  showName?: boolean;
  /** The wordmark under the image (`stack`, default) or beside it (`row`). */
  layout?: "stack" | "row";
  /** Image height in px (default 96); the wordmark scales with it. */
  height?: number;
  /** The display font (a `font` option's id): a name with letters it lacks is all in the Windows font. */
  titleFont?: string;
  /** The wordmark is as wide as its letters (at most its parent) instead of filling the parent (default false). */
  hug?: boolean;
  className?: string;
}

/**
 * The game's logo, large: the image with a drop shadow, and the name as a wordmark (display font, uppercase, a
 * gradient from white to the accent). The wordmark shrinks to fit its width; it truncates on one line as a
 * last resort.
 */
export function Logo({ src, name, showName = true, layout = "stack", height = 96, titleFont, hug = false, className }: LogoProps) {
  const wordmark = showName || !src;
  const size = Math.round(height * (layout === "row" ? 0.5 : 0.42));
  // An uppercase display-font letter with the tracking is about 0.82em wide, so a long name shrinks to fit the
  // wordmark's box (a container query) instead of being cut. Only that box is a container: stacked it stretches
  // to the Logo's width, in a row it takes the room beside the image, and the Logo itself still sizes normally.
  const letters = Math.max(1, [...name].length) * 0.82;
  const fit = `min(${size}px, calc(100cqi / ${letters.toFixed(2)}))`;
  return (
    <div
      data-layout={layout}
      className={cn(
        "flex min-w-0",
        layout === "row" ? "flex-row items-center gap-4" : "flex-col items-center gap-2 text-center",
        className,
      )}
    >
      {src && (
        <img
          data-logo
          src={src}
          alt=""
          draggable={false}
          style={{ height }}
          className="max-w-full shrink-0 object-contain drop-shadow-[0_6px_18px_rgba(0,0,0,0.8)]"
        />
      )}
      {wordmark && (
        <div
          className={hug ? "max-w-full min-w-0" : layout === "row" ? "min-w-0 flex-1" : "self-stretch"}
          style={{ containerType: "inline-size", ...(hug ? { width: Math.ceil(letters * size) } : {}) }}
        >
          <span
            data-wordmark
            style={{ fontSize: fit, ...(titleFont === undefined ? {} : titleStyle(titleFont, name)) }}
            className="font-display block max-w-full min-w-0 truncate bg-gradient-to-b from-foreground from-30% to-accent bg-clip-text leading-tight font-extrabold tracking-[0.06em] text-transparent uppercase drop-shadow-[0_3px_0_rgba(0,0,0,0.6)] in-data-[theme=light]:drop-shadow-none"
          >
            <bdi>{name}</bdi>
          </span>
        </div>
      )}
    </div>
  );
}
