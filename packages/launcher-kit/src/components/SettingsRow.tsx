import type { ReactNode } from "react";

export interface SettingsRowProps {
  label: ReactNode;
  /** Id of the control, so the label names it. */
  htmlFor?: string;
  /** Small text under the label. */
  help?: ReactNode;
  /** Inline error under the row. */
  error?: string;
  children: ReactNode;
}

/** One settings row: label and help on the left, the control on the right, an error below. */
export function SettingsRow({ label, htmlFor, help, error, children }: SettingsRowProps) {
  const helpId = htmlFor ? `${htmlFor}-help` : undefined;
  return (
    <div className="border-b border-foreground/8 py-3 last:border-b-0">
      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          {htmlFor ? (
            <label htmlFor={htmlFor} className="block text-sm">
              {label}
            </label>
          ) : (
            <div className="text-sm">{label}</div>
          )}
          {help && (
            <small id={helpId} className="block truncate text-xs text-muted-foreground">
              {help}
            </small>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-2">{children}</div>
      </div>
      {error && (
        <p role="alert" className="mt-1.5 text-xs text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}
