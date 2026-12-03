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
  className?: string;
}

/**
 * The game's logo, large: the image with a drop shadow, and the name as a wordmark (display font, uppercase, a
 * gradient from white to the accent). The wordmark truncates on one line.
 */
export function Logo({ src, name, showName = true, layout = "stack", height = 96, className }: LogoProps) {
  const wordmark = showName || !src;
  const size = Math.round(height * (layout === "row" ? 0.5 : 0.42));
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
        <span
          data-wordmark
          style={{ fontSize: size }}
          className="font-display block max-w-full min-w-0 truncate bg-gradient-to-b from-white from-30% to-accent bg-clip-text leading-tight font-extrabold tracking-[0.06em] text-transparent uppercase drop-shadow-[0_3px_0_rgba(0,0,0,0.6)]"
        >
          {name}
        </span>
      )}
    </div>
  );
}
