import type { ComponentProps } from "react";
import { Dialog as Primitive } from "radix-ui";
import { XIcon } from "lucide-react";
import { cn } from "./cn";

export const Dialog = Primitive.Root;
export const DialogTitle = Primitive.Title;
export const DialogDescription = Primitive.Description;

/**
 * Centred over a dimmed, blurred backdrop. Esc, a click outside and ✕ close it. With `closable={false}` there is no
 * ✕, and the root's `onOpenChange` decides what Esc and a click outside do.
 */
export function DialogContent({
  className,
  children,
  closeLabel,
  closable = true,
  ...props
}: ComponentProps<typeof Primitive.Content> & { closeLabel: string; closable?: boolean }) {
  return (
    <Primitive.Portal>
      <Primitive.Overlay data-testid="dialog-backdrop" className="fixed inset-0 z-50 bg-[rgba(5,4,12,0.62)] backdrop-blur-[2px]" />
      <Primitive.Content
        className={cn(
          // logical-css-ok: left-1/2 with -translate-x-1/2 centres it in either direction
          "fixed top-1/2 left-1/2 z-50 -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-xl border border-foreground/12 bg-panel text-foreground shadow-[0_20px_60px_rgba(0,0,0,0.6)] outline-none",
          className,
        )}
        {...props}
      >
        {children}
        {closable && (
          <Primitive.Close
            aria-label={closeLabel}
            className="absolute top-3 end-3 cursor-pointer rounded-md p-1 text-foreground/60 transition-colors outline-none hover:bg-foreground/10 hover:text-foreground focus-visible:ring-2 focus-visible:ring-accent/60 [&_svg]:size-4"
          >
            <XIcon />
          </Primitive.Close>
        )}
      </Primitive.Content>
    </Primitive.Portal>
  );
}
