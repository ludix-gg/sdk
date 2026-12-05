import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []), Channel: class {}, isTauri: vi.fn(() => false) }));

import { Links } from "../src/components/Links";
import { Logo } from "../src/components/Logo";
import { NewsCards, NewsList } from "../src/components/NewsCards";
import { NewsCarousel } from "../src/components/NewsCarousel";
import type { NewsItem } from "../src/news/mock";

const ITEMS: NewsItem[] = [
  { id: "a", title: "עונה 7 יצאה!", date: "2026-12-01T00:00:00Z" },
  { id: "b", title: "Castle siege (EU)", date: "2026-11-28T00:00:00Z" },
];

/** The customer's text is isolated with its own direction, inside an element that keeps the layout's alignment. */
const isolated = (text: string) => {
  const el = screen.getAllByText(text)[0]!;
  expect(el.tagName).toBe("BDI");
};

describe("the customer's own text keeps its own direction", () => {
  it("news titles (cards, list, carousel)", () => {
    for (const ui of [<NewsCards source={ITEMS} />, <NewsCards source={ITEMS} variant="list" />, <NewsList source={ITEMS} />, <NewsCarousel source={ITEMS} />]) {
      const { unmount } = render(ui);
      isolated("עונה 7 יצאה!");
      isolated("Castle siege (EU)");
      unmount();
    }
  });

  it("link labels", () => {
    render(<Links links={[{ label: "אתר", url: "https://example.com" }]} />);
    isolated("אתר");
  });

  it("the wordmark", () => {
    render(<Logo name="אורורה Online" />);
    isolated("אורורה Online");
  });
});
