import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { NewsCards } from "../src/components/NewsCards";
import { Links } from "../src/components/Links";
import { ServerStatus } from "../src/components/ServerStatus";
import { accentVars } from "../src/theme";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {} }));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockClear();
});

function stubFetch(impl: () => Promise<unknown>) {
  const fetch = vi.fn(impl);
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

const json = (body: unknown) => async () => ({ ok: true, json: async () => body }) as Response;
const tick = () => new Promise((r) => setTimeout(r, 10));

describe("ServerStatus", () => {
  it("is hidden without a URL", () => {
    const fetch = stubFetch(json({ online: true }));
    const { container } = render(<ServerStatus url="" />);
    expect(container).toBeEmptyDOMElement();
    expect(fetch).not.toHaveBeenCalled();
  });

  it("shows online and the player count", async () => {
    stubFetch(json({ online: true, players: 1204 }));
    render(<ServerStatus url="https://status.example.com" />);
    expect(await screen.findByText("Server online · 1,204 players")).toBeInTheDocument();
  });

  it("shows offline", async () => {
    stubFetch(json({ online: false }));
    render(<ServerStatus url="https://status.example.com" />);
    expect(await screen.findByText("Server offline")).toBeInTheDocument();
  });

  it("shows nothing on a fetch error", async () => {
    const fetch = stubFetch(async () => {
      throw new TypeError("network down");
    });
    const { container } = render(<ServerStatus url="https://status.example.com" />);
    await waitFor(() => expect(fetch).toHaveBeenCalled());
    await tick();
    expect(container).toBeEmptyDOMElement();
  });

  it("shows nothing for a bad shape", async () => {
    const fetch = stubFetch(json({ online: "yes", players: -3 }));
    const { container } = render(<ServerStatus url="https://status.example.com" />);
    await waitFor(() => expect(fetch).toHaveBeenCalled());
    await tick();
    expect(container).toBeEmptyDOMElement();
  });
});

describe("Links", () => {
  const six = [
    { label: "Discord", url: "https://discord.gg/abc" },
    { label: "Website", url: "https://example.com" },
    { label: "YouTube", url: "https://www.youtube.com/@x" },
    { label: "X", url: "https://x.com/x" },
    { label: "Facebook", url: "https://facebook.com/x" },
    { label: "Sixth", url: "https://six.example.com" },
  ];

  it("renders at most 5", () => {
    render(<Links links={six} />);
    expect(screen.getAllByRole("link")).toHaveLength(5);
    expect(screen.queryByText("Sixth")).not.toBeInTheDocument();
  });

  it("gives discord.gg an icon and unknown hosts none", () => {
    render(<Links links={six} />);
    const discord = screen.getByRole("link", { name: "Discord" });
    expect(discord).toHaveAttribute("href", "https://discord.gg/abc");
    expect(discord.querySelector('svg[data-icon="discord"]')).not.toBeNull();
    expect(screen.getByRole("link", { name: "YouTube" }).querySelector('svg[data-icon="youtube"]')).not.toBeNull();
    expect(screen.getByRole("link", { name: "Website" }).querySelector("svg")).toBeNull();
  });

  it("opens a clicked link through the core's open_url", async () => {
    render(<Links links={six} />);
    await userEvent.click(screen.getByRole("link", { name: "Discord" }));
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|open_url", { url: "https://discord.gg/abc" });
  });

  it("opens a news link through the core too", async () => {
    render(<NewsCards source={[{ id: "a", title: "Patch", date: "2026-11-30", url: "https://example.com/news" }]} />);
    await userEvent.click(screen.getByRole("link", { name: /Patch/ }));
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|open_url", { url: "https://example.com/news" });
  });

  it("drops non-http links", () => {
    render(<Links links={[{ label: "Bad", url: "javascript:alert(1)" }]} />);
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
  });
});

describe("accentVars", () => {
  it("derives the accent variable set from #8b5cf6", () => {
    expect(accentVars("#8b5cf6")).toEqual({
      "--accent": "#8b5cf6",
      "--accent-foreground": "#ffffff",
      "--accent-hover": "#9c74f7",
      "--accent-glow": "rgba(139, 92, 246, 0.45)",
    });
  });

  it("uses dark text on a light accent and falls back on a bad hex", () => {
    expect(accentVars("#fde047")["--accent-foreground"]).toBe("#0b0a12");
    expect(accentVars("nope")["--accent"]).toBe("#8b5cf6");
    expect(accentVars(undefined)["--accent"]).toBe("#8b5cf6");
  });
});
