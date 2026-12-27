import { useEffect, useRef, useState } from "react";
import { useCdn } from "../hooks/useCdn";
import { useWelcome } from "../hooks/useContent";
import { t } from "../i18n";
import { SafeMarkdown } from "../markdown";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

/** localStorage key holding a hash of the last welcome message the player closed (a game's own: with `.<game id>`). */
export const WELCOME_SEEN_KEY = "ludix.welcome.seen";

/** A short, stable fingerprint of the message (FNV-1a, 32 bits). */
function fingerprint(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(36) + ":" + text.length.toString(36);
}

const seenKey = (gameId?: string) => (gameId === undefined ? WELCOME_SEEN_KEY : `${WELCOME_SEEN_KEY}.${gameId}`);

/** Record `markdown` as already read, so `WelcomeNotice` stays shut for it (tests, previews). */
export function markWelcomeSeen(markdown: string, gameId?: string): void {
  try {
    localStorage.setItem(seenKey(gameId), fingerprint(markdown));
  } catch {
    // nothing to remember it in
  }
}

function seen(gameId?: string): string | null {
  try {
    return localStorage.getItem(seenKey(gameId));
  } catch {
    return null;
  }
}

export interface WelcomeNoticeProps {
  /** The Markdown to show; without it the launcher's welcome message is fetched. */
  markdown?: string;
  /** A game's own message instead of the launcher's. Give the notice a `key` with it. */
  gameId?: string;
  /** The dialog's title; default "Welcome". */
  title?: string;
  /** false shows nothing (e.g. a site preview that should not open with a dialog). Default true. */
  enabled?: boolean;
  /** The CDN images must come from; default the baked one (none outside Tauri: no images). */
  cdn?: string;
  /**
   * Called once when the notice is out of the way: closed, or (after the fetched message has loaded) not shown at
   * all because it was seen, is empty or is disabled. Lets a page hold another dialog (`WhatsNew`) until then.
   */
  onDone?: () => void;
  className?: string;
}

/**
 * The welcome message as a dialog, for layouts with no room to show it in the page: it opens when the message is
 * new to this player (a fingerprint of the last one closed is kept in localStorage) and again whenever the
 * message changes. Closing it in any way marks it seen. An empty message shows nothing.
 */
export function WelcomeNotice({ markdown, ...rest }: WelcomeNoticeProps) {
  return markdown === undefined ? <Fetched {...rest} /> : <Notice markdown={markdown} {...rest} />;
}

function Fetched(props: Omit<WelcomeNoticeProps, "markdown">) {
  const { markdown, loading } = useWelcome({ gameId: props.gameId });
  return <Notice markdown={markdown} loading={loading} {...props} />;
}

function Notice({
  markdown,
  loading = false,
  title,
  enabled = true,
  cdn,
  onDone,
  className,
  gameId,
}: WelcomeNoticeProps & { markdown: string; loading?: boolean }) {
  const base = useCdn(cdn);
  const [closed, setClosed] = useState<string | null>(() => seen(gameId));
  const id = fingerprint(markdown);
  const hidden = !enabled || markdown.trim() === "" || closed === id;
  const done = useRef(false);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;
  useEffect(() => {
    if (hidden && !loading && !done.current) {
      done.current = true;
      onDoneRef.current?.();
    }
  }, [hidden, loading]);
  if (hidden) return null;

  const dismiss = () => {
    setClosed(id);
    markWelcomeSeen(markdown, gameId);
  };

  return (
    <Dialog open onOpenChange={(open) => !open && dismiss()}>
      <DialogContent
        closeLabel={t("releaseNotes.close")}
        aria-describedby={undefined}
        className={cn("flex max-h-[min(78vh,520px)] w-[min(76vw,520px)] flex-col", className)}
      >
        <DialogTitle className="px-6 pt-5 pe-12 text-base font-bold">{title ?? t("welcome.title")}</DialogTitle>
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-2">
          <SafeMarkdown markdown={markdown} cdn={base} />
        </div>
        <div className="flex justify-end px-6 pt-2 pb-5">
          <button
            type="button"
            onClick={dismiss}
            className="cursor-pointer rounded-md bg-accent px-4 py-1.5 text-sm font-semibold text-accent-foreground outline-none hover:bg-accent-hover focus-visible:ring-2 focus-visible:ring-foreground/70"
          >
            {t("releaseNotes.gotIt")}
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
