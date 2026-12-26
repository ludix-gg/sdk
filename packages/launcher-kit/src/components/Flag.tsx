import { flagUrl } from "../flags";

/** A round flag, decorative: the language's name is always next to it. Nothing for a flag the page doesn't have. */
export function Flag({ code }: { code: string | null }) {
  const src = code === null ? undefined : flagUrl(code);
  return src ? <img src={src} alt="" aria-hidden="true" draggable={false} className="size-4 shrink-0 rounded-full" /> : null;
}
