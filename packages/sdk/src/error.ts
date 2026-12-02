import { ERROR_KINDS, type ErrorKind } from "./types.js";

/** Every rejection from the SDK is a `LudixError`. Switch on `kind`. */
export class LudixError extends Error {
  /** The error kind; `"Invalid"` when Rust sent a kind this SDK version does not know. */
  readonly kind: ErrorKind;
  /** The kind string exactly as received from Rust (equal to `kind` for known kinds). */
  readonly rawKind: string;

  constructor(kind: ErrorKind, message: string, options?: { cause?: unknown; rawKind?: string }) {
    super(message, options);
    this.name = "LudixError";
    this.kind = kind;
    this.rawKind = options?.rawKind ?? kind;
  }
}

/** Convert whatever `invoke` rejected with into a `LudixError`, keeping the original as `cause`. */
export function toLudixError(raw: unknown): LudixError {
  if (raw instanceof LudixError) return raw;
  if (typeof raw === "object" && raw !== null) {
    const { kind, message } = raw as { kind?: unknown; message?: unknown };
    const known = typeof kind === "string" && (ERROR_KINDS as readonly string[]).includes(kind);
    if (typeof message === "string" && (known || kind === undefined)) {
      return new LudixError(known ? (kind as ErrorKind) : "Invalid", message, { cause: raw });
    }
    if (typeof message === "string") {
      const rawKind = typeof kind === "string" ? kind : undefined;
      return new LudixError("Invalid", message, { cause: raw, rawKind });
    }
    if (raw instanceof Error) return new LudixError("Invalid", raw.message, { cause: raw });
  }
  return new LudixError("Invalid", typeof raw === "string" ? raw : String(raw), { cause: raw });
}
