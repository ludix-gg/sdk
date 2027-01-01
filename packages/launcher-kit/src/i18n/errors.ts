import { LudixError, type ErrorKind, type NoBuild } from "@ludix/sdk";
import { getLanguage, t, type MessageKey } from "./index";

/** Errors the kit raised itself, already written in the language of the moment (shown as they are). */
const local = new WeakSet<LudixError>();

/** A kit-raised error whose message is `key` in the current language. */
export function localError(kind: ErrorKind, key: MessageKey, vars?: Record<string, string>): LudixError {
  const e = new LudixError(kind, t(key, vars));
  local.add(e);
  return e;
}

const SYSTEM_NAMES = { windows: "Windows", macos: "Mac", linux: "Linux" } as const;

/** Errors that are whole sentences about the game, not a failed update. */
const statements = new WeakSet<LudixError>();

/** The game has no build for this computer. */
export function noBuildError({ reason, system }: NoBuild): LudixError {
  const e =
    reason === "needsRosetta"
      ? localError("Invalid", "error.needsRosetta")
      : reason === "notOffered" && system
        ? localError("Invalid", "error.noBuild", { system: SYSTEM_NAMES[system] })
        : localError("Invalid", "error.otherProcessor");
  statements.add(e);
  return e;
}

/** What a game's progress line shows for its error: "Update failed: …", or only the sentence when nothing failed. */
export function gameErrorText(e: LudixError): string {
  const { text } = errorText(e);
  return statements.has(e) || e.kind === "Unavailable" ? text : `${t("error.title")}: ${text}`;
}

/**
 * What to show for an error: in English (and for the kit's own errors) its message, as before; in another language
 * the error kind's text, with the core's (English) message as `detail`, for a tooltip or support.
 */
export function errorText(e: LudixError): { text: string; detail?: string } {
  if (getLanguage() === "en" || local.has(e)) return { text: e.message };
  return { text: t(`error.kind.${e.kind}`), detail: e.message };
}

/**
 * What to show for a failed channel command (select, shortcut, folder, remove, leave) in every language: `Busy` and
 * `GameRunning` as their kind's text (never the launcher's detail); an ended access as "Your Beta access has ended."
 * with the channel's label when it is known; anything else as {@link errorText}.
 */
export function channelErrorText(e: LudixError, label?: string): string {
  if (e.kind === "Busy" || e.kind === "GameRunning") return t(`error.kind.${e.kind}`);
  if (e.kind === "AccessEnded" && label) return t("channels.accessEnded", { label });
  return errorText(e).text;
}
