import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Countdown, mockCountdownTarget, parseTarget, remaining } from "../src/components/Countdown";
import { Discord, discordInvite, isDiscordServerId } from "../src/components/Discord";
import { mockTrailer, Trailer, trailerSource } from "../src/components/Trailer";
import { setLanguage } from "../src/i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

afterEach(() => {
  vi.useRealTimers();
  vi.mocked(invoke).mockReset();
  vi.mocked(isTauri).mockReturnValue(false);
  act(() => setLanguage("en"));
});

const NOW = Date.parse("2027-01-10T12:00:00Z");

describe("Countdown", () => {
  it("reads targets as one moment for every player", () => {
    expect(parseTarget("2027-01-15T18:00:00Z")).toBe(Date.parse("2027-01-15T18:00:00Z"));
    // No offset: UTC, not the player's local time.
    expect(parseTarget("2027-01-15T18:00:00")).toBe(Date.parse("2027-01-15T18:00:00Z"));
    expect(parseTarget("2027-01-15T20:00:00+02:00")).toBe(Date.parse("2027-01-15T18:00:00Z"));
    expect(parseTarget("2027-01-15")).toBe(Date.parse("2027-01-15T00:00:00Z"));
    expect(parseTarget("")).toBeNull();
    expect(parseTarget("next friday")).toBeNull();
    expect(parseTarget(undefined)).toBeNull();
  });

  it("splits what is left and rounds the last second up", () => {
    expect(remaining(NOW + ((2 * 24 + 3) * 3600 + 4 * 60 + 5) * 1000, NOW)).toEqual({ days: 2, hours: 3, minutes: 4, seconds: 5 });
    expect(remaining(NOW + 400, NOW)).toEqual({ days: 0, hours: 0, minutes: 0, seconds: 1 });
    expect(remaining(NOW, NOW)).toBeNull();
    expect(remaining(NOW - 1, NOW)).toBeNull();
  });

  it("ticks every second and shows the ended label at the target", () => {
    vi.useFakeTimers({ now: NOW });
    render(<Countdown target={new Date(NOW + 2000).toISOString()} label="Season 4 starts in" endedLabel="Season 4 is live" />);
    expect(screen.getByText("Season 4 starts in")).toBeInTheDocument();
    expect(screen.getByRole("timer")).toHaveTextContent("02Seconds");
    act(() => vi.advanceTimersByTime(1000));
    expect(screen.getByRole("timer")).toHaveTextContent("01Seconds");
    act(() => vi.advanceTimersByTime(1000));
    expect(screen.getByText("Season 4 is live")).toBeInTheDocument();
  });

  it("hides when ended with hideWhenEnded, and for an unreadable target", () => {
    vi.useFakeTimers({ now: NOW });
    const { container, rerender } = render(<Countdown target="2020-01-01T00:00:00Z" hideWhenEnded />);
    expect(container).toBeEmptyDOMElement();
    rerender(<Countdown target="soon" />);
    expect(container).toBeEmptyDOMElement();
    rerender(<Countdown target="2020-01-01T00:00:00Z" />);
    expect(screen.getByText("It's live!")).toBeInTheDocument();
  });

  it("shows one line in the inline variant, left to right in every language", () => {
    vi.useFakeTimers({ now: NOW });
    act(() => setLanguage("he"));
    render(<Countdown target={mockCountdownTarget(NOW)} variant="inline" />);
    const line = screen.getByText(/3d 04:12:00/);
    expect(line).toHaveAttribute("dir", "ltr");
  });

  it("names the units in the launcher's language", () => {
    vi.useFakeTimers({ now: NOW });
    act(() => setLanguage("es"));
    render(<Countdown target={mockCountdownTarget(NOW)} />);
    expect(screen.getByText("Días")).toBeInTheDocument();
  });

  it("drops the seconds tile only when the four tiles don't fit their row", () => {
    vi.useFakeTimers({ now: NOW });
    // jsdom has no layout or stylesheet: each tile is 60px wide, with no gap, in a row as wide as `room`.
    let room = 0;
    const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.hasAttribute("role") || this.querySelector("[data-unit]") ? room : 0;
    });
    const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(() => ({ width: 60 }) as DOMRect);
    try {
      const seconds = () => screen.getByText("Seconds").parentElement!;
      const { rerender } = render(<Countdown target={mockCountdownTarget(NOW)} />);
      expect(seconds()).not.toHaveClass("invisible"); // no layout at all: all four
      room = 4 * 60;
      rerender(<Countdown target={mockCountdownTarget(NOW)} label="Soon" />);
      expect(seconds()).not.toHaveClass("invisible");
      expect(seconds()).not.toHaveAttribute("aria-hidden");
      room = 4 * 60 - 1;
      rerender(<Countdown target={mockCountdownTarget(NOW)} label="Later" />);
      expect(seconds()).toHaveClass("invisible", "absolute");
      expect(seconds()).toHaveAttribute("aria-hidden", "true");
      expect(screen.getByText("Minutes").parentElement).not.toHaveClass("invisible");
    } finally {
      width.mockRestore();
      rect.mockRestore();
    }
  });
});

describe("Trailer", () => {
  it("reads YouTube, Vimeo and other links", () => {
    const yt = { kind: "youtube", id: "dQw4w9WgXcQ", href: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" };
    expect(trailerSource("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=x&t=3")).toEqual(yt);
    expect(trailerSource("https://youtu.be/dQw4w9WgXcQ?si=abc")).toEqual(yt);
    expect(trailerSource("https://youtube.com/shorts/dQw4w9WgXcQ")).toEqual(yt);
    expect(trailerSource("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ")).toEqual(yt);
    expect(trailerSource("https://m.youtube.com/watch?v=dQw4w9WgXcQ")).toEqual(yt);
    expect(trailerSource("https://vimeo.com/123456")).toEqual({ kind: "vimeo", id: "123456", href: "https://vimeo.com/123456" });
    expect(trailerSource("https://player.vimeo.com/video/123456")?.kind).toBe("vimeo");
    expect(trailerSource("https://cdn.example.com/trailer.mp4")).toEqual({ kind: "video", href: "https://cdn.example.com/trailer.mp4" });
    expect(trailerSource("https://www.youtube.com/watch?v=short")).toEqual({ kind: "video", href: "https://www.youtube.com/watch?v=short" });
    expect(trailerSource("javascript:alert(1)")).toBeNull();
    expect(trailerSource("")).toBeNull();
  });

  it("opens the video in the player's browser and loads nothing remote", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    const { container } = render(<Trailer url="https://youtu.be/dQw4w9WgXcQ" title="Season 4 trailer" />);
    expect(container.querySelector("iframe, video, img")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Season 4 trailer" }));
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|open_url", { url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" });
  });

  it("shows the poster when given, and nothing without a link", () => {
    const { container, rerender } = render(<Trailer url={mockTrailer().url} poster="/assets/poster.webp" />);
    expect(container.querySelector("img")).toHaveAttribute("src", "/assets/poster.webp");
    expect(screen.getByRole("button", { name: "Watch trailer" })).toBeInTheDocument();
    rerender(<Trailer url="" />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("Discord", () => {
  it("row stays the default; stacked puts Join on its own line; auto stacks in a narrow card", () => {
    const join = () => screen.getByRole("button", { name: "Join Discord" });
    const card = () => join().closest("[data-variant]")!;
    const { rerender } = render(<Discord invite="discord.gg/vega" />);
    expect(card()).toHaveAttribute("data-variant", "row");
    expect(join().className).not.toMatch(/basis-full/);
    expect(join().parentElement).not.toHaveClass("flex-wrap");
    rerender(<Discord invite="discord.gg/vega" variant="stacked" />);
    expect(join()).toHaveClass("basis-full");
    expect(join().parentElement).toHaveClass("flex-wrap");
    rerender(<Discord invite="discord.gg/vega" variant="auto" />);
    expect(card()).toHaveClass("@container");
    expect(join()).toHaveClass("@max-[16rem]:basis-full");
    expect(join()).not.toHaveClass("basis-full");
  });

  it("Widgets passes discordVariant on", async () => {
    const { Widgets } = await import("../src/components/Widgets");
    render(<Widgets slot="side" value={[{ kind: "discord", slot: "side", invite: "https://discord.gg/vega" }]} discordVariant="stacked" />);
    expect(screen.getByRole("button", { name: "Join Discord" })).toHaveClass("basis-full");
  });

  it("accepts plain invites only", () => {
    const want = "https://discord.com/invite/aurora-online";
    for (const s of ["aurora-online", "discord.gg/aurora-online", "https://discord.gg/aurora-online/", "https://discord.com/invite/aurora-online", "https://www.discord.com/invite/aurora-online"]) {
      expect(discordInvite(s), s).toBe(want);
    }
    for (const s of ["https://evil.example/aurora", "https://discord.com/channels/1/2", "javascript:alert(1)", "https://u@discord.gg/x", "", undefined]) {
      expect(discordInvite(s), String(s)).toBeNull();
    }
    expect(isDiscordServerId("123456789012345678")).toBe(true);
    expect(isDiscordServerId("123")).toBe(false);
  });

  it("shows the server's name and online count from the core, and joins through the browser", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation(async (cmd: string) =>
      cmd === "plugin:ludix-launcher|discord_widget" ? { name: "Vega Rift", presenceCount: 3120 } : null,
    );
    render(<Discord invite="discord.gg/vega" serverId="123456789012345678" />);
    expect(await screen.findByText("Vega Rift")).toBeInTheDocument();
    expect(screen.getByText("3,120 online")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|discord_widget", { guildId: "123456789012345678" });
    await userEvent.click(screen.getByRole("button", { name: "Join Discord" }));
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|open_url", { url: "https://discord.com/invite/vega" });
  });

  it("falls back to the label and the Join button while the widget is off", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "plugin:ludix-launcher|discord_widget") throw { kind: "NotConfigured", message: "off" };
      return null;
    });
    render(<Discord invite="vega" serverId="123456789012345678" label="Our Discord" />);
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    expect(screen.getByText("Our Discord")).toBeInTheDocument();
    expect(screen.queryByText(/online/)).toBeNull();
    expect(screen.getByRole("button", { name: "Join Discord" })).toBeInTheDocument();
  });

  it("never asks the core without a valid server id, and hides with nothing to show", () => {
    vi.mocked(isTauri).mockReturnValue(true);
    const { container } = render(<Discord serverId="../users/@me" />);
    expect(container).toBeEmptyDOMElement();
    expect(invoke).not.toHaveBeenCalledWith("plugin:ludix-launcher|discord_widget", expect.anything());
  });

  it("shows the mock outside Tauri", () => {
    render(<Discord serverId="123456789012345678" />);
    expect(screen.getByText("Aurora Online Community")).toBeInTheDocument();
    expect(screen.getByText("1,284 online")).toBeInTheDocument();
  });
});

describe("Widgets", () => {
  const value = [
    { kind: "countdown", slot: "side", title: "Season 4 starts in", at: "2099-01-01T00:00:00Z" },
    { kind: "discord", slot: "top", invite: "https://discord.gg/vega" },
    { kind: "trailer", slot: "side", url: "https://youtu.be/dQw4w9WgXcQ", title: "Season 4 trailer" },
    { kind: "mystery", slot: "side" },
    { kind: "trailer", slot: "side" },
    { kind: "playerCount", slot: "side", label: "Players" },
  ];

  it("picks one slot's widgets in list order and skips unknown or incomplete ones", async () => {
    const { widgetsIn } = await import("../src/components/Widgets");
    expect(widgetsIn(value, "side").map((w) => w.kind)).toEqual(["countdown", "trailer", "playerCount"]);
    expect(widgetsIn(value, "top")).toEqual([{ kind: "discord", slot: "top", invite: "https://discord.gg/vega" }]);
    expect(widgetsIn("nope", "side")).toEqual([]);
    expect(widgetsIn(value, "nowhere")).toEqual([]);
  });

  it("renders them, with the status widgets' captions", async () => {
    const { Widgets } = await import("../src/components/Widgets");
    const { container } = render(<Widgets value={value} slot="side" />);
    const kinds = [...container.querySelectorAll("[data-widget]")].map((e) => e.getAttribute("data-widget"));
    expect(kinds).toEqual(["countdown", "trailer", "playerCount"]);
    expect(screen.getByText("Season 4 starts in")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Season 4 trailer" })).toBeInTheDocument();
    // Outside Tauri the status widgets show the mock: 1,284 of 2,000.
    expect(screen.getByText("Players")).toBeInTheDocument();
    expect(screen.getByText("1,284 / 2,000 players")).toBeInTheDocument();
  });

  it("renders nothing for an empty slot, and drops a caption with its hidden widget", async () => {
    const { Widgets } = await import("../src/components/Widgets");
    const empty = render(<Widgets value={value} slot="nowhere" />);
    expect(empty.container).toBeEmptyDOMElement();
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "plugin:ludix-launcher|game_status") throw { kind: "NotConfigured", message: "none" };
      return null;
    });
    render(<Widgets value={[{ kind: "serverStatus", slot: "s", label: "Server" }]} slot="s" />);
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    expect(screen.queryByText("Server")).toBeNull();
  });
});

describe("Widgets look props", () => {
  it("passes the template's per-slot choices to each widget", async () => {
    const { Widgets } = await import("../src/components/Widgets");
    render(<Widgets value={[{ kind: "playerCount", slot: "s" }]} slot="s" showMax={false} />);
    expect(screen.getByText("1,284 players online")).toBeInTheDocument();
  });
});

describe("review fixes", () => {
  it("reads a space-separated time as UTC and a short offset", () => {
    expect(parseTarget("2027-01-15 18:00:00")).toBe(Date.parse("2027-01-15T18:00:00Z"));
    expect(parseTarget("2027-01-15T23:00:00+05")).toBe(Date.parse("2027-01-15T18:00:00Z"));
  });

  it("drops a game's status when the game changes and the new read fails", async () => {
    const { ServerStatus } = await import("../src/components/ServerStatus");
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd !== "plugin:ludix-launcher|game_status") return null;
      if ((args as { gameId?: string } | undefined)?.gameId === "b") throw { kind: "Network", message: "timed out" };
      return { updatedAt: "x", status: "online", players: { online: 1204, updatedAt: "x" } };
    });
    const { rerender, container } = render(<ServerStatus gameId="a" />);
    expect(await screen.findByText("Server online · 1,204 players")).toBeInTheDocument();
    rerender(<ServerStatus gameId="b" />);
    await waitFor(() => expect(container).toBeEmptyDOMElement());
  });
});
