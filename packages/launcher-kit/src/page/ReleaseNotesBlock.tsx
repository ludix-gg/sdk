import { useEffect, useState, type CSSProperties } from "react";
import { formatReleaseDate, ReleaseNotes } from "../components/ReleaseNotes";
import { ReleaseNotesDialog } from "../components/ReleaseNotesDialog";
import { Welcome } from "../components/Welcome";
import type { ReleaseNoteDto } from "../core";
import { useCdn } from "../hooks/useCdn";
import { useWelcome } from "../hooks/useContent";
import { useReleaseNotes } from "../hooks/useReleaseNotes";
import { LATIN_DIGITS, languageInfo, ltr, t } from "../i18n";
import { SafeMarkdown } from "../markdown";
import { usePage, type BlockViewProps } from "./context";

/** The chosen game's release notes, scrolling inside the block; nothing (or the welcome message) while there are none. */
export function ReleaseNotesBlock({ s, color }: BlockViewProps) {
  const { game, games } = usePage();
  const { notes, loading } = useReleaseNotes({ gameId: game.id });
  const { markdown } = useWelcome({ gameId: games.length > 1 ? game.id : undefined });
  const instead = s.whenEmpty === "welcome" ? markdown : "";
  if (notes.length === 0 && (loading || instead.trim() === "")) return null;
  const heading = { "--heading": color("headingColor") } as CSSProperties;
  if (s.versions && notes.length > 0) {
    return (
      <div className="h-full" style={heading}>
        <Journal key={game.id} notes={notes} gameId={game.id} count={s.count} />
      </div>
    );
  }
  return (
    <div className="h-full overflow-y-auto [&_:is(h1,h2,h3,[role=heading])]:text-(--heading)" style={heading}>
      <ReleaseNotes notes={notes} limit={s.count} fallback={<Welcome markdown={instead} />} />
    </div>
  );
}

/** `Nov 28` in the player's language; "" for a bad date. */
function shortDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : new Intl.DateTimeFormat(languageInfo().locale, { ...LATIN_DIGITS, month: "short", day: "numeric" }).format(d);
}

/** The newest `count` versions down the start side, and the chosen one beside them. A newer release is chosen when it arrives. */
function Journal({ notes, gameId, count }: { notes: ReleaseNoteDto[]; gameId: string; count: number }) {
  const cdn = useCdn(undefined);
  const newest = notes[0]!.releaseId;
  const [chosen, setChosen] = useState(newest);
  const [all, setAll] = useState(false);
  useEffect(() => setChosen(newest), [newest]);
  const note = notes.find((n) => n.releaseId === chosen) ?? notes[0]!;
  return (
    <section data-journal aria-label={t("releaseNotes.title")} className="flex h-full min-h-0 gap-6">
      <nav aria-label={t("releaseNotes.title")} className="flex min-h-0 w-[120px] shrink-0 flex-col">
        <p className="mb-2 shrink-0 text-[0.72em] font-semibold tracking-[0.2em] opacity-55 uppercase">{t("releaseNotes.title")}</p>
        <ol className="-ms-3 flex min-h-0 flex-col overflow-y-auto ps-3">
          {notes.slice(0, count).map((n) => {
            const on = n === note;
            return (
              <li key={n.releaseId}>
                <button
                  type="button"
                  aria-current={on ? "true" : undefined}
                  onClick={() => setChosen(n.releaseId)}
                  className={
                    "relative flex w-full cursor-pointer flex-col items-start border-s-2 py-2.5 ps-4 text-start outline-none focus-visible:bg-foreground/6 " +
                    (on ? "border-accent" : "border-foreground/15 hover:border-foreground/35")
                  }
                >
                  <span
                    aria-hidden
                    className={"absolute top-[15px] -start-[5px] size-2 rounded-full " + (on ? "bg-accent shadow-[0_0_8px_var(--accent)]" : "bg-[color-mix(in_srgb,currentColor_22%,var(--lk-background))]")}
                  />
                  <span className={"font-display text-sm font-bold " + (on ? "" : "opacity-60")}>{ltr(n.version)}</span>
                  <time dateTime={n.publishedAt} className="mt-0.5 text-[0.75em] opacity-50">
                    {shortDate(n.publishedAt)}
                  </time>
                </button>
              </li>
            );
          })}
        </ol>
        <button
          type="button"
          onClick={() => setAll(true)}
          className="mt-3 shrink-0 cursor-pointer ps-4 text-start text-[0.79em] text-accent outline-none hover:underline focus-visible:underline"
        >
          {t("releaseNotes.showAll")}
        </button>
      </nav>
      <article className="flex min-h-0 min-w-0 flex-1 flex-col">
        <header className="shrink-0">
          <div className="flex items-baseline gap-2.5">
            <h3 className="font-display truncate text-2xl font-bold">{t("releaseNotes.patch", { version: ltr(note.version) })}</h3>
            {note.releaseId === newest && (
              <span className="shrink-0 rounded-[2px] bg-accent px-1.5 py-0.5 text-[0.65em] font-bold tracking-[0.14em] text-accent-foreground uppercase">{t("releaseNotes.new")}</span>
            )}
          </div>
          <time dateTime={note.publishedAt} className="mt-1 block text-xs opacity-55">
            {formatReleaseDate(note.publishedAt)}
          </time>
        </header>
        <div
          key={note.releaseId}
          data-notes
          className="mt-4 min-h-0 flex-1 overflow-y-auto pe-2 leading-normal opacity-90 [&_[role=heading]]:mt-3.5 [&_[role=heading]]:mb-1.5 [&_[role=heading]]:text-[0.77em] [&_[role=heading]]:font-bold [&_[role=heading]]:tracking-[0.18em] [&_[role=heading]]:text-(--heading) [&_[role=heading]]:uppercase [&_[role=heading]:first-child]:mt-0 [&_li]:my-1 [&_li]:text-[1em] [&_p]:text-[1em] [&_ul]:list-disc [&_ul]:ps-4"
        >
          <SafeMarkdown markdown={note.markdown} cdn={cdn} />
        </div>
      </article>
      <ReleaseNotesDialog open={all} onOpenChange={setAll} notes={notes} gameId={gameId} />
    </section>
  );
}
