import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { PlayButton } from "../src/components/PlayButton";
import { ProgressBar } from "../src/components/ProgressBar";
import { ProgressLine } from "../src/components/ProgressLine";
import { LudixError } from "@ludix/sdk";
import { fakeGame } from "./fakes";

describe("PlayButton onInstall", () => {
  it("idle: calls onInstall instead of update", async () => {
    const game = fakeGame({ state: "idle" });
    const onInstall = vi.fn();
    render(<PlayButton game={game} onInstall={onInstall} />);
    await userEvent.click(screen.getByRole("button"));
    expect(onInstall).toHaveBeenCalledOnce();
    expect(game.update).not.toHaveBeenCalled();
  });

  it("error: still updates", async () => {
    const game = fakeGame({ state: "error" });
    const onInstall = vi.fn();
    render(<PlayButton game={game} onInstall={onInstall} />);
    await userEvent.click(screen.getByRole("button"));
    expect(game.update).toHaveBeenCalledOnce();
    expect(onInstall).not.toHaveBeenCalled();
  });

  it("idle with a newer release found (installed game): updates, not onInstall", async () => {
    const game = fakeGame({ state: "idle", available: "2", installed: true });
    const onInstall = vi.fn();
    render(<PlayButton game={game} onInstall={onInstall} />);
    await userEvent.click(screen.getByRole("button", { name: "UPDATE" }));
    expect(game.update).toHaveBeenCalledOnce();
    expect(onInstall).not.toHaveBeenCalled();
  });

  it("idle with a release found but nothing known to be installed: still onInstall", async () => {
    const game = fakeGame({ state: "idle", available: "2" });
    const onInstall = vi.fn();
    render(<PlayButton game={game} onInstall={onInstall} />);
    await userEvent.click(screen.getByRole("button", { name: "UPDATE" }));
    expect(onInstall).toHaveBeenCalledOnce();
    expect(game.update).not.toHaveBeenCalled();
  });

  it("without the prop idle updates", async () => {
    const game = fakeGame({ state: "idle" });
    render(<PlayButton game={game} />);
    await userEvent.click(screen.getByRole("button"));
    expect(game.update).toHaveBeenCalledOnce();
  });
});

describe("PlayButton", () => {
  it("shows UPDATING… disabled while updating", () => {
    render(<PlayButton game={fakeGame({ state: "updating" })} />);
    expect(screen.getByRole("button", { name: "UPDATING…" })).toBeDisabled();
  });

  it("shows PLAY when ready, and plays on click", async () => {
    const game = fakeGame({ state: "ready" });
    render(<PlayButton game={game} />);
    const btn = screen.getByRole("button", { name: "PLAY" });
    expect(btn).toBeEnabled();
    await userEvent.click(btn);
    expect(game.play).toHaveBeenCalledOnce();
  });

  it("while play() runs: STARTING…, or UPDATING… when Play found an update", async () => {
    let finish!: () => void;
    const game = fakeGame({ state: "ready", play: vi.fn(() => new Promise<void>((r) => (finish = r))) });
    const { rerender } = render(<PlayButton game={game} icon />);
    await userEvent.click(screen.getByRole("button", { name: "PLAY" }));
    expect(screen.getByRole("button", { name: "STARTING…" })).toBeDisabled();
    rerender(<PlayButton game={{ ...game, state: "updating" }} icon />);
    const b = screen.getByRole("button", { name: "UPDATING…" });
    expect(b).toBeDisabled();
    expect(b).toHaveAttribute("data-state", "updating");
    expect(b.querySelector("[data-icon]")).toHaveClass("animate-spin");
    rerender(<PlayButton game={{ ...game, state: "ready" }} icon />);
    expect(screen.getByRole("button", { name: "STARTING…" })).toBeDisabled();
    await act(async () => finish());
  });

  it("shows RUNNING disabled while the game runs", () => {
    render(<PlayButton game={fakeGame({ state: "running" })} />);
    expect(screen.getByRole("button", { name: "RUNNING" })).toBeDisabled();
  });

  it("offers a retry after an error", async () => {
    const game = fakeGame({ state: "error" });
    render(<PlayButton game={game} />);
    await userEvent.click(screen.getByRole("button", { name: "RETRY" }));
    expect(game.update).toHaveBeenCalledOnce();
  });

  it("has no icon unless asked", () => {
    render(<PlayButton game={fakeGame({ state: "ready" })} />);
    expect(screen.getByRole("button").querySelector("[data-icon]")).toBeNull();
  });

  it("with icon, keeps the accessible name and spins while busy", () => {
    const { rerender } = render(<PlayButton game={fakeGame({ state: "ready" })} icon />);
    const btn = screen.getByRole("button", { name: "PLAY" });
    const icon = btn.querySelector("[data-icon]")!;
    expect(icon).toHaveAttribute("aria-hidden", "true");
    expect(icon).not.toHaveClass("animate-spin");
    rerender(<PlayButton game={fakeGame({ state: "updating" })} icon />);
    expect(screen.getByRole("button", { name: "UPDATING…" }).querySelector("[data-icon]")).toHaveClass("animate-spin");
  });
});

describe("ProgressBar", () => {
  it("formats bytes, speed and time left", () => {
    const game = fakeGame({
      state: "updating",
      progress: { phase: "downloading", done: 412e6, total: 660e6, bytesPerSec: 8.4e6, etaSec: 30 },
    });
    render(<ProgressBar game={game} />);
    expect(screen.getByText(/412 \/ 660 MB/)).toBeInTheDocument();
    expect(screen.getByText(/8\.4 MB\/s/)).toBeInTheDocument();
    expect(screen.getByText(/30 s left/)).toBeInTheDocument();
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "62");
  });

  it("is hidden when idle", () => {
    const { container } = render(<ProgressBar game={fakeGame({ state: "idle" })} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("ProgressLine", () => {
  const updating = () =>
    fakeGame({
      state: "updating",
      progress: { phase: "downloading", done: 312e6, total: 580e6, bytesPerSec: 24e6, etaSec: 120 },
    });

  it("shows the phase line and a bar while updating", () => {
    const { container } = render(<ProgressLine game={updating()} />);
    expect(container.querySelector("[data-phase]")).toHaveTextContent(/312 \/ 580 MB/);
    expect(container.querySelector("[data-phase]")).toHaveTextContent(/24\.0 MB\/s · 2 min left/);
    const fill = container.querySelector<HTMLElement>("[data-bar] > div")!;
    expect(fill.style.width).toBe("54%");
  });

  it("says up to date when ready, and keeps the bar", () => {
    const { container } = render(<ProgressLine game={fakeGame({ state: "ready" })} />);
    expect(container.querySelector("[data-phase]")).toHaveTextContent("Up to date");
    expect(container.querySelector("[data-bar]")).not.toBeNull();
  });

  it("shows the error as an alert", () => {
    render(<ProgressLine game={fakeGame({ state: "error", error: new LudixError("Network", "dropped") })} />);
    expect(screen.getByRole("alert")).toHaveTextContent("dropped");
  });

  it("keeps a phase line even when idle, so the layout doesn't jump", () => {
    const { container } = render(<ProgressLine game={fakeGame({ state: "idle" })} />);
    expect(container.querySelector("[data-phase]")).not.toBeNull();
  });
});

describe("PlayButton shapes", () => {
  it("is a flat rectangle in the display font by default", () => {
    render(<PlayButton game={fakeGame({ state: "ready" })} />);
    const b = screen.getByRole("button", { name: "PLAY" });
    expect(b).toHaveAttribute("data-shape", "rect");
    expect(b).toHaveClass("font-display", "text-accent-foreground", "rounded-[2px]");
    expect(b).not.toHaveClass("rounded-lg");
  });

  it("can be a hexagon, reading START when ready", async () => {
    const game = fakeGame({ state: "ready" });
    render(<PlayButton game={game} shape="hex" readyLabel="play.start" />);
    const b = screen.getByRole("button", { name: "START" });
    expect(b).toHaveAttribute("data-shape", "hex");
    expect(b).toHaveClass("text-accent-foreground");
    await userEvent.click(b);
    expect(game.play).toHaveBeenCalledOnce();
  });

  it("takes its text colour and font on a hexagon too, inside the ring", () => {
    render(<PlayButton game={fakeGame({ state: "ready" })} shape="hex" style={{ color: "#112233", fontFamily: "Orbitron", width: 190 }} />);
    const b = screen.getByRole("button", { name: "PLAY" });
    expect(b).toHaveStyle({ color: "#112233", fontFamily: "Orbitron" });
    expect(b.style.width).toBe("");
    expect(b.parentElement!.style.width).toBe("190px");
  });

  it("keeps the state labels on a hexagon", () => {
    render(<PlayButton game={fakeGame({ state: "updating" })} shape="hex" readyLabel="play.start" />);
    expect(screen.getByRole("button", { name: "UPDATING…" })).toBeDisabled();
  });

  it("takes its text size from the className on a hexagon, which sizes the ring", () => {
    render(<PlayButton game={fakeGame({ state: "ready" })} shape="hex" className="h-[52px] w-[190px] text-base" />);
    const b = screen.getByRole("button", { name: "PLAY" });
    expect(b).not.toHaveClass("text-xl");
    expect(b.parentElement).toHaveClass("text-base");
  });
});

describe("accent gradient fill", () => {
  it("marks Play and the progress fills as painted by --accent-fill", () => {
    const { container } = render(
      <>
        <PlayButton game={fakeGame({ state: "ready" })} />
        <ProgressLine
          game={fakeGame({ state: "updating", progress: { phase: "downloading", done: 54, total: 100, bytesPerSec: 0 } })}
        />
        <ProgressBar
          game={fakeGame({ state: "updating", progress: { phase: "downloading", done: 50, total: 100, bytesPerSec: 0 } })}
        />
      </>,
    );
    expect(screen.getByRole("button")).toHaveAttribute("data-lk-fill", "play");
    const fills = container.querySelectorAll<HTMLElement>('[data-lk-fill="bar"]');
    expect(fills).toHaveLength(2);
    // The gradient spans the whole bar, not just the filled part.
    expect(fills[0]!.style.backgroundSize).toBe("185.19% 100%");
    expect(fills[1]!.style.backgroundSize).toBe("200% 100%");
  });
});
