import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { GameStatusDto } from "../src/core";
import { PlayerCount, playerCountLabel } from "../src/components/PlayerCount";
import { ServerStatus } from "../src/components/ServerStatus";
import { setLanguage } from "../src/i18n";
import { installBrowserMock, uninstallBrowserMock, updateBrowserMock } from "../src/mock/browser";
import { mockGameStatus } from "../src/news/mock";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

afterEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(isTauri).mockReturnValue(false);
  act(() => setLanguage("en"));
});

const AT = "2027-01-10T12:00:00Z";
const online = (players?: GameStatusDto["players"], message?: string): GameStatusDto => ({
  updatedAt: AT,
  status: "online",
  ...(players ? { players } : {}),
  ...(message ? { message } : {}),
});

/** The core answers `game_status` with `body` (or throws it when it is an error object). */
function serve(body: GameStatusDto | { kind: string; message: string }) {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    if (cmd !== "plugin:ludix-launcher|game_status") return null;
    if ("kind" in body) throw body;
    return body;
  });
}

describe("ServerStatus (published status.json)", () => {
  it("reads the launcher's status from the core, with the player count while online", async () => {
    serve(online({ online: 1204, max: 2000, updatedAt: AT }));
    render(<ServerStatus />);
    expect(await screen.findByText("Server online · 1,204 players")).toBeInTheDocument();
    const call = vi.mocked(invoke).mock.calls.find(([c]) => c === "plugin:ludix-launcher|game_status");
    expect(call?.[1]).toBeUndefined();
  });

  it("reads a game's own status with gameId", async () => {
    serve(online());
    render(<ServerStatus gameId="vega-rift" />);
    expect(await screen.findByText("Server online")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|game_status", { gameId: "vega-rift" });
  });

  it("shows maintenance with the owner's message as its tooltip, or inline", async () => {
    serve({ updatedAt: AT, status: "maintenance", message: "Back at 18:00 UTC", players: { online: 5, updatedAt: AT } });
    const { container, rerender } = render(<ServerStatus />);
    expect(await screen.findByText("Maintenance")).toBeInTheDocument();
    expect(container.firstElementChild).toHaveAttribute("title", "Back at 18:00 UTC");
    expect(screen.queryByText(/Back at/)).toBeNull();
    rerender(<ServerStatus showMessage />);
    expect(await screen.findByText("Back at 18:00 UTC")).toBeInTheDocument();
  });

  it("shows offline", async () => {
    serve({ updatedAt: AT, status: "offline" });
    render(<ServerStatus />);
    expect(await screen.findByText("Server offline")).toBeInTheDocument();
  });

  it("hides quietly when no status is set (404)", async () => {
    serve({ kind: "NotConfigured", message: "this launcher has no server status published" });
    const { container } = render(<ServerStatus />);
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    await act(async () => {});
    expect(container).toBeEmptyDOMElement();
  });

  it("still reads a status endpoint when given a url", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, json: async () => ({ online: false }) })));
    render(<ServerStatus url="https://status.example.com" />);
    expect(await screen.findByText("Server offline")).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("plugin:ludix-launcher|game_status", expect.anything());
    vi.unstubAllGlobals();
  });

  it("speaks the launcher's language", async () => {
    act(() => setLanguage("he"));
    serve({ updatedAt: AT, status: "maintenance" });
    render(<ServerStatus />);
    expect(await screen.findByText("תחזוקה")).toBeInTheDocument();
  });
});

describe("PlayerCount", () => {
  it("labels the count, with the maximum when there is one", () => {
    expect(playerCountLabel(online({ online: 1204, max: 2000, updatedAt: AT }))).toBe("1,204 / 2,000 players");
    expect(playerCountLabel(online({ online: 1204, max: 2000, updatedAt: AT }), false)).toBe("1,204 players online");
    expect(playerCountLabel(online({ online: 1, updatedAt: AT }))).toBe("1 player online");
    expect(playerCountLabel(online())).toBeNull();
    expect(playerCountLabel({ updatedAt: AT, status: "maintenance", players: { online: 9, updatedAt: AT } })).toBeNull();
    expect(playerCountLabel(null)).toBeNull();
  });

  it("shows the published count", async () => {
    serve(online({ online: 3120, updatedAt: AT }));
    render(<PlayerCount />);
    expect(await screen.findByText("3,120 players online")).toBeInTheDocument();
  });

  it("shows the big number with its label", async () => {
    serve(online({ online: 3120, max: 5000, updatedAt: AT }));
    render(<PlayerCount variant="big" />);
    expect(await screen.findByText("3,120")).toBeInTheDocument();
    expect(screen.getByText("Players online")).toBeInTheDocument();
  });

  it("hides without a count, while offline, and when nothing is published", async () => {
    serve(online());
    const { container, unmount } = render(<PlayerCount />);
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
    unmount();
    serve({ kind: "NotConfigured", message: "none" });
    const second = render(<PlayerCount />);
    await act(async () => {});
    expect(second.container).toBeEmptyDOMElement();
  });

  it("shows the mock outside Tauri", () => {
    render(<PlayerCount showMax={false} />);
    expect(screen.getByText("1,284 players online")).toBeInTheDocument();
  });
});

describe("browser mock", () => {
  afterEach(() => uninstallBrowserMock());

  it("serves mockGameStatus, a game's own status, and none", async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    const config = { values: {}, games: [{ id: "aurora" }], version: "1.0.0" } as never;
    expect(installBrowserMock({ config, content: { games: { aurora: { status: { updatedAt: AT, status: "offline" } } } } })).toBe(true);
    const w = window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a?: unknown) => Promise<unknown> } };
    const ask = (a?: unknown) => w.__TAURI_INTERNALS__.invoke("plugin:ludix-launcher|game_status", a);
    expect(await ask()).toMatchObject({ status: "online", players: { online: mockGameStatus().players!.online } });
    expect(await ask({ gameId: "aurora" })).toMatchObject({ status: "offline" });
    updateBrowserMock({ content: { status: null } });
    await expect(ask()).rejects.toMatchObject({ kind: "NotConfigured" });
  });
});
