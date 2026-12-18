import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PublicConfig } from "../src/core";

const hoisted = vi.hoisted(() => ({ tauri: false }));

// The real `@tauri-apps/api/core` (Channel, transformCallback, invoke), except that `isTauri` can be forced on.
vi.mock("@tauri-apps/api/core", async (orig) => {
  const real = await orig<typeof import("@tauri-apps/api/core")>();
  return { ...real, isTauri: () => hoisted.tauri || real.isTauri() };
});

import { core } from "../src/core";
import { useGame } from "../src/hooks/useGame";
import { AccessEndedNotice } from "../src/components/AccessEndedNotice";
import { UnlockedNotice } from "../src/components/UnlockedNotice";
import { resetChannelsForTests } from "../src/hooks/useChannels";
import {
  BROWSER_MOCK_MARKER,
  installBrowserMock,
  MOCK_SCENARIOS,
  mockNoticeFromUrl,
  mockScenarioFromUrl,
  uninstallBrowserMock,
} from "../src/mock/browser";

const CONFIG: PublicConfig = {
  template: { id: "hero", version: "2.0.0" },
  values: { serverName: "Aurora Online" },
  launchOptions: [],
  games: [{ id: "main" }],
  launcherVersion: "1.4.2",
  cdn: "https://cdn.example.com",
};

afterEach(async () => {
  cleanup(); // unmount; the hooks' async unlisten calls need the mock, so let them run first
  await new Promise((r) => setTimeout(r, 0));
  hoisted.tauri = false;
  uninstallBrowserMock();
});

function Probe({ onGame, id = "main" }: { onGame: (g: ReturnType<typeof useGame>) => void; id?: string }) {
  const g = useGame(id);
  onGame(g);
  return (
    <p data-testid="probe">
      {g.state}:{g.progress ? (g.progress.done / g.progress.total).toFixed(2) : "-"}
    </p>
  );
}

describe("installBrowserMock", () => {
  it("does nothing inside Tauri", () => {
    hoisted.tauri = true;
    const before = (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    expect(installBrowserMock({ config: CONFIG })).toBe(false);
    expect((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__).toBe(before);
    expect((window as unknown as Record<string, unknown>)[BROWSER_MOCK_MARKER]).toBeUndefined();
  });

  it("serves the given config through core", async () => {
    expect(installBrowserMock({ config: CONFIG })).toBe(true);
    expect((window as unknown as Record<string, unknown>)[BROWSER_MOCK_MARKER]).toBe(true);
    await expect(core.config()).resolves.toEqual(CONFIG);
    await expect(core.serverStatus()).resolves.toEqual({ online: true, players: 1284 });
  });

  it("serves the given news and welcome", async () => {
    installBrowserMock({
      config: CONFIG,
      content: { news: [{ id: "a", title: "Hello", date: "2026-12-01T00:00:00Z", image: "/x.webp" }], welcome: "Hi" },
    });
    await expect(core.news()).resolves.toEqual({ updatedAt: "2026-01-01T00:00:00Z", posts: [{ id: "a", title: "Hello", date: "2026-12-01T00:00:00Z", image: "/x.webp" }] });
    await expect(core.welcome()).resolves.toEqual({ updatedAt: "2026-01-01T00:00:00Z", markdown: "Hi" });
  });

  it("serves a game's own news and welcome, else the launcher's", async () => {
    installBrowserMock({
      config: CONFIG,
      content: {
        news: [{ id: "a", title: "Launcher", date: "2026-12-01T00:00:00Z" }],
        welcome: "Launcher hi",
        games: { vega: { news: [{ id: "v", title: "Vega", date: "2026-12-01T00:00:00Z" }] } },
      },
    });
    await expect(core.news("vega")).resolves.toMatchObject({ posts: [{ id: "v", title: "Vega", date: "2026-12-01T00:00:00Z" }] });
    await expect(core.welcome("vega")).resolves.toMatchObject({ markdown: "Launcher hi" });
    await expect(core.news("aurora")).resolves.toMatchObject({ posts: [{ id: "a", title: "Launcher", date: "2026-12-01T00:00:00Z" }] });
    await expect(core.prefs()).resolves.toMatchObject({ gameChoices: {} });
  });

  it("serves the given release notes, the newest one unseen until marked seen", async () => {
    const notes = [
      { releaseId: "r2", version: "2.0.0", publishedAt: "2026-12-02T00:00:00Z", markdown: "### New" },
      { releaseId: "r1", version: "1.9.0", publishedAt: "2026-11-20T00:00:00Z", markdown: "### Old" },
    ];
    installBrowserMock({ config: CONFIG, content: { notes } });
    await expect(core.releaseNotes()).resolves.toMatchObject({ channel: "live", releases: notes });
    await expect(core.unseenReleaseNotes()).resolves.toEqual(notes[0]);
    await core.markReleaseNotesSeen("r2");
    await expect(core.unseenReleaseNotes()).resolves.toBeNull();
  });

  it("serves a game's own release notes, else the launcher's", async () => {
    const own = [{ releaseId: "v1", version: "0.9.0", publishedAt: "2026-12-02T00:00:00Z", markdown: "### Vega" }];
    const shared = [{ releaseId: "l1", version: "1.5.0", publishedAt: "2026-12-01T00:00:00Z", markdown: "### All" }];
    installBrowserMock({ config: CONFIG, content: { notes: shared, games: { vega: { notes: own } } } });
    await expect(core.releaseNotes("vega")).resolves.toMatchObject({ releases: own });
    await expect(core.unseenReleaseNotes("vega")).resolves.toEqual(own[0]);
    await expect(core.unseenReleaseNotes("aurora")).resolves.toEqual(shared[0]);
    await core.markReleaseNotesSeen("v1", "vega");
    await expect(core.unseenReleaseNotes("vega")).resolves.toBeNull();
  });

  it("serves the mock release notes by default and none when null", async () => {
    installBrowserMock({ config: CONFIG });
    await expect(core.unseenReleaseNotes()).resolves.toMatchObject({ version: "1.5.0" });
    uninstallBrowserMock();
    installBrowserMock({ config: CONFIG, content: { notes: null } });
    await expect(core.releaseNotes()).resolves.toMatchObject({ releases: [] });
    await expect(core.unseenReleaseNotes()).resolves.toBeNull();
  });

  it("brings the game to ready in the ready scenario", async () => {
    installBrowserMock({ config: CONFIG, scenario: "ready" });
    let game!: ReturnType<typeof useGame>;
    render(<Probe onGame={(g) => (game = g)} />);
    await act(() => game.update());
    await waitFor(() => expect(screen.getByTestId("probe").textContent).toMatch(/^ready/));
  });

  it("reports progress in the updating scenario", async () => {
    installBrowserMock({ config: CONFIG, scenario: "updating" });
    let game!: ReturnType<typeof useGame>;
    render(<Probe onGame={(g) => (game = g)} />);
    act(() => void game.update());
    await waitFor(() => expect(screen.getByTestId("probe").textContent).toMatch(/^updating:0\.(5[5-9]|6[0-5])$/));
  });

  it("downloads at a believable speed once the speed window has passed", async () => {
    installBrowserMock({ config: CONFIG, scenario: "updating" });
    let game!: ReturnType<typeof useGame>;
    render(<Probe onGame={(g) => (game = g)} />);
    act(() => void game.update());
    await act(() => new Promise((r) => setTimeout(r, 3600)));
    const p = game.progress!;
    expect(p.total).toBeGreaterThan(4e9);
    expect(p.done / p.total).toBeGreaterThan(0.55);
    expect(p.done / p.total).toBeLessThan(0.65);
    expect(p.bytesPerSec).toBeGreaterThan(8e6);
    expect(p.bytesPerSec).toBeLessThan(30e6);
    expect(p.etaSec).toBeGreaterThan(60);
  }, 10_000);

  it("answers check: up to date, or the update given for that game", async () => {
    installBrowserMock({ config: { ...CONFIG, games: [{ id: "a" }, { id: "b" }] }, updates: { b: "7.3.0" } });
    let a!: ReturnType<typeof useGame>;
    let b!: ReturnType<typeof useGame>;
    render(
      <>
        <Probe id="a" onGame={(g) => (a = g)} />
        <Probe id="b" onGame={(g) => (b = g)} />
      </>,
    );
    await act(() => a.check());
    await act(() => b.check());
    expect(a.state).toBe("ready");
    expect(a.available).toBeUndefined();
    expect(b.state).toBe("idle");
    expect(b.available).toBe("7.3.0");
  });

  it("an update installs the given release: the next check is up to date", async () => {
    const updates = { b: "7.3.0" };
    installBrowserMock({ config: { ...CONFIG, games: [{ id: "b" }] }, updates });
    let b!: ReturnType<typeof useGame>;
    render(<Probe id="b" onGame={(g) => (b = g)} />);
    await act(() => b.update());
    await act(() => b.check());
    expect(b.state).toBe("ready");
    expect(b.available).toBeUndefined();
    // The caller's options are left as given.
    expect(updates).toEqual({ b: "7.3.0" });
  });

  it("fails the update in the error scenario", async () => {
    installBrowserMock({ config: CONFIG, scenario: "error" });
    let game!: ReturnType<typeof useGame>;
    render(<Probe onGame={(g) => (game = g)} />);
    await act(() => game.update());
    await waitFor(() => expect(screen.getByTestId("probe").textContent).toMatch(/^error/));
  });
});

describe("mockScenarioFromUrl", () => {
  it.each([
    ["?mock=updating", "updating"],
    ["?mock=error", "error"],
    ["?mock=launcher-update", "launcher-update"],
    ["", "ready"],
    ["?mock=bogus", "ready"],
  ])("%s → %s", (search, want) => {
    expect(mockScenarioFromUrl(search)).toBe(want);
  });
});

describe("the invited player", () => {
  it("lists Beta as unlocked; it can be selected, installed and removed", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited" });
    const [main] = await core.accessStatus();
    expect(main).toMatchObject({ game: "main", selected: "live", offline: false });
    expect(main!.channels.map((c) => [c.name, c.label, c.unlocked])).toEqual([
      ["live", "Live", true],
      ["beta", "Beta", true],
    ]);
    await expect(core.takeChannelNotices()).resolves.toEqual([]);
    await core.setChannel("main", "beta");
    await expect(core.accessStatus()).resolves.toMatchObject([{ selected: "beta" }]);
    await expect(core.channelInstallInfo("main", "beta")).resolves.toMatchObject({
      installed: false,
      neededBytes: 12_400_000_000,
      freeBytes: 80_000_000_000,
      drive: "D:",
    });
    await expect(core.createChannelShortcut("main", "beta")).resolves.toMatch(/\(Beta\)\.lnk$/);
  });

  it("after Remove, Beta is not installed and its useGame is idle again", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited" });
    await core.setChannel("main", "beta");
    let game!: ReturnType<typeof useGame>;
    function BetaProbe() {
      game = useGame("main", "beta");
      return <p data-testid="beta">{game.state}</p>;
    }
    render(<BetaProbe />);
    await act(() => game.update());
    await waitFor(() => expect(screen.getByTestId("beta").textContent).toBe("ready"));
    await expect(core.channelInstallInfo("main", "beta")).resolves.toMatchObject({ installed: true });
    await act(() => core.removeChannel("main", "beta"));
    await waitFor(() => expect(screen.getByTestId("beta").textContent).toBe("idle"));
    await expect(core.channelInstallInfo("main", "beta")).resolves.toMatchObject({ installed: false, neededBytes: 12_400_000_000 });
  });

  it("is a scenario the URL and the editor can pick", () => {
    expect(MOCK_SCENARIOS).toContain("invited");
    expect(mockScenarioFromUrl("?mock=invited")).toBe("invited");
  });

  it("without it, nothing is unlocked: the launcher answers as before", async () => {
    installBrowserMock({ config: CONFIG });
    await expect(core.accessStatus()).resolves.toBeNull();
  });
});

describe("the mock's channel notice", () => {
  afterEach(() => resetChannelsForTests());

  it("mockNoticeFromUrl reads ?notice=, unknown values are undefined", () => {
    expect(mockNoticeFromUrl("?notice=unlocked")).toBe("unlocked");
    expect(mockNoticeFromUrl("?mock=invited&notice=access-ended")).toBe("access-ended");
    expect(mockNoticeFromUrl("?notice=unlock-failed")).toBe("unlock-failed");
    expect(mockNoticeFromUrl("?notice=bogus")).toBeUndefined();
    expect(mockNoticeFromUrl("")).toBeUndefined();
  });

  it("invited + unlocked: the first take returns it once; Beta stays unlocked", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited", notice: "unlocked" });
    await expect(core.takeChannelNotices()).resolves.toEqual([{ type: "unlocked", game: "main", channel: "beta", label: "Beta" }]);
    await expect(core.takeChannelNotices()).resolves.toEqual([]);
    const [main] = await core.accessStatus();
    expect(main!.channels.find((c) => c.name === "beta")?.unlocked).toBe(true);
  });

  it("invited + unlock-failed: the used-link text", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited", notice: "unlock-failed" });
    await expect(core.takeChannelNotices()).resolves.toEqual([
      { type: "unlock-failed", message: "This invite link was already used. Press the button on the invite page again." },
    ]);
  });

  it("invited + access-ended: Beta is locked and the default channel selected", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited", notice: "access-ended" });
    await core.setChannel("main", "beta");
    await expect(core.takeChannelNotices()).resolves.toEqual([
      { type: "access-ended", game: "main", channel: "beta", label: "Beta", installedBytes: 12_400_000_000 },
    ]);
    const [main] = await core.accessStatus();
    expect(main!.selected).toBe("live");
    expect(main!.channels.find((c) => c.name === "beta")?.unlocked).toBeFalsy();
  });

  it("shows Beta unlocked in UnlockedNotice", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited", notice: "unlocked" });
    render(<UnlockedNotice onInstall={() => {}} />);
    expect(await screen.findByRole("dialog")).toHaveTextContent("Beta unlocked");
  });

  it("shows AccessEndedNotice for access-ended", async () => {
    installBrowserMock({ config: CONFIG, scenario: "invited", notice: "access-ended" });
    render(<AccessEndedNotice />);
    expect(await screen.findByRole("dialog")).toHaveTextContent("Your Beta access has ended.");
  });

  it("other scenarios ignore the notice", async () => {
    installBrowserMock({ config: CONFIG, scenario: "ready", notice: "unlocked" });
    await expect(core.takeChannelNotices()).resolves.toBeNull();
    render(<UnlockedNotice onInstall={() => {}} />);
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("the launcher-update scenario", () => {
  it("finds 1.5.0, downloads it with progress, restarts after a moment, then finds nothing", async () => {
    installBrowserMock({ config: CONFIG, scenario: "launcher-update" });
    const { launcher } = await import("@ludix/sdk");
    const { relaunch } = await import("@tauri-apps/plugin-process");
    expect(await launcher.check()).toMatchObject({ available: true, version: "1.5.0" });

    const seen: { downloaded: number; total?: number }[] = [];
    expect(await launcher.install((p) => seen.push(p))).toBe(true);
    expect(seen.length).toBeGreaterThan(2);
    expect(seen[0]!.downloaded).toBe(0);
    expect(seen.at(-1)!.downloaded).toBe(seen.at(-1)!.total);

    const started = Date.now();
    await relaunch();
    expect(Date.now() - started).toBeGreaterThanOrEqual(1000);
    expect(await launcher.check()).toMatchObject({ available: false });

    // Picking the scenario again (the editor's scenario menu) finds the update again.
    const { updateBrowserMock } = await import("../src/mock/browser");
    updateBrowserMock({ scenario: "launcher-update" });
    expect(await launcher.check()).toMatchObject({ available: true });
  }, 10_000);

  it("a game update doesn't cut a launcher install short", async () => {
    installBrowserMock({ config: CONFIG, scenario: "launcher-update" });
    const { launcher } = await import("@ludix/sdk");
    const installing = launcher.install();
    let game!: ReturnType<typeof useGame>;
    render(<Probe onGame={(g) => (game = g)} />);
    await act(() => game.update());
    expect(await installing).toBe(true);
  }, 10_000);

  it("other scenarios still fail an install, so the failure can be shown", async () => {
    installBrowserMock({ config: CONFIG, scenario: "ready" });
    const { launcher } = await import("@ludix/sdk");
    await expect(launcher.install()).rejects.toMatchObject({ kind: "Network" });
  });
});
