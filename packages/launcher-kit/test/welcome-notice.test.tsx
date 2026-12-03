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
