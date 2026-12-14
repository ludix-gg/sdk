import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import type { LudixError } from "@ludix/sdk";
import { core, toLudixError, type NewsDto } from "../core";
import { GRADIENTS, mockNews, mockWelcome, type NewsItem } from "../news/mock";

/** How often the news and welcome are fetched again: 10 minutes. */
export const DEFAULT_REFRESH_MS = 600_000;

export interface ContentOptions {
  /** Milliseconds between fetches (default 600 000). */
  refreshMs?: number;
  /** A game's own content (its project's files) instead of the launcher's. Loads again when it changes. */
  gameId?: string;
}

/** What `useContent` returns. */
export interface ContentState<T> {
  data: T;
  loading: boolean;
  error: LudixError | null;
}

type State<T> = ContentState<T>;

/**
 * Load at mount and every `refreshMs` inside Tauri (`NotConfigured`: empty data, no error; another failure keeps
 * the last data and sets `error`); outside Tauri use the mock. `load` and `mock` may change between renders.
 */
export function useContent<T>(
  load: () => Promise<T>,
  mock: () => T,
  empty: T,
  refreshMs: number,
  /** Loads again at once when it changes (e.g. the game id). */
  key?: string,
): State<T> {
  const [state, setState] = useState<State<T>>(() =>
    isTauri() ? { data: empty, loading: true, error: null } : { data: mock(), loading: false, error: null },
  );
  const fns = useRef({ load, mock, empty });
  fns.current = { load, mock, empty };
  const lastKey = useRef(key);

  useEffect(() => {
    if (!isTauri()) return;
    // Another game or server: drop the old one's data, so a failed first read never shows it under the new key.
    if (lastKey.current !== key) {
      lastKey.current = key;
      setState({ data: fns.current.empty, loading: true, error: null });
    }
    let live = true;
    const run = () => {
      fns.current.load().then(
        (data) => live && setState({ data, loading: false, error: null }),
        (e: unknown) => {
          if (!live) return;
          const err = toLudixError(e);
          setState((s) =>
            err.kind === "NotConfigured"
              ? { data: fns.current.empty, loading: false, error: null }
              : { data: s.data, loading: false, error: err },
          );
        },
      );
    };
    run();
    const id = setInterval(run, refreshMs);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [refreshMs, key]);

  return state;
}

function hash(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) >>> 0;
  return h;
}

/** A post as a card: no image means a gradient picked from the id. */
export function toNewsItems(dto: NewsDto): NewsItem[] {
  return dto.posts.map((p) => ({
    id: p.id,
    title: p.title,
    date: p.date,
    ...(p.url ? { url: p.url } : {}),
    ...(p.image ? { image: p.image } : {}),
    gradient: GRADIENTS[hash(p.id) % GRADIENTS.length],
  }));
}

const NO_NEWS: NewsItem[] = [];

/** The news (`core.news(gameId)`: the launcher's, or a game's) as cards; the mock outside Tauri. */
export function useNews({ refreshMs = DEFAULT_REFRESH_MS, gameId }: ContentOptions = {}) {
  const { data, loading, error } = useContent(
    () => core.news(gameId).then(toNewsItems),
    () => mockNews(),
    NO_NEWS,
    refreshMs,
    gameId,
  );
  return { items: data, loading, error };
}

/** The welcome message's Markdown (`core.welcome(gameId)`: the launcher's, or a game's); the mock outside Tauri. */
export function useWelcome({ refreshMs = DEFAULT_REFRESH_MS, gameId }: ContentOptions = {}) {
  const { data, loading, error } = useContent(
    () => core.welcome(gameId).then((w) => w.markdown),
    () => mockWelcome(),
    "",
    refreshMs,
    gameId,
  );
  return { markdown: data, loading, error };
}
