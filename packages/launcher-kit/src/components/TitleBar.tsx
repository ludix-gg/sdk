import type { CSSProperties, ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Settings, Square, X } from "lucide-react";
import { t } from "../i18n";
import { cn } from "./ui/cn";

export interface TitleBarProps {
  /** Opens the settings modal (the gear); without it there is no gear (e.g. the template has its own). */
  onSettings?: () => void;
  /** Left side, e.g. `<ServerStatus url=… />`. */
  children?: ReactNode;
  /** After `children`, e.g. `<Links variant="text" … />`. */
  links?: ReactNode;
  /** False for a fixed-size window: no maximise button (default true). */
  maximizable?: boolean;
  className?: string;
  style?: CSSProperties;
  /** Nothing in it can be used (something with a title bar of its own is over it). */
  inert?: boolean;
}

const control =
  "inline-flex h-full w-10 cursor-pointer items-center justify-center text-foreground/80 transition-colors outline-none hover:bg-foreground/10 hover:text-foreground focus-visible:bg-foreground/10 [&_svg]:size-4";

/**
 * Title bar of the frameless window: a drag region with `children` on the left, then the gear (when `onSettings` is given),
 * minimise, maximise (unless `maximizable` is false) and close. Dragging and double-click-to-maximise come from Tauri's
 * `data-tauri-drag-region` (which also keeps Windows snap working). The app's capability needs
 * `core:window:allow-start-dragging`, `allow-internal-toggle-maximize`, `allow-minimize`,
 * `allow-toggle-maximize` and `allow-close`.
 */
export function TitleBar({ onSettings, children, links, maximizable = true, className, style, inert }: TitleBarProps) {
  const win = () => getCurrentWindow();
  return (
    <header
      data-tauri-drag-region
      inert={inert}
      style={style}
      className={cn("relative z-40 flex h-9 shrink-0 items-center justify-between bg-background/25 ps-3 select-none", className)}
    >
      <div data-tauri-drag-region className="flex h-full min-w-0 flex-1 items-center overflow-hidden">
        {children}
        {links}
      </div>
      <div data-window-buttons className="flex h-full items-center">
        {onSettings && (
          <button
            type="button"
            aria-label={t("window.settings")}
            title={t("window.settings")}
            onClick={onSettings}
            className={cn(control, "me-1 w-9 rounded-md hover:bg-accent/30")}
          >
            <Settings />
          </button>
        )}
        <button type="button" aria-label={t("window.minimize")} onClick={() => void win().minimize()} className={control}>
          <Minus />
        </button>
        {maximizable && (
          <button
            type="button"
            aria-label={t("window.maximize")}
            onClick={() => void win().toggleMaximize()}
            className={cn(control, "[&_svg]:size-3.5")}
          >
            <Square />
          </button>
        )}
        <button
          type="button"
          aria-label={t("window.close")}
          onClick={() => void win().close()}
          className={cn(control, "hover:bg-red-600 hover:text-white")}
        >
          <X />
        </button>
      </div>
    </header>
  );
}
