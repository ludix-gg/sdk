import { LudixError, type ErrorKind } from "@ludix/sdk";
import { getLanguage, t, type MessageKey } from "./index";

/** Errors the kit raised itself, already written in the language of the moment (shown as they are). */
const local = new WeakSet<LudixError>();

/** A kit-raised error whose message is `key` in the current language. */
export function localError(kind: ErrorKind, key: MessageKey): LudixError {
  const e = new LudixError(kind, t(key));
  local.add(e);
  return e;
}

/**
 * What to show for an error: in English (and for the kit's own errors) its message, as before; in another language
 * the error kind's text, with the core's (English) message as `detail`, for a tooltip or support.
 */
export function errorText(e: LudixError): { text: string; detail?: string } {
  if (getLanguage() === "en" || local.has(e)) return { text: e.message };
  return { text: t(`error.kind.${e.kind}`), detail: e.message };
}
