import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {}, isTauri: vi.fn(() => true) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@ludix/sdk", async (orig) => ({ ...(await orig<typeof import("@ludix/sdk")>()), games: vi.fn(async () => []) }));

import { isLocalPicture } from "../src/cdn";
import { AccessEndedNotice } from "../src/components/AccessEndedNotice";
import { KeptFiles } from "../src/components/KeptFiles";
import { SettingsGame } from "../src/components/SettingsGame";
import { UnlockedNotice } from "../src/components/UnlockedNotice";
import type { ChannelNotice, KeptFiles as Kept, PublicConfig } from "../src/core";
import { resetChannelsForTests } from "../src/hooks/useChannels";
import { useLauncherConfig } from "../src/hooks/useLauncherConfig";
import { PrefsProvider } from "../src/hooks/usePrefs";
import { SafeMarkdown } from "../src/markdown";
import { fakeConfig, fakeGame } from "./fakes";

const GB = 1_000_000_000;
const mockInvoke = vi.mocked(invoke);
let notices: ChannelNotice[];
let kept: Kept[];
let config: PublicConfig;
let listeners: Record<string, ((payload: unknown) => void)[]>;
let failing: Record<string, { kind: string; message: string }>;

const withVega = () =>
  fakeConfig({ games: [{ id: "main" }, { id: "vega", private: true }], values: { games: { main: { name: "Aurora Online" }, vega: { name: "Vega Rift" } } } });

beforeEach(() => {
  resetChannelsForTests();
  notices = [];
  kept = [];
  config = withVega();
  listeners = {};
  failing = {};
  vi.mocked(listen).mockReset();
  vi.mocked(listen).mockImplementation((async (name: string, cb: (e: { payload: unknown }) => void) => {
    const own = (payload: unknown) => cb({ payload });
    (listeners[name] ??= []).push(own);
    return () => {
      listeners[name] = listeners[name]!.filter((l) => l !== own);
    };
  }) as never);
  mockInvoke.mockReset();
  mockInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
    const name = cmd.replace("plugin:ludix-launcher|", "");
    if (failing[name]) throw failing[name];
    const a = (args ?? {}) as Record<string, string>;
    switch (name) {
      case "config":
        return config;
      case "access_status":
        return ["main", "vega"].map((game) => ({
          game,
          selected: "live",
          offline: false,
          channels: [
            { name: "live", label: "Live", default: true, unlocked: true, installed: false },
            ...(game === "vega" ? [{ name: "beta", label: "Beta", default: false, unlocked: true, installed: false }] : []),
          ],
        }));
      case "take_channel_notices":
        return notices.splice(0);
      case "channel_install_info":
        return { dir: "D:\\Games\\Vega Rift", needsChoice: false, installed: false, installedBytes: 0, neededBytes: 12.4 * GB, freeBytes: 80 * GB, drive: "D:" };
      case "kept_files":
        return kept;
      case "remove_kept_files":
        kept = kept.filter((k) => k.game !== a.gameId);
        return { leftFiles: 0 };
      case "prefs":
        return { gameChoices: {}, closeOnPlay: false, language: "", autostart: false, installDirs: {} };
      default:
        return null;
    }
  });
});

const user = () => userEvent.setup({ pointerEventsCheck: 0 });
const calls = (cmd: string) => mockInvoke.mock.calls.filter(([c]) => c === `plugin:ludix-launcher|${cmd}`).map(([, a]) => a);
const emit = (name: string, payload: unknown) => act(() => listeners[`ludix://${name}`]!.forEach((l) => l(payload)));

describe("a private game an invite added", () => {
  it("says so; Install shows the size and starts the game's own update", async () => {
    notices = [{ type: "game-added", game: "vega", name: "Vega Rift" }];
    const onInstall = vi.fn();
    const onInstallGame = vi.fn();
    render(<UnlockedNotice onInstall={onInstall} onInstallGame={onInstallGame} />);
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Vega Rift is now in your launcher");
    await user().click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(screen.getByRole("dialog")).toHaveTextContent("Vega Rift needs 12.4 GB. 80.0 GB free on D:"));
    expect(calls("channel_install_info")[0]).toEqual({ gameId: "vega", channel: "live" });
    vi.mocked(openDialog).mockResolvedValueOnce("E:\\Vega");
    await user().click(screen.getByRole("button", { name: "Change folder" }));
    await waitFor(() => expect(calls("set_install_dir")).toEqual([{ gameId: "vega", path: "E:\\Vega" }]));
    await user().click(await screen.findByRole("button", { name: "Install" }));
    expect(onInstallGame).toHaveBeenCalledExactlyOnceWith("vega");
    expect(onInstall).not.toHaveBeenCalled();
  });

  it("Not now closes it; an invite to another channel installs that channel", async () => {
    notices = [
      { type: "game-added", game: "vega", name: "Vega Rift" },
      { type: "game-added", game: "vega", name: "Vega Rift", channel: "beta" },
    ];
    const onInstall = vi.fn();
    render(<UnlockedNotice onInstall={onInstall} onInstallGame={vi.fn()} />);
    await user().click(await screen.findByRole("button", { name: "Not now" }));
    await user().click(await screen.findByRole("button", { name: "Install" }));
    await waitFor(() => expect(screen.getByRole("dialog")).toHaveTextContent("Beta needs 12.4 GB."));
    await user().click(screen.getByRole("button", { name: "Install" }));
    expect(onInstall).toHaveBeenCalledExactlyOnceWith("vega", "beta");
  });

  it("offers no Install when the page can't start one", async () => {
    notices = [{ type: "game-added", game: "vega", name: "Vega Rift" }];
    render(<UnlockedNotice onInstall={() => {}} />);
    expect(await screen.findByRole("dialog")).toHaveTextContent("Vega Rift is now in your launcher");
    expect(screen.queryByRole("button", { name: "Install" })).toBeNull();
  });
});

describe("a private game that left", () => {
  it("offers to remove its files, and asks first", async () => {
    kept = [{ game: "vega", name: "Vega Rift", installedBytes: 12.4 * GB }];
    render(<AccessEndedNotice gameName="Aurora Online" />);
    await waitFor(() => expect(listeners["ludix://game-ended"]).toBeDefined());
    emit("game-ended", { game: "vega", name: "Vega Rift", installedBytes: 12.4 * GB, removed: false });
    expect(await screen.findByRole("dialog")).toHaveTextContent("Your access to Vega Rift has ended.");
    await user().click(screen.getByRole("button", { name: "Remove Vega Rift files (12.4 GB)" }));
    const confirm = screen.getAllByRole("dialog").at(-1)!;
    expect(confirm).toHaveTextContent("Removes Vega Rift from this computer");
    expect(calls("remove_kept_files")).toHaveLength(0);
    await user().click(within(confirm).getByRole("button", { name: "Remove Vega Rift files (12.4 GB)" }));
    await waitFor(() => expect(calls("remove_kept_files")).toEqual([{ gameId: "vega" }]));
    expect(calls("remove_channel")).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("says when the studio took it out; nothing installed, nothing to remove", async () => {
    render(<AccessEndedNotice />);
    await waitFor(() => expect(listeners["ludix://game-ended"]).toBeDefined());
    emit("game-ended", { game: "vega", name: "Vega Rift", installedBytes: 0, removed: true });
    expect(await screen.findByRole("dialog")).toHaveTextContent("Vega Rift is no longer in this launcher.");
    expect(screen.queryByRole("button", { name: /Remove|Keep/ })).toBeNull();
  });

  it("its kept files are listed in the settings until removed", async () => {
    kept = [{ game: "vega", name: "Vega Rift", installedBytes: 12.4 * GB }];
    render(<KeptFiles />);
    expect(await screen.findByText("Files kept from Vega Rift (12.4 GB)")).toBeInTheDocument();
    failing.remove_kept_files = { kind: "GameRunning", message: "vega: running" };
    const remove = async () => {
      await user().click(screen.getByRole("button", { name: "Remove" }));
      await user().click(within(screen.getByRole("dialog")).getByRole("button", { name: "Remove" }));
    };
    await remove();
    expect(await screen.findByRole("alert")).not.toHaveTextContent("vega: running");
    failing = {};
    await remove();
    await waitFor(() => expect(screen.queryByText(/Files kept/)).toBeNull());
  });
});

describe("Settings → Game", () => {
  const show = (id: string) => render(<PrefsProvider><SettingsGame config={config} game={fakeGame({ id })} /></PrefsProvider>);

  it("a private game can be left as a whole, never a channel of it", async () => {
    show("vega");
    await screen.findByText("Beta");
    expect(screen.queryByRole("button", { name: "Leave Beta" })).toBeNull();
    await user().click(screen.getByRole("button", { name: "Leave Vega Rift" }));
    const confirm = screen.getByRole("dialog");
    expect(confirm).toHaveTextContent("You'll lose access to Vega Rift on this computer");
    expect(calls("leave_game")).toHaveLength(0);
    await user().click(within(confirm).getByRole("button", { name: "Leave Vega Rift" }));
    await waitFor(() => expect(calls("leave_game")).toEqual([{ gameId: "vega" }]));
  });

  it("a public game can't be left", async () => {
    show("main");
    await waitFor(() => expect(calls("access_status").length).toBeGreaterThan(0));
    expect(screen.queryByRole("button", { name: /Leave/ })).toBeNull();
  });
});

describe("useLauncherConfig", () => {
  it("reads the games again when they change, and stops when unmounted", async () => {
    config = fakeConfig();
    const { result, unmount } = renderHook(() => useLauncherConfig());
    await waitFor(() => expect(result.current.config?.games).toEqual([{ id: "main" }]));
    config = withVega();
    emit("games-changed", null);
    await waitFor(() => expect(result.current.config?.games).toHaveLength(2));
    unmount();
    expect(listeners["ludix://games-changed"]).toEqual([]);
  });

  it("keeps the last config when a later read fails", async () => {
    const { result } = renderHook(() => useLauncherConfig());
    await waitFor(() => expect(result.current.config).toBeDefined());
    failing.config = { kind: "Io", message: "x" };
    emit("games-changed", null);
    await waitFor(() => expect(result.current.error?.kind).toBe("Io"));
    expect(result.current.config?.games).toHaveLength(2);
  });
});

describe("a private game's pictures", () => {
  const name = `${"a1".repeat(32)}.png`;
  const local = [`http://ludix-media.localhost/prj_vega/${name}`, `ludix-media://localhost/prj_vega/${name}`];

  it("are only those the launcher serves", () => {
    for (const url of local) expect(isLocalPicture(url)).toBe(true);
    for (const url of [
      `http://ludix-media.localhost.evil.com/prj_vega/${name}`,
      `http://x@ludix-media.localhost/prj_vega/${name}`,
      `https://ludix-media.localhost/prj_vega/${name}`,
      `http://ludix-media.localhost/prj_vega/../${name}`,
      `http://ludix-media.localhost/prj_vega/${name}?x`,
      "http://ludix-media.localhost/prj_vega/a.png",
    ]) expect(isLocalPicture(url)).toBe(false);
  });

  it("show in Markdown, and are never a link", () => {
    const { container } = render(<SafeMarkdown cdn="https://cdn.example.com" markdown={local.map((u) => `![x](${u}) [open](${u})`).join("\n\n")} />);
    expect([...container.querySelectorAll("img")].map((i) => i.getAttribute("src"))).toEqual(local);
    expect(container.querySelector("a")).toBeNull();
  });
});
