import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []), Channel: class {}, isTauri: vi.fn(() => false) }));

import { NewsCarousel } from "../src/components/NewsCarousel";
import { SettingsModal } from "../src/components/SettingsModal";
import { ProgressBar } from "../src/components/ProgressBar";
import { ProgressLine } from "../src/components/ProgressLine";
import { Switch } from "../src/components/ui/switch";
import { setLanguage, t } from "../src/i18n";
import type { NewsItem } from "../src/news/mock";
import { fakeConfig, fakeGame } from "./fakes";

const ITEMS: NewsItem[] = [
  { id: "a", title: "First post", date: "2026-12-01T00:00:00Z" },
  { id: "b", title: "Second post", date: "2026-11-28T00:00:00Z" },
  { id: "c", title: "Third post", date: "2026-11-20T00:00:00Z" },
];

afterEach(() => setLanguage("en"));

describe("right to left (Hebrew)", () => {
  it("the sliding carousel moves the other way: its track runs from the right", () => {
    act(() => setLanguage("he"));
    render(<NewsCarousel source={ITEMS} transition="slide" />);
    const track = document.querySelector<HTMLElement>("[data-track]")!;
    expect(track.style.transform).toBe("translateX(100%)");
    fireEvent.click(screen.getByRole("button", { name: t("nav.next") }));
    expect(track.style.transform).toBe("translateX(200%)");
  });

  it("the carousel's arrows point the other way", () => {
    act(() => setLanguage("he"));
    render(<NewsCarousel source={ITEMS} />);
    for (const name of [t("nav.previous"), t("nav.next")]) {
      expect(screen.getByRole("button", { name }).querySelector("svg")).toHaveClass("rtl:-scale-x-100");
    }
  });

  it("in the settings tabs ArrowLeft goes to the next tab", () => {
    act(() => setLanguage("he"));
    render(<SettingsModal open onOpenChange={() => {}} config={fakeConfig()} game={fakeGame()} />);
    const game = screen.getByRole("tab", { name: t("settings.game") });
    game.focus();
    fireEvent.keyDown(game, { key: "ArrowLeft" });
    expect(screen.getByRole("tab", { name: t("settings.launcher") })).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expect(screen.getByRole("tab", { name: t("settings.game") })).toHaveAttribute("aria-selected", "true");
  });

  it("in English ArrowRight still goes to the next tab", () => {
    render(<SettingsModal open onOpenChange={() => {}} config={fakeConfig()} game={fakeGame()} />);
    const game = screen.getByRole("tab", { name: "Game" });
    game.focus();
    fireEvent.keyDown(game, { key: "ArrowRight" });
    expect(screen.getByRole("tab", { name: "Launcher" })).toHaveAttribute("aria-selected", "true");
  });

  it("progress fills are mirrored, so a gradient starts at the start edge", () => {
    for (const Bar of [ProgressBar, ProgressLine]) {
      const { unmount } = render(<Bar game={fakeGame({ state: "updating", progress: { phase: "downloading", done: 30, total: 100, bytesPerSec: 0 } })} />);
      expect(document.querySelector("[data-lk-fill=bar]")).toHaveClass("rtl:-scale-x-100");
      unmount();
    }
  });

  it("the switch thumb slides toward the start edge", () => {
    render(<Switch aria-label="x" />);
    const thumb = screen.getByRole("switch").firstElementChild!;
    expect(thumb.className).toContain("rtl:data-[state=checked]:-translate-x-4");
  });
});

describe("switching direction", () => {
  it("the sliding carousel jumps to its mirrored place instead of animating across", () => {
    render(<NewsCarousel source={ITEMS} transition="slide" />);
    const track = document.querySelector<HTMLElement>("[data-track]")!;
    fireEvent.click(screen.getByRole("button", { name: t("nav.next") }));
    expect(track.style.transitionDuration).toBe("");
    act(() => setLanguage("he"));
    expect(track.style.transform).toBe("translateX(200%)");
    expect(track.style.transitionDuration).toBe("0s");
  });
});
