import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { PlayButton } from "../src/components/PlayButton";
import { ProgressBar } from "../src/components/ProgressBar";
import { fakeGame } from "./fakes";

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
