import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { PlayButton, PLAY_LABEL_MIN_PX } from "../src/components/PlayButton";
import { setLanguage, setTextOverrides } from "../src/i18n";
import type { GameUiState } from "../src/hooks/useGame";
import { fakeGame } from "./fakes";

// jsdom lays nothing out: the button is given a width and every character of the measured text 20px at the base
// size (16px here, jsdom's computed font size being empty), scaled by the em size set on the label's box.
const BUTTON = 200;
const CHAR = 20;
const savedRect = Element.prototype.getBoundingClientRect;

function scaleOf(el: Element): number {
  const box = el.closest<HTMLElement>("[data-fit]");
  const em = box?.style.fontSize ?? "";
  return em.endsWith("em") ? parseFloat(em) : 1;
}

beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get(this: HTMLElement) {
      return this.matches("button[data-state]") ? BUTTON : 0;
    },
  });
  Element.prototype.getBoundingClientRect = function (this: Element) {
    const width = this.hasAttribute("data-fit-probe") ? (this.textContent ?? "").length * CHAR * scaleOf(this) : 0;
    return { width, height: 0, x: 0, y: 0, top: 0, left: 0, right: width, bottom: 0, toJSON: () => ({}) } as DOMRect;
  };
});

afterEach(() => {
  // The own property shadows jsdom's (on Element.prototype); removing it brings that back.
  delete (HTMLElement.prototype as { clientWidth?: number }).clientWidth;
  Element.prototype.getBoundingClientRect = savedRect;
  act(() => {
    setLanguage("en");
    setTextOverrides({});
  });
});

const box = () => screen.getByRole("button").querySelector<HTMLElement>("[data-fit]")!;
const em = () => box().style.fontSize;

describe("PlayButton label fit", () => {
  it("leaves labels that fit at their size", () => {
    // English: the longest label is "CHECKING…" / "STARTING…", 9 characters, 180px in 200px.
    render(<PlayButton game={fakeGame({ state: "updating" })} />);
    expect(em()).toBe("");
    expect(screen.getByRole("button")).not.toHaveAttribute("title");
  });

  it("shrinks every state to the longest label of the language, so the size doesn't change between states", () => {
    act(() => setLanguage("es"));
    // "ACTUALIZANDO…" is 13 characters: 260px in 200px.
    const { rerender } = render(<PlayButton game={fakeGame({ state: "ready" })} />);
    const ready = em();
    expect(ready).toMatch(/em$/);
    const scale = parseFloat(ready);
    expect(scale).toBeLessThan(200 / 260);
    expect(scale).toBeGreaterThan(0.7);
    for (const state of ["idle", "checking", "updating", "running", "error"] as GameUiState[]) {
      rerender(<PlayButton game={fakeGame({ state })} />);
      expect(em(), state).toBe(ready);
    }
    expect(screen.getByRole("button")).not.toHaveAttribute("title");
  });

  it("fits again when the language changes", () => {
    render(<PlayButton game={fakeGame({ state: "ready" })} />);
    expect(em()).toBe("");
    act(() => setLanguage("pt-BR"));
    expect(em()).toMatch(/em$/);
    act(() => setLanguage("en"));
    expect(em()).toBe("");
  });

  it("counts a custom ready label", () => {
    act(() => setTextOverrides({ en: { "play.start": "START NOW!!!" } }));
    render(<PlayButton game={fakeGame({ state: "idle" })} readyLabel="play.start" />);
    const scale = parseFloat(em());
    expect(scale).toBeLessThan(200 / (12 * CHAR));
    expect(scale).toBeGreaterThan(PLAY_LABEL_MIN_PX / 16);
  });

  it("stops at a readable size, and a custom text still too long ends in … with the whole text as the tooltip", () => {
    act(() => setTextOverrides({ en: { "play.ready": "PLAY THE GAME RIGHT NOW, TODAY" } }));
    render(<PlayButton game={fakeGame({ state: "ready" })} />);
    expect(parseFloat(em())).toBeCloseTo(PLAY_LABEL_MIN_PX / 16, 5);
    const button = screen.getByRole("button", { name: "PLAY THE GAME RIGHT NOW, TODAY" });
    expect(button).toHaveAttribute("title", "PLAY THE GAME RIGHT NOW, TODAY");
    expect(button.querySelector("[data-label]")).toHaveClass("truncate");
  });

  it("fits a hexagon too", () => {
    act(() => setLanguage("es"));
    render(<PlayButton game={fakeGame({ state: "updating" })} shape="hex" readyLabel="play.start" />);
    expect(em()).toMatch(/em$/);
  });

  it("spaces the letters on the box that shrinks, so the spacing shrinks with the text", () => {
    // An em letter spacing computes to px where it is set and inherits as px: on the button it wouldn't scale.
    render(<PlayButton game={fakeGame({ state: "ready" })} />);
    expect(box()).toHaveClass("tracking-[0.14em]");
    expect(screen.getByRole("button").className).not.toMatch(/tracking-/);
  });

  it("does nothing before layout (no width yet)", () => {
    Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 0 });
    act(() => setLanguage("es"));
    render(<PlayButton game={fakeGame({ state: "updating" })} />);
    expect(em()).toBe("");
  });
});
