/** One news card. Templates show no news in v1; the public demo uses `mockNews()`. */
export interface NewsItem {
  id: string;
  title: string;
  /** ISO date. */
  date: string;
  /** Image URL; without one the card shows `gradient`. */
  image?: string;
  /** CSS background used when there is no image. */
  gradient?: string;
  url?: string;
}

const DAY = 86_400_000;

/** Three fixed sample items dated relative to now (2, 5 and 9 days ago). */
export function mockNews(now = Date.now()): NewsItem[] {
  const ago = (d: number) => new Date(now - d * DAY).toISOString();
  return [
    { id: "season-3", title: "Season 3 is live", date: ago(2), gradient: "linear-gradient(135deg,#6d4bd1,#c25ac7)" },
    { id: "double-xp", title: "Double XP weekend", date: ago(5), gradient: "linear-gradient(135deg,#2f7dd1,#4bc7b6)" },
    { id: "patch-1-4", title: "Patch notes 1.4", date: ago(9), gradient: "linear-gradient(135deg,#d18a2f,#c7524b)" },
  ];
}
