import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { markWelcomeSeen, WelcomeNotice, WELCOME_SEEN_KEY } from "../src/components/WelcomeNotice";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

afterEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(isTauri).mockReturnValue(false);
  localStorage.clear();
});

describe("WelcomeNotice", () => {
  it("shows a new welcome message and remembers it on Got it", async () => {
    const { unmount } = render(<WelcomeNotice markdown={"## Hello\n\nSeason 3 is live."} />);
    expect(await screen.findByRole("dialog", { name: "Welcome" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Hello" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Got it" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(localStorage.getItem(WELCOME_SEEN_KEY)).toBeTruthy();
    unmount();
    render(<WelcomeNotice markdown={"## Hello\n\nSeason 3 is live."} />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows again when the message changes", async () => {
    const first = render(<WelcomeNotice markdown="first" />);
    await screen.findByRole("dialog");
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    first.unmount();
    render(<WelcomeNotice markdown="first" />).unmount();
    expect(screen.queryByRole("dialog")).toBeNull();
    render(<WelcomeNotice markdown="second" />);
    expect(await screen.findByRole("dialog", { name: "Welcome" })).toBeInTheDocument();
  });

  it("each game's message is remembered on its own", async () => {
    for (const id of ["a", "b"]) {
      const shown = render(<WelcomeNotice gameId={id} markdown={`Welcome to ${id}`} />);
      await screen.findByRole("dialog");
      await userEvent.keyboard("{Escape}");
      shown.unmount();
    }
    render(<WelcomeNotice gameId="a" markdown="Welcome to a" />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("takes a title, and shows nothing for an empty message or when disabled", async () => {
    const { unmount } = render(<WelcomeNotice markdown="hi" title="Aurora Online" />);
    expect(await screen.findByRole("dialog", { name: "Aurora Online" })).toBeInTheDocument();
    unmount();
    render(<WelcomeNotice markdown="   " />);
    expect(screen.queryByRole("dialog")).toBeNull();
    render(<WelcomeNotice markdown="other" enabled={false} />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("fetches the launcher's welcome message without markdown", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation(async (cmd: string) =>
      cmd.endsWith("|welcome") ? { markdown: "From the CDN" } : cmd.endsWith("|config") ? { cdn: "" } : null,
    );
    render(<WelcomeNotice />);
    expect(await screen.findByText("From the CDN")).toBeInTheDocument();
  });
});

describe("WelcomeNotice onDone", () => {
  it("is called once the notice is closed", async () => {
    const done = vi.fn();
    render(<WelcomeNotice markdown="hi" onDone={done} />);
    await screen.findByRole("dialog");
    expect(done).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Got it" }));
    expect(done).toHaveBeenCalledTimes(1);
  });

  it("is called at once when there is nothing to show", () => {
    const seen = vi.fn();
    markWelcomeSeen("hello");
    render(<WelcomeNotice markdown="hello" onDone={seen} />);
    expect(seen).toHaveBeenCalledTimes(1);
    const off = vi.fn();
    render(<WelcomeNotice markdown="other" enabled={false} onDone={off} />);
    expect(off).toHaveBeenCalledTimes(1);
    const empty = vi.fn();
    render(<WelcomeNotice markdown=" " onDone={empty} />);
    expect(empty).toHaveBeenCalledTimes(1);
  });

  it("waits for the fetched message before deciding", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    let resolve: (v: unknown) => void = () => {};
    vi.mocked(invoke).mockImplementation((cmd: string) =>
      cmd.endsWith("|welcome") ? new Promise((r) => (resolve = r)) : Promise.resolve(cmd.endsWith("|config") ? { cdn: "" } : null),
    );
    const done = vi.fn();
    render(<WelcomeNotice onDone={done} />);
    await new Promise((r) => setTimeout(r, 0));
    expect(done).not.toHaveBeenCalled();
    resolve({ markdown: "From the CDN" });
    expect(await screen.findByText("From the CDN")).toBeInTheDocument();
    expect(done).not.toHaveBeenCalled();
  });
});

describe("markWelcomeSeen", () => {
  it("keeps that message shut, but not another", async () => {
    markWelcomeSeen("hello");
    const { unmount } = render(<WelcomeNotice markdown="hello" />);
    expect(screen.queryByRole("dialog")).toBeNull();
    unmount();
    render(<WelcomeNotice markdown="other" />);
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });
});
