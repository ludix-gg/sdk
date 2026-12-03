import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

import { NewsCarousel } from "../src/components/NewsCarousel";
import { NewsCards, NewsList } from "../src/components/NewsCards";
import type { NewsItem } from "../src/news/mock";

const ITEMS: NewsItem[] = [
  { id: "a", title: "First post", date: "2026-12-01T00:00:00Z", image: "/a.webp" },
  { id: "b", title: "Second post", date: "2026-11-28T00:00:00Z", gradient: "linear-gradient(red,blue)" },
  { id: "c", title: "Third post", date: "2026-11-20T00:00:00Z" },
];

afterEach(() => vi.useRealTimers());

const pager = () => screen.getByText(/\d \/ \d/);

describe("NewsCarousel", () => {
  it("shows the first item and the pager", () => {
    render(<NewsCarousel source={ITEMS} />);
    expect(screen.getByText("First post")).toBeInTheDocument();
    expect(pager()).toHaveTextContent("1 / 3");
    expect(document.querySelector("[data-carousel]")).not.toBeNull();
  });

  it("pages forward and wraps backward", () => {
    render(<NewsCarousel source={ITEMS} />);
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(screen.getByText("Second post")).toBeInTheDocument();
    expect(pager()).toHaveTextContent("2 / 3");
    fireEvent.click(screen.getByRole("button", { name: "Previous" }));
    fireEvent.click(screen.getByRole("button", { name: "Previous" }));
    expect(pager()).toHaveTextContent("3 / 3");
  });

  it("keeps every slide mounted and only the current one reachable", () => {
    render(<NewsCarousel source={ITEMS} />);
    const slides = () => [...document.querySelectorAll<HTMLElement>("[data-slide]")];
    expect(slides()).toHaveLength(3);
    expect(slides().map((s) => s.hasAttribute("inert"))).toEqual([false, true, true]);
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(slides().map((s) => s.hasAttribute("inert"))).toEqual([true, false, true]);
  });

  it("crossfades by default", () => {
    render(<NewsCarousel source={ITEMS} />);
    expect(document.querySelector("[data-carousel]")).toHaveAttribute("data-transition", "fade");
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    const slides = [...document.querySelectorAll<HTMLElement>("[data-slide]")];
    expect(slides.map((s) => s.classList.contains("opacity-100"))).toEqual([false, true, false]);
  });

  it("slides the track when asked to", () => {
    render(<NewsCarousel source={ITEMS} transition="slide" />);
    expect(document.querySelector("[data-carousel]")).toHaveAttribute("data-transition", "slide");
    const track = document.querySelector<HTMLElement>("[data-track]")!;
    expect(track.style.transform).toBe("translateX(0%)");
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(track.style.transform).toBe("translateX(-200%)");
  });

  it("advances on its own, and not while hovered", () => {
    vi.useFakeTimers();
    render(<NewsCarousel source={ITEMS} />);
    act(() => vi.advanceTimersByTime(8000));
    expect(pager()).toHaveTextContent("2 / 3");
    fireEvent.mouseEnter(document.querySelector("[data-carousel]")!);
    act(() => vi.advanceTimersByTime(16000));
    expect(pager()).toHaveTextContent("2 / 3");
    fireEvent.mouseLeave(document.querySelector("[data-carousel]")!);
    act(() => vi.advanceTimersByTime(8000));
    expect(pager()).toHaveTextContent("3 / 3");
  });

  it("renders nothing without news", () => {
    const { container } = render(<NewsCarousel source={[]} />);
    expect(container).toBeEmptyDOMElement();
  });

  it("hides the pager for a single item", () => {
    render(<NewsCarousel source={ITEMS.slice(0, 1)} />);
    expect(screen.queryByRole("button", { name: "Next" })).toBeNull();
  });
});

describe("NewsCards variants", () => {
  it("list: a row per item with a thumbnail", () => {
    const { container } = render(<NewsCards source={ITEMS} variant="list" />);
    expect(container.querySelectorAll("[data-thumb]")).toHaveLength(3);
    expect(container.querySelector("[data-news-cards]")).toHaveAttribute("data-variant", "list");
  });

  it("cards stays the default", () => {
    const { container } = render(<NewsCards source={ITEMS} />);
    expect(container.querySelector("[data-news-cards]")).toHaveAttribute("data-variant", "cards");
  });
});

describe("NewsList", () => {
  it("skips and limits", () => {
    render(<NewsList source={ITEMS} skip={1} max={2} />);
    expect(screen.queryByText("First post")).toBeNull();
    expect(screen.getByText("Second post")).toBeInTheDocument();
    expect(screen.getByText("Third post")).toBeInTheDocument();
  });

  it("renders nothing when everything is skipped", () => {
    const { container } = render(<NewsList source={ITEMS.slice(0, 1)} skip={1} />);
    expect(container).toBeEmptyDOMElement();
  });
});
