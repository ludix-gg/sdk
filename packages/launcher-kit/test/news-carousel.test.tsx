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
    // A copy of the last banner comes first, so the first real one is at -100%.
    expect(track.style.transform).toBe("translateX(-100%)");
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(track.style.transform).toBe("translateX(-300%)");
  });

  it("crossfades from the last banner to the first and keeps it reachable", () => {
    render(<NewsCarousel source={ITEMS} />);
    for (let k = 0; k < 3; k++) fireEvent.click(screen.getByRole("button", { name: "Next" }));
    const slides = [...document.querySelectorAll<HTMLElement>("[data-slide]")];
    expect(slides.map((s) => s.hasAttribute("inert"))).toEqual([false, true, true]);
  });

  it("with reduced motion, the slide goes straight to the first banner", () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
    render(<NewsCarousel source={ITEMS} transition="slide" />);
    for (let k = 0; k < 3; k++) fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(document.querySelector<HTMLElement>("[data-track]")!.style.transform).toBe("translateX(-100%)");
    vi.unstubAllGlobals();
  });

  it("slides on from the last banner to the first, then resets without a jump", () => {
    render(<NewsCarousel source={ITEMS} transition="slide" />);
    const track = document.querySelector<HTMLElement>("[data-track]")!;
    for (let k = 0; k < 3; k++) fireEvent.click(screen.getByRole("button", { name: "Next" }));
    // Onto the copy of the first banner after the last, moving the same way.
    expect(track.style.transform).toBe("translateX(-400%)");
    expect(pager()).toHaveTextContent("1 / 3");
    fireEvent.transitionEnd(track);
    expect(track.style.transform).toBe("translateX(-100%)");
    expect(track.style.transitionDuration).toBe("0s");
    // And backwards from the first onto the copy of the last.
    fireEvent.click(screen.getByRole("button", { name: "Previous" }));
    expect(track.style.transform).toBe("translateX(0%)");
    expect(track.style.transitionDuration).toBe("");
    expect(pager()).toHaveTextContent("3 / 3");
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
