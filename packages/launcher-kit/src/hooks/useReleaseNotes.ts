import type { LudixError } from "@ludix/sdk";
import { core, type ReleaseNoteDto } from "../core";
import { mockReleaseNotes } from "../news/mock";
import { DEFAULT_REFRESH_MS, useContent } from "./useContent";

export interface ReleaseNotesOptions {
  /** The game whose channel's notes to load; default the first game. */
  gameId?: string;
  /** Milliseconds between fetches (default 600 000). */
  refreshMs?: number;
}

export interface ReleaseNotesState {
  /** Newest first; empty while loading and when nothing is published. */
  notes: ReleaseNoteDto[];
  loading: boolean;
  error: LudixError | null;
}

const NO_NOTES: ReleaseNoteDto[] = [];

/**
 * The release notes of a game's channel (`core.releaseNotes()`), refreshed every `refreshMs`; `mockReleaseNotes()`
 * outside Tauri. Nothing published is an empty list without an error.
 */
export function useReleaseNotes({ gameId, refreshMs = DEFAULT_REFRESH_MS }: ReleaseNotesOptions = {}): ReleaseNotesState {
  const { data, loading, error } = useContent(
    () => core.releaseNotes(gameId).then((r) => r.releases),
    () => mockReleaseNotes(),
    NO_NOTES,
    refreshMs,
    gameId,
  );
  return { notes: data, loading, error };
}
