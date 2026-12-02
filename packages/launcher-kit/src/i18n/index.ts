import { en, type MessageKey } from "./en";

export type { MessageKey };

/** English only in v1; the language preference is stored but every string comes from `en`. */
const messages: Record<MessageKey, string> = en;

/** The UI string for `key`, with each `{name}` replaced by `vars[name]`. */
export function t(key: MessageKey, vars?: Record<string, string | number>): string {
  const msg = messages[key];
  if (!vars) return msg;
  return msg.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

/** Languages the kit has strings for, as `{id, label}` for a language picker. */
export const LANGUAGES = [{ id: "en", label: "English" }] as const;
