import { useId, useState, type ReactNode } from "react";
import { ChevronDownIcon } from "lucide-react";
import type { ReleaseNoteDto } from "../core";
import { useCdn } from "../hooks/useCdn";
import { useReleaseNotes } from "../hooks/useReleaseNotes";
import { LATIN_DIGITS, languageInfo, ltr, t } from "../i18n";
import { SafeMarkdown } from "../markdown";
import { cn } from "./ui/cn";

export interface ReleaseNotesProps {
  /** The notes to show, newest first; without them the game channel's notes are fetched (`useReleaseNotes`). */
  notes?: ReleaseNoteDto[];
  /** The game whose notes are fetched when `notes` is not given; default the first game. */
  gameId?: string;
  /** The CDN images must come from; default the baked one (none outside Tauri: no images). */
  cdn?: string;
  /** Most entries shown; default all. */
  limit?: number;
  /** Shown while loading and when there are no notes. */
  fallback?: ReactNode;
  className?: string;
}

/** `Dec 3, 2026` in the current language; "" for a bad date. */
export function formatReleaseDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : new Intl.DateTimeFormat(languageInfo().locale, { ...LATIN_DIGITS, dateStyle: "medium" }).format(d);
}

/**
 * Release notes, newest first: the newest entry in full, older ones collapsed under their version (click to
 * expand). Renders `fallback` (or nothing) while loading or when there are none.
 */
export function ReleaseNotes({ notes, gameId, ...rest }: ReleaseNotesProps) {
  return notes === undefined ? <Fetched gameId={gameId} {...rest} /> : <List notes={notes} {...rest} />;
}

function Fetched({ gameId, ...rest }: Omit<ReleaseNotesProps, "notes">) {
  return <List notes={useReleaseNotes({ gameId }).notes} {...rest} />;
}

function List({ notes, cdn, limit, fallback, className }: Omit<ReleaseNotesProps, "gameId"> & { notes: ReleaseNoteDto[] }) {
  const base = useCdn(cdn);
  const shown = limit === undefined ? notes : notes.slice(0, Math.max(0, limit));
  if (shown.length === 0) return <>{fallback ?? null}</>;
  const [newest, ...older] = shown as [ReleaseNoteDto, ...ReleaseNoteDto[]];
  return (
    <section aria-label={t("releaseNotes.title")} className={cn("flex flex-col gap-3", className)}>
      <article>
        <header className="mb-1 flex items-baseline gap-2">
          <h3 className="text-base font-bold">{t("releaseNotes.version", { version: ltr(newest.version) })}</h3>
          <time dateTime={newest.publishedAt} className="text-xs text-foreground/60">
            {formatReleaseDate(newest.publishedAt)}
          </time>
        </header>
        <SafeMarkdown markdown={newest.markdown} cdn={base} />
      </article>
      {older.map((n) => (
        <Collapsible key={n.releaseId} note={n} cdn={base} />
      ))}
    </section>
  );
}

function Collapsible({ note, cdn }: { note: ReleaseNoteDto; cdn: string }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <article className="rounded-lg border border-foreground/10 bg-foreground/5">
      <h3>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={id}
          onClick={() => setOpen((o) => !o)}
          className="flex w-full cursor-pointer items-baseline gap-2 rounded-lg px-3 py-2 text-start outline-none hover:bg-foreground/6 focus-visible:ring-2 focus-visible:ring-accent/60"
        >
          <span className="text-sm font-semibold">{t("releaseNotes.version", { version: ltr(note.version) })}</span>
          <time dateTime={note.publishedAt} className="text-xs text-foreground/60">
            {formatReleaseDate(note.publishedAt)}
          </time>
          <ChevronDownIcon
            aria-hidden
            className={cn("ms-auto size-4 self-center text-foreground/60 transition-transform", open && "rotate-180")}
          />
        </button>
      </h3>
      {open && (
        <div id={id} className="px-3 pb-2">
          <SafeMarkdown markdown={note.markdown} cdn={cdn} />
        </div>
      )}
    </article>
  );
}
