/** One news card: from `useNews()` inside a launcher, `mockNews()` outside one. */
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

/** The gradients cards use when a post has no image; a post's is picked by a hash of its id. */
export const GRADIENTS: readonly string[] = [
  "linear-gradient(135deg,#6d4bd1,#c25ac7)",
  "linear-gradient(135deg,#2f7dd1,#4bc7b6)",
  "linear-gradient(135deg,#d18a2f,#c7524b)",
  "linear-gradient(135deg,#3f9a5a,#b7c74b)",
  "linear-gradient(135deg,#c24b7a,#d1a02f)",
  "linear-gradient(135deg,#4b5fc7,#4bb0c7)",
];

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

/** A sample welcome message (Markdown) for the demo and for previews outside Tauri. */
export function mockWelcome(): string {
  return [
    "## Welcome, adventurer",
    "",
    "Thanks for playing. **Season 3** is live: new maps, new gear and a bigger world.",
    "",
    "- Pick a game, press Play",
    "- Your settings are under the gear icon",
    "",
    "Need help? [Read the guide](https://example.com/guide).",
  ].join("\n");
}
