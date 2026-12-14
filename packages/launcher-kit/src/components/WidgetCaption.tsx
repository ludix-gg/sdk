import type { ReactNode } from "react";

/** A widget's heading over its content; just the content without one. */
export function withCaption(label: string | undefined, content: ReactNode, className?: string): ReactNode {
  if (!label?.trim()) return content;
  return (
    <div className={className}>
      <p className="mb-1 text-xs font-semibold tracking-[0.12em] uppercase text-foreground/70">
        <bdi>{label}</bdi>
      </p>
      {content}
    </div>
  );
}
