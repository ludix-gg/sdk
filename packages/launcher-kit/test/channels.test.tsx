import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {}, isTauri: vi.fn(() => true) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@ludix/sdk", async (orig) => ({
  ...(await orig<typeof import("@ludix/sdk")>()),
  games: vi.fn(async () => [
    { id: "main", project: "p", channel: "live", installDir: "D:\\Games\\Aurora Online", launchable: true, allowExtraArgs: true },
  ]),
}));

import { core, gameDisplayName } from "../src/core";
import { PlayButton } from "../src/components/PlayButton";
import { useGame } from "../src/hooks/useGame";
import type { ChannelInfo, ChannelInstallInfo, ChannelNotice, GameAccess, Prefs } from "../src/core";
import { AccessEndedNotice } from "../src/components/AccessEndedNotice";
import { ChannelAccessSection } from "../src/components/ChannelAccessSection";
import { ChannelInstallNotice } from "../src/components/ChannelInstallNotice";
import { ChannelPicker } from "../src/components/ChannelPicker";
import { SettingsGame } from "../src/components/SettingsGame";
import { UnlockedNotice } from "../src/components/UnlockedNotice";
import { resetChannelsForTests, useChannels } from "../src/hooks/useChannels";
import { PrefsProvider } from "../src/hooks/usePrefs";
import { setLanguage, setTextOverrides } from "../src/i18n";
import { fakeConfig, fakeGame } from "./fakes";

const LIVE: ChannelInfo = { name: "live", label: "Live", default: true, unlocked: true, installed: true };
const BETA: ChannelInfo = { name: "beta", label: "Beta", default: false, unlocked: true, installed: true };
const GB = 1_000_000_000;

const mockInvoke = vi.mocked(invoke);
const mockListen = vi.mocked(listen);
let access: GameAccess[];
let notices: ChannelNotice[];
let info: ChannelInstallInfo;
let log: string[];
let listeners: Record<string, (payload: unknown) => void>;
/** Commands that reject with this `{kind, message}`. */
let failing: Record<string, { kind: string; message: string }>;
const prefs: Prefs = { gameChoices: {}, closeOnPlay: false, language: "", autostart: false, installDirs: {} };

function game(channels: ChannelInfo[], selected = "live"): GameAccess {
  return { game: "main", selected, offline: false, channels };
}

beforeEach(() => {
  resetChannelsForTests();
  access = [game([LIVE, BETA])];
  notices = [];
  info = { dir: "D:\\Games\\Aurora Online (Beta)", needsChoice: false, installed: true, installedBytes: 12.4 * GB, neededBytes: 12.4 * GB, freeBytes: 80 * GB, drive: "D:" };
  log = [];
  listeners = {};
  failing = {};
  mockListen.mockReset();
  mockListen.mockImplementation((async (name: string, cb: (e: { payload: unknown }) => void) => {
    log.push(`listen ${name}`);
    listeners[name] = (payload) => cb({ payload });
    return () => {};
  }) as never);
  mockInvoke.mockReset();
  mockInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
    const name = cmd.replace("plugin:ludix-launcher|", "");
    log.push(name);
    if (failing[name]) throw failing[name];
    const a = (args ?? {}) as Record<string, string>;
    switch (name) {
      case "access_status":
        return structuredClone(access);
      case "take_channel_notices": {
        const out = notices;
        notices = [];
        return out;
      }
      case "set_channel":
        access = access.map((g) => (g.game === a.gameId ? { ...g, selected: a.channel! } : g));
        return null;
      case "channel_install_info":
        return { ...info };
      case "set_channel_dir":
        info = { ...info, dir: a.dir!, needsChoice: false, freeBytes: 80 * GB, drive: "E:" };
        return { dir: a.dir };
      case "remove_channel":
        return { leftFiles: 0 };
      case "forget_access":
        access = access.map((g) => ({ ...g, selected: "live", channels: g.channels.filter((c) => c.name !== a.channel) }));
        return null;
      case "create_channel_shortcut":
        return "C:\\Users\\Player\\Desktop\\Aurora Online (Beta).lnk";
      case "prefs":
        return prefs;
      default:
        return null;
    }
  });
});

afterEach(() => {
  act(() => {
    setLanguage("en");
    setTextOverrides({});
  });
});

const user = () => userEvent.setup({ pointerEventsCheck: 0 });
const calls = (cmd: string) => mockInvoke.mock.calls.filter(([c]) => c === `plugin:ludix-launcher|${cmd}`);
const emit = (name: string, payload: unknown) => act(() => listeners[`ludix://${name}`]!(payload));

describe("useChannels", () => {
  it("loaded is false until access_status answered, then stays true", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation(async (cmd: string, args?: import("@tauri-apps/api/core").InvokeArgs) => {
      if (cmd.endsWith("|access_status")) await gate;
      return base(cmd, args);
    });
    const { result } = renderHook(() => useChannels("main"));
    await waitFor(() => expect(log).toContain("take_channel_notices"));
    expect(result.current.loaded).toBe(false);
    release();
    await waitFor(() => expect(result.current.loaded).toBe(true));
    await act(() => result.current.refresh());
    expect(result.current.loaded).toBe(true);
  });

  it("loaded is true when access_status answers null or fails", async () => {
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation(async (cmd: string, args?: import("@tauri-apps/api/core").InvokeArgs) => (cmd.endsWith("|access_status") ? null : base(cmd, args)));
    const a = renderHook(() => useChannels("main"));
    await waitFor(() => expect(a.result.current.loaded).toBe(true));
    a.unmount();
    resetChannelsForTests();
    mockInvoke.mockImplementation(base);
    failing.access_status = { kind: "Network", message: "x" };
    const b = renderHook(() => useChannels("main"));
    await waitFor(() => expect(b.result.current.loaded).toBe(true));
  });

  it("subscribes to the four channel events, then takes the queued notices once", async () => {
    renderHook(() => [useChannels("main"), useChannels("main")]);
    await waitFor(() => expect(log).toContain("take_channel_notices"));
    const take = log.indexOf("take_channel_notices");
    for (const e of ["unlocked", "access-ended", "unlock-failed", "channel-locked"]) {
      const i = log.indexOf(`listen ludix://${e}`);
      expect(i, e).toBeGreaterThanOrEqual(0);
      expect(i, e).toBeLessThan(take);
    }
    await waitFor(() => expect(calls("access_status")).toHaveLength(1));
    expect(calls("take_channel_notices")).toHaveLength(1);
  });

  it("lists the unlocked channels; the default channel is passed to the game as undefined", async () => {
    access = [game([LIVE, BETA, { ...BETA, name: "alpha", label: "Alpha", unlocked: false }])];
    const { result } = renderHook(() => useChannels("main"));
    await waitFor(() => expect(result.current.channels.map((c) => c.name)).toEqual(["live", "beta"]));
    expect(result.current.current).toBe("live");
    expect(result.current.channel).toBeUndefined();
    await act(() => result.current.select("beta"));
    expect(calls("set_channel")[0]![1]).toEqual({ gameId: "main", channel: "beta" });
    expect(result.current.current).toBe("beta");
    expect(result.current.channel).toBe("beta");
  });

  it("refreshes after an unlock and an access that ended", async () => {
    const { result } = renderHook(() => useChannels("main"));
    await waitFor(() => expect(result.current.channels).toHaveLength(2));
    access = [game([LIVE])];
    emit("access-ended", { game: "main", channel: "beta", label: "Beta", installedBytes: 0 });
    await waitFor(() => expect(result.current.channels).toHaveLength(1));
    access = [game([LIVE, BETA], "beta")];
    emit("unlocked", { game: "main", channel: "beta", label: "Beta" });
    await waitFor(() => expect(result.current.current).toBe("beta"));
  });

  it("re-reads the channels when the launcher selected one (a channel shortcut while it is open)", async () => {
    const { result } = renderHook(() => useChannels("main"));
    await waitFor(() => expect(result.current.channels).toHaveLength(2));
    expect(log).toContain("listen ludix://channel-selected");
    access = [game([LIVE, BETA], "beta")];
    emit("channel-selected", { game: "main", channel: "beta" });
    await waitFor(() => expect(result.current.current).toBe("beta"));
    expect(calls("access_status")).toHaveLength(2);
    // A locked --channel put the game on live: read again too.
    access = [game([LIVE, BETA])];
    emit("channel-locked", { game: "main", channel: "gamma", message: "Gamma isn't unlocked on this computer. Use the invite link from your email." });
    await waitFor(() => expect(result.current.current).toBe("live"));
  });

  it("is empty without private channels (an older launcher, or no access)", async () => {
    access = [];
    const { result } = renderHook(() => useChannels("main"));
    await waitFor(() => expect(calls("access_status")).toHaveLength(1));
    expect(result.current.channels).toEqual([]);
    expect(result.current.channel).toBeUndefined();
  });
});

describe("ChannelPicker", () => {
  it("renders nothing with one channel", async () => {
    access = [game([LIVE])];
    const { container } = render(<ChannelPicker gameId="main" size="standard" />);
    await waitFor(() => expect(calls("access_status")).toHaveLength(1));
    expect(container).toBeEmptyDOMElement();
  });

  it("offers the unlocked channels and selects one", async () => {
    render(<ChannelPicker gameId="main" size="mini" />);
    const picker = await screen.findByRole("combobox", { name: "Channel" });
    expect(picker).toHaveTextContent("Live");
    expect(picker.closest("[data-channel-picker]")).toHaveAttribute("data-size", "mini");
    await user().click(picker);
    await user().click(await screen.findByRole("option", { name: "Beta" }));
    await waitFor(() => expect(calls("set_channel")[0]![1]).toEqual({ gameId: "main", channel: "beta" }));
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Channel" })).toHaveTextContent("Beta"));
  });

  it("shows a channel the launcher selected from outside", async () => {
    render(<ChannelPicker gameId="main" size="standard" />);
    const picker = await screen.findByRole("combobox", { name: "Channel" });
    expect(picker).toHaveTextContent("Live");
    access = [game([LIVE, BETA], "beta")];
    emit("channel-selected", { game: "main", channel: "beta" });
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Channel" })).toHaveTextContent("Beta"));
  });

  it("each size has its own look", async () => {
    for (const size of ["standard", "compact", "mini"] as const) {
      resetChannelsForTests();
      const { unmount } = render(<ChannelPicker gameId="main" size={size} />);
      const picker = await screen.findByRole("combobox", { name: "Channel" });
      expect(picker.closest("[data-channel-picker]")).toHaveAttribute("data-size", size);
      unmount();
    }
  });
});

describe("ChannelPicker width", () => {
  it("caps the trigger per size and truncates a long label by class", async () => {
    const long = "ארנה סטודיו גרסת בטא סגורה לבודקים";
    access = [game([LIVE, { ...BETA, label: long }], "beta")];
    const caps = { mini: "max-w-32", compact: "max-w-56", standard: "max-w-64" } as const;
    for (const size of ["mini", "compact", "standard"] as const) {
      resetChannelsForTests();
      const { unmount } = render(<ChannelPicker gameId="main" size={size} className="extra" />);
      const picker = await screen.findByRole("combobox", { name: "Channel" });
      expect(picker).toHaveClass(caps[size]);
      const value = picker.querySelector("span")!;
      expect(value).toHaveTextContent(long);
      expect(picker).toHaveClass("[&>span]:truncate", "[&>span]:min-w-0");
      expect(picker.closest("[data-channel-picker]")).toHaveClass("extra");
      unmount();
    }
  });
});

describe("ChannelAccessSection", () => {
  it("lists each unlocked channel with shortcut, remove and leave, and has no input field", async () => {
    const { container } = render(<ChannelAccessSection gameId="main" />);
    expect(await screen.findByRole("button", { name: "Add desktop shortcut" })).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Remove Beta from this computer (12.4 GB)" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Leave Beta" })).toBeInTheDocument();
    expect(container.querySelector("input, textarea, [contenteditable]")).toBeNull();
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("renders nothing when only the default channel is there", async () => {
    access = [game([LIVE])];
    const { container } = render(<ChannelAccessSection gameId="main" />);
    await waitFor(() => expect(calls("access_status")).toHaveLength(1));
    expect(container).toBeEmptyDOMElement();
  });

  it("each action calls the launcher; Leave takes the channel away", async () => {
    render(<ChannelAccessSection gameId="main" />);
    await user().click(await screen.findByRole("button", { name: "Add desktop shortcut" }));
    expect(calls("create_channel_shortcut")[0]![1]).toEqual({ gameId: "main", channel: "beta" });
    await waitFor(() => expect(screen.getByRole("button", { name: "Add desktop shortcut" })).toBeDisabled());
    await user().click(await screen.findByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await waitFor(() => expect(calls("remove_channel")).toHaveLength(1));
    expect(calls("remove_channel")[0]![1]).toEqual({ gameId: "main", channel: "beta" });
    await user().click(screen.getByRole("button", { name: "Leave Beta" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Leave Beta" }));
    await waitFor(() => expect(calls("forget_access")).toHaveLength(1));
    expect(calls("forget_access")[0]![1]).toEqual({ gameId: "main", channel: "beta" });
    await waitFor(() => expect(screen.queryByRole("button", { name: "Leave Beta" })).toBeNull());
  });

  it("Remove asks first: the dialog says what goes, Cancel calls nothing, confirming calls once", async () => {
    render(<ChannelAccessSection gameId="main" gameName="Aurora Online" />);
    await user().click(await screen.findByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Removes Aurora Online (Beta) from this computer");
    expect(calls("remove_channel")).toHaveLength(0);
    await user().click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls("remove_channel")).toHaveLength(0);
    await user().click(screen.getByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls("remove_channel")).toHaveLength(1);
  });

  it("Leave asks first: the dialog says what is lost, Cancel calls nothing, confirming calls once", async () => {
    render(<ChannelAccessSection gameId="main" gameName="Aurora Online" />);
    await user().click(await screen.findByRole("button", { name: "Leave Beta" }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("You'll lose access to Beta on this computer");
    expect(calls("forget_access")).toHaveLength(0);
    await user().click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls("forget_access")).toHaveLength(0);
    await user().click(screen.getByRole("button", { name: "Leave Beta" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Leave Beta" }));
    await waitFor(() => expect(calls("forget_access")).toHaveLength(1));
  });

  it("a channel whose access ended but whose files stay offers only Remove", async () => {
    access = [game([LIVE, { ...BETA, unlocked: false }])];
    render(<ChannelAccessSection gameId="main" />);
    expect(await screen.findByRole("button", { name: /^Remove Beta from this computer/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Leave Beta" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add desktop shortcut" })).toBeNull();
  });

  it("an action refused while busy or while the game runs shows the kind's text, never the launcher's detail", async () => {
    failing.remove_channel = { kind: "Busy", message: "game main/beta: an operation is in flight" };
    failing.forget_access = { kind: "GameRunning", message: "game main/beta is running (pid 4242)" };
    render(<ChannelAccessSection gameId="main" />);
    await user().click(await screen.findByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Something else is in progress. Try again in a moment.");
    expect(screen.getByRole("alert")).not.toHaveTextContent("in flight");
    await user().click(screen.getByRole("button", { name: "Leave Beta" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Leave Beta" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("Close the game first."));
    expect(screen.getByRole("alert")).not.toHaveTextContent("pid");
  });

  it("an access that ended names the channel by its label", async () => {
    failing.create_channel_shortcut = { kind: "AccessEnded", message: "Your Closed-beta access has ended." };
    access = [game([LIVE, { ...BETA, name: "closed-beta", label: "Closed Beta" }])];
    render(<ChannelAccessSection gameId="main" />);
    await user().click(await screen.findByRole("button", { name: "Add desktop shortcut" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Your Closed Beta access has ended.");
  });

  it("is in Settings → Game", async () => {
    render(
      <PrefsProvider>
        <SettingsGame config={fakeConfig()} game={fakeGame()} />
      </PrefsProvider>,
    );
    expect(await screen.findByRole("button", { name: "Leave Beta" })).toBeInTheDocument();
  });

  it("removing the selected channel leaves its useGame idle, so Play asks to install instead of updating", async () => {
    access = [game([LIVE, BETA], "beta")];
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation(async (cmd: string, args?: import("@tauri-apps/api/core").InvokeArgs) => {
      if (cmd === "plugin:ludix|status") return "idle";
      if (cmd === "plugin:ludix|update") return { status: "upToDate" };
      return base(cmd, args);
    });
    const onInstall = vi.fn();
    let ctl!: ReturnType<typeof useGame>;
    function Screen() {
      ctl = useGame("main", "beta");
      return (
        <>
          <span data-testid="state">{ctl.state}</span>
          <PlayButton game={ctl} onInstall={onInstall} />
          <ChannelAccessSection gameId="main" />
        </>
      );
    }
    render(<Screen />);
    await act(() => ctl.update());
    expect(screen.getByTestId("state")).toHaveTextContent("ready");
    const updates = () => mockInvoke.mock.calls.filter(([c]) => c === "plugin:ludix|update").length;
    expect(updates()).toBe(1);

    await user().click(await screen.findByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await user().click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove Beta from this computer (12.4 GB)" }));
    await waitFor(() => expect(calls("remove_channel")).toHaveLength(1));
    await waitFor(() => expect(screen.getByTestId("state")).toHaveTextContent("idle"));

    await user().click(screen.getByRole("button", { name: "UPDATE" }));
    expect(onInstall).toHaveBeenCalledOnce();
    expect(updates()).toBe(1);
  });

  it("a remove that fails leaves useGame as it was", async () => {
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation(async (cmd: string, args?: import("@tauri-apps/api/core").InvokeArgs) => {
      if (cmd === "plugin:ludix|status") return "idle";
      if (cmd === "plugin:ludix|update") return { status: "upToDate" };
      return base(cmd, args);
    });
    failing.remove_channel = { kind: "Busy", message: "game main/beta: an operation is in flight" };
    const { result } = renderHook(() => useGame("main", "beta"));
    await act(() => result.current.update());
    expect(result.current.state).toBe("ready");
    await expect(core.removeChannel("main", "beta")).rejects.toBeTruthy();
    expect(result.current.state).toBe("ready");
  });

  it("removing another game's or channel's files leaves useGame as it was", async () => {
    const base = mockInvoke.getMockImplementation()!;
    mockInvoke.mockImplementation(async (cmd: string, args?: import("@tauri-apps/api/core").InvokeArgs) => {
      if (cmd === "plugin:ludix|status") return "idle";
      if (cmd === "plugin:ludix|update") return { status: "upToDate" };
      return base(cmd, args);
    });
    const { result } = renderHook(() => useGame("main", "beta"));
    await act(() => result.current.update());
    await act(async () => {
      await core.removeChannel("main", "alpha");
      await core.removeChannel("other", "beta");
    });
    expect(result.current.state).toBe("ready");
  });
});

describe("ChannelInstallNotice", () => {
  it("shows the size needed and the free space, with Install and Change folder", async () => {
    info = { ...info, installed: false, installedBytes: 0 };
    const onInstall = vi.fn();
    render(<ChannelInstallNotice gameId="main" channel="beta" onInstall={onInstall} onClose={() => {}} />);
    const dialog = await screen.findByRole("dialog");
    await waitFor(() => expect(dialog).toHaveTextContent("Beta needs 12.4 GB. 80.0 GB free on D:"));
    await user().click(within(dialog).getByRole("button", { name: "Install" }));
    expect(onInstall).toHaveBeenCalled();
  });

  it("Change folder picks a folder for the channel", async () => {
    vi.mocked(openDialog).mockResolvedValueOnce("E:\\Beta");
    render(<ChannelInstallNotice gameId="main" channel="beta" onInstall={() => {}} onClose={() => {}} />);
    await user().click(await screen.findByRole("button", { name: "Change folder" }));
    await waitFor(() => expect(calls("set_channel_dir")[0]![1]).toEqual({ gameId: "main", channel: "beta", dir: "E:\\Beta" }));
    await waitFor(() => expect(screen.getByRole("dialog")).toHaveTextContent("80.0 GB free on E:"));
  });

  it("a folder the launcher refuses shows the our-fault text; a busy channel the kind's text", async () => {
    vi.mocked(openDialog).mockResolvedValueOnce("D:\Games\Aurora Online\inside");
    failing.set_channel_dir = { kind: "Invalid", message: "Something went wrong on our side. Try again." };
    render(<ChannelInstallNotice gameId="main" channel="beta" onInstall={() => {}} onClose={() => {}} />);
    await user().click(await screen.findByRole("button", { name: "Change folder" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Something went wrong on our side. Try again.");
    vi.mocked(openDialog).mockResolvedValueOnce("E:\Beta");
    failing.set_channel_dir = { kind: "Busy", message: "game main/beta: busy" };
    await user().click(screen.getByRole("button", { name: "Change folder" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("Something else is in progress. Try again in a moment."));
  });

  it("a channel with no build for this computer says so and offers nothing", async () => {
    const noBuild = { status: "noBuild", reason: "notOffered", system: "linux", installed: false } as const;
    info = { ...info, installed: false, installedBytes: 0, neededBytes: null, noBuild };
    render(<ChannelInstallNotice gameId="main" channel="beta" onInstall={() => {}} onClose={() => {}} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("This game isn't available for Linux.");
    expect(screen.queryByRole("button", { name: "Install" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Change folder" })).toBeNull();
  });

  it("when a folder must be chosen first, offers Change folder and no Install", async () => {
    info = { dir: null, needsChoice: true, installed: false, installedBytes: 0, neededBytes: 12.4 * GB, freeBytes: null, drive: null };
    render(<ChannelInstallNotice gameId="main" channel="beta" onInstall={() => {}} onClose={() => {}} />);
    expect(await screen.findByRole("button", { name: "Change folder" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Install" })).toBeNull();
    expect(screen.getByRole("dialog")).not.toHaveTextContent("free on");
  });
});

describe("AccessEndedNotice", () => {
  it("a busy channel's Remove shows the kind's text", async () => {
    failing.remove_channel = { kind: "Busy", message: "game main/beta: an operation is in flight" };
    render(<AccessEndedNotice />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "main", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    await user().click(await screen.findByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    await user().click(within(screen.getAllByRole("dialog").at(-1)!).getByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Something else is in progress. Try again in a moment.");
  });


  it("offers Remove and Keep when files are installed; Remove asks first", async () => {
    render(<AccessEndedNotice gameName="Aurora Online" />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "main", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Your Beta access has ended.");
    expect(within(dialog).getByRole("button", { name: "Keep for now" })).toBeInTheDocument();
    await user().click(within(dialog).getByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    const confirm = screen.getAllByRole("dialog").at(-1)!;
    expect(confirm).toHaveTextContent("Removes Aurora Online (Beta) from this computer");
    expect(calls("remove_channel")).toHaveLength(0);
    await user().click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(calls("remove_channel")).toHaveLength(0);
    await user().click(within(screen.getByRole("dialog")).getByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    await user().click(within(screen.getAllByRole("dialog").at(-1)!).getByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    await waitFor(() => expect(calls("remove_channel")).toHaveLength(1));
    expect(calls("remove_channel")[0]![1]).toEqual({ gameId: "main", channel: "beta" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("Keep for now closes it and removes nothing; nothing installed means nothing to remove", async () => {
    render(<AccessEndedNotice />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "main", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    await user().click(await screen.findByRole("button", { name: "Keep for now" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    emit("access-ended", { game: "main", channel: "alpha", label: "Alpha", installedBytes: 0 });
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Your Alpha access has ended.");
    expect(within(dialog).queryByRole("button", { name: /Remove|Keep/ })).toBeNull();
    expect(calls("remove_channel")).toHaveLength(0);
  });
});

describe("UnlockedNotice", () => {
  it("shows a cold-start unlock with Install and Add desktop shortcut; Install goes through the install notice", async () => {
    notices = [{ type: "unlocked", game: "main", channel: "beta", label: "Beta" }];
    info = { ...info, installed: false, installedBytes: 0 };
    const onInstall = vi.fn();
    render(<UnlockedNotice onInstall={onInstall} />);
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Beta unlocked");
    await user().click(within(dialog).getByRole("button", { name: "Add desktop shortcut" }));
    expect(calls("create_channel_shortcut")[0]![1]).toEqual({ gameId: "main", channel: "beta" });
    await user().click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(screen.getByRole("dialog")).toHaveTextContent("Beta needs 12.4 GB. 80.0 GB free on D:"));
    await user().click(within(screen.getByRole("dialog")).getByRole("button", { name: "Install" }));
    expect(onInstall).toHaveBeenCalledWith("main", "beta");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("shows why an invite link failed, and a locked --channel", async () => {
    render(<UnlockedNotice onInstall={() => {}} />);
    await waitFor(() => expect(listeners["ludix://unlock-failed"]).toBeDefined());
    emit("unlock-failed", { message: "This invite link has expired. Ask the Aurora Online team to send it again." });
    expect(await screen.findByRole("dialog")).toHaveTextContent("This invite link has expired.");
    await user().keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    emit("channel-locked", { game: "main", channel: "beta", message: "Beta isn't unlocked on this computer. Use the invite link from your email." });
    expect(await screen.findByRole("dialog")).toHaveTextContent(
      "Beta isn't unlocked on this computer. Use the invite link from your email.",
    );
  });
});

describe("the game's name in the confirmation", () => {
  const realms = () => fakeConfig({ values: { serverName: "Realms Network", games: { main: { name: "Aurora Online" }, two: { name: "Second World" }, bare: {} } } } as never);

  it("gameDisplayName: the game's own name, else serverName, else undefined", () => {
    expect(gameDisplayName(realms(), "two")).toBe("Second World");
    expect(gameDisplayName(realms(), "bare")).toBe("Realms Network");
    expect(gameDisplayName(realms(), "nope")).toBe("Realms Network");
    expect(gameDisplayName(fakeConfig({ values: {} } as never), "main")).toBeUndefined();
    expect(gameDisplayName(fakeConfig({ values: { games: { main: { name: "" } }, serverName: 3 } } as never), "main")).toBeUndefined();
  });

  it("a Realms launcher's Remove names the game, not the network", async () => {
    render(
      <PrefsProvider>
        <SettingsGame config={realms()} game={fakeGame()} />
      </PrefsProvider>,
    );
    await user().click(await screen.findByRole("button", { name: /^Remove Beta from this computer/ }));
    expect(await screen.findByRole("dialog")).toHaveTextContent("Removes Aurora Online (Beta) from this computer");
  });

  it("AccessEndedNotice names each notice's own game from config", async () => {
    render(<AccessEndedNotice config={realms()} />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "two", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    await user().click(await screen.findByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    expect(screen.getAllByRole("dialog").at(-1)).toHaveTextContent("Removes Second World (Beta) from this computer");
  });

  it("gameName takes precedence over config", async () => {
    render(<AccessEndedNotice config={realms()} gameName="Fixed Name" />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "two", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    await user().click(await screen.findByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    expect(screen.getAllByRole("dialog").at(-1)).toHaveTextContent("Removes Fixed Name (Beta) from this computer");
  });

  it("without a name: the install folder's last part (backslashes), then the game id; fetched only when asked", async () => {
    const { games } = await import("@ludix/sdk");
    vi.mocked(games).mockClear();
    render(<AccessEndedNotice />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "main", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    await user().click(await screen.findByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    await waitFor(() => expect(screen.getAllByRole("dialog").at(-1)).toHaveTextContent("Removes Aurora Online (Beta) from this computer"));
    await user().click(await screen.findByRole("button", { name: "Cancel" }));
    await user().click(await screen.findByRole("button", { name: "Keep for now" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    emit("access-ended", { game: "lost", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    await user().click(await screen.findByRole("button", { name: "Remove Beta files (12.4 GB)" }));
    await waitFor(() => expect(screen.getAllByRole("dialog").at(-1)).toHaveTextContent("Removes lost (Beta) from this computer"));
  });

  it("the list of games is not fetched until a dialog opens", async () => {
    const { games } = await import("@ludix/sdk");
    vi.mocked(games).mockClear();
    render(<ChannelAccessSection gameId="main" />);
    await screen.findByRole("button", { name: "Leave Beta" });
    expect(games).not.toHaveBeenCalled();
    await user().click(screen.getByRole("button", { name: /^Remove Beta from this computer/ }));
    await waitFor(() => expect(games).toHaveBeenCalledTimes(1));
  });
});

describe("text", () => {
  it("Hebrew renders right to left, with sizes and the drive kept left to right", async () => {
    act(() => setLanguage("he"));
    info = { ...info, installed: false, installedBytes: 0 };
    render(<ChannelInstallNotice gameId="main" channel="beta" onInstall={() => {}} onClose={() => {}} />);
    const dialog = await screen.findByRole("dialog");
    await waitFor(() => expect(dialog).toHaveTextContent("\u206612.4 GB\u2069"));
    expect(dialog).toHaveAttribute("dir", "rtl");
    expect(dialog).toHaveTextContent("\u2066D:\u2069");
    expect(within(dialog).getByRole("button", { name: "התקנה" })).toBeInTheDocument();
  });

  it("the remove confirmation reads right to left in Hebrew", async () => {
    act(() => setLanguage("he"));
    render(<ChannelAccessSection gameId="main" gameName="Aurora Online" />);
    await user().click(await screen.findByRole("button", { name: /^הסרת Beta מהמחשב הזה/ }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveAttribute("dir", "rtl");
    expect(dialog).toHaveTextContent("מסיר את Aurora Online (Beta) מהמחשב הזה");
    expect(within(dialog).getByRole("button", { name: "ביטול" })).toBeInTheDocument();
  });

  it("a launcherText override replaces the confirmation texts", async () => {
    act(() => setTextOverrides({ en: { "channels.cancel": "Never mind", "channels.confirmLeave": "Gone for good: {label}" } }));
    render(<ChannelAccessSection gameId="main" gameName="Aurora Online" />);
    await user().click(await screen.findByRole("button", { name: "Leave Beta" }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Gone for good: Beta");
    expect(within(dialog).getByRole("button", { name: "Never mind" })).toBeInTheDocument();
  });

  it("a launcherText override replaces a string", async () => {
    act(() => setTextOverrides({ en: { "channels.keep": "Not now" } }));
    render(<AccessEndedNotice />);
    await waitFor(() => expect(listeners["ludix://access-ended"]).toBeDefined());
    emit("access-ended", { game: "main", channel: "beta", label: "Beta", installedBytes: 12.4 * GB });
    expect(await screen.findByRole("button", { name: "Not now" })).toBeInTheDocument();
  });
});
