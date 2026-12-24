import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { launcher } from "@ludix/sdk";
import { relaunch } from "@tauri-apps/plugin-process";
import { useLauncherUpdate, type LauncherUpdateController } from "../src/hooks/useLauncherUpdate";
import { LauncherUpdateDialog } from "../src/components/LauncherUpdateDialog";
import { LauncherUpdateNotice } from "../src/components/LauncherUpdateNotice";
import { setLanguage } from "../src/i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn(async () => {}) }));
vi.mock("@ludix/sdk", async (orig) => {
  const real = await orig<typeof import("@ludix/sdk")>();
  return { ...real, launcher: { check: vi.fn(), install: vi.fn() } };
});

const update = { available: true, version: "1.5.0" } as unknown as Awaited<ReturnType<typeof launcher.check>>;

beforeEach(() => {
  vi.mocked(launcher.check).mockReset();
  vi.mocked(launcher.install).mockReset();
  vi.mocked(relaunch).mockReset();
  vi.mocked(relaunch).mockImplementation(async () => {});
});
afterEach(() => setLanguage("en"));

describe("useLauncherUpdate in prompt mode", () => {
  it("asks instead of installing, and the game waits until the player picks", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    const { result } = renderHook(() => useLauncherUpdate({ mode: "prompt" }));
    await waitFor(() => expect(result.current.checked).toBe(true));
    expect(result.current.prompting).toBe(true);
    expect(result.current.settled).toBe(false);
    expect(launcher.install).not.toHaveBeenCalled();
  });

  it("Later lets the game go ahead and keeps the update available", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    const { result } = renderHook(() => useLauncherUpdate({ mode: "prompt" }));
    await waitFor(() => expect(result.current.prompting).toBe(true));
    act(() => result.current.later!());
    expect(result.current.prompting).toBe(false);
    expect(result.current.deferred).toBe(true);
    expect(result.current.settled).toBe(true);
    expect(result.current.available?.version).toBe("1.5.0");
    expect(launcher.install).not.toHaveBeenCalled();
  });

  it("with no update it settles at once and never asks", async () => {
    vi.mocked(launcher.check).mockResolvedValue({ available: false } as never);
    const { result } = renderHook(() => useLauncherUpdate({ mode: "prompt" }));
    await waitFor(() => expect(result.current.settled).toBe(true));
    expect(result.current.prompting).toBe(false);
  });

  it("Update now: installs, says it is restarting, then relaunches; never settled on the way", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    let finish!: (v: boolean) => void;
    vi.mocked(launcher.install).mockReturnValue(new Promise((r) => (finish = r)));
    let restart!: () => void;
    vi.mocked(relaunch).mockReturnValue(new Promise((r) => (restart = r)));
    const seen: boolean[] = [];
    const { result } = renderHook(() => {
      const c = useLauncherUpdate({ mode: "prompt" });
      seen.push(c.settled);
      return c;
    });
    await waitFor(() => expect(result.current.prompting).toBe(true));
    act(() => {
      void result.current.install();
    });
    await waitFor(() => expect(result.current.installing).toBe(true));
    expect(result.current.restarting).toBe(false);
    await act(async () => finish(true));
    await waitFor(() => expect(result.current.restarting).toBe(true));
    expect(relaunch).toHaveBeenCalledOnce();
    expect(seen.every((s) => !s)).toBe(true);
    await act(async () => restart());
  });

  it("Windows: says it is restarting on the plugin's installing event, before the installer closes the window", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    let progress!: (p: { downloaded: number; total?: number; installing?: boolean }) => void;
    // The Windows installer ends the process: install() never resolves.
    vi.mocked(launcher.install).mockImplementation((onProgress) => {
      progress = onProgress!;
      return new Promise(() => {});
    });
    function Page() {
      const u = useLauncherUpdate({ mode: "prompt" });
      return <LauncherUpdateDialog update={u} />;
    }
    render(<Page />);
    await userEvent.click(await screen.findByRole("button", { name: "Update now" }));
    act(() => progress({ downloaded: 50, total: 100 }));
    expect(screen.getByText("Downloading the update…")).toBeInTheDocument();
    expect(screen.queryByText("Restarting the launcher…")).toBeNull();
    act(() => progress({ downloaded: 100, total: 100, installing: true }));
    expect(screen.getAllByText("Restarting the launcher…").length).toBeGreaterThan(0);
    expect(relaunch).not.toHaveBeenCalled();
  });

  it("an install refused after the installing event stops saying it is restarting", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    vi.mocked(launcher.install).mockImplementation(async (onProgress) => {
      onProgress!({ downloaded: 100, total: 100, installing: true });
      throw { kind: "Busy", message: "a game update is in progress; retry when it finishes" };
    });
    const { result } = renderHook(() => useLauncherUpdate({ mode: "prompt" }));
    await waitFor(() => expect(result.current.prompting).toBe(true));
    await act(() => result.current.install());
    expect(result.current.restarting).toBe(false);
    expect(result.current.installFailed).toBe(true);
    expect(relaunch).not.toHaveBeenCalled();
  });

  it("a failed install keeps asking (Retry or Later) and the game still waits", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    vi.mocked(launcher.install).mockRejectedValueOnce({ kind: "Network", message: "offline" });
    const { result } = renderHook(() => useLauncherUpdate({ mode: "prompt" }));
    await waitFor(() => expect(result.current.prompting).toBe(true));
    await act(() => result.current.install());
    expect(result.current.installFailed).toBe(true);
    expect(result.current.prompting).toBe(true);
    expect(result.current.settled).toBe(false);
    act(() => result.current.later!());
    expect(result.current.settled).toBe(true);
  });

  it("mode wins over autoInstall; mode auto installs like autoInstall", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    vi.mocked(launcher.install).mockReturnValue(new Promise(() => {}));
    const prompt = renderHook(() => useLauncherUpdate({ mode: "prompt", autoInstall: true }));
    await waitFor(() => expect(prompt.result.current.prompting).toBe(true));
    expect(launcher.install).not.toHaveBeenCalled();
    const auto = renderHook(() => useLauncherUpdate({ mode: "auto" }));
    await waitFor(() => expect(auto.result.current.installing).toBe(true));
    expect(auto.result.current.prompting).toBe(false);
  });
});

function controller(over: Partial<LauncherUpdateController> = {}): LauncherUpdateController {
  return {
    available: update,
    checked: true,
    installing: false,
    restarting: false,
    prompting: true,
    deferred: false,
    settled: false,
    installFailed: false,
    install: vi.fn(async () => {}),
    later: vi.fn(),
    ...over,
  };
}

describe("LauncherUpdateDialog", () => {
  it("shows nothing unless asking or installing", () => {
    render(<LauncherUpdateDialog update={controller({ prompting: false })} />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("asks: the version, a big Update now and Later", async () => {
    const c = controller();
    render(<LauncherUpdateDialog update={c} />);
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveTextContent("A new launcher version is ready");
    expect(dialog).toHaveTextContent("1.5.0");
    await userEvent.click(screen.getByRole("button", { name: "Update now" }));
    expect(c.install).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole("button", { name: "Later" }));
    expect(c.later).toHaveBeenCalled();
  });

  it("Esc is Later", async () => {
    const c = controller();
    render(<LauncherUpdateDialog update={c} />);
    await userEvent.keyboard("{Escape}");
    expect(c.later).toHaveBeenCalled();
  });

  it("while the game is busy, Update now waits and says why; Later still works", () => {
    render(<LauncherUpdateDialog update={controller()} busy />);
    expect(screen.getByRole("button", { name: "Update now" })).toBeDisabled();
    expect(screen.getByText(/once the game is closed/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Later" })).toBeEnabled();
  });

  it("installing: the download's progress, and nothing closes it", async () => {
    const c = controller({ installing: true, progress: { downloaded: 25, total: 100 } });
    render(<LauncherUpdateDialog update={c} />);
    expect(screen.getByRole("dialog")).toHaveTextContent("Downloading the update…");
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "25");
    expect(screen.queryByRole("button")).toBeNull();
    await userEvent.keyboard("{Escape}");
    expect(c.later).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("restarting: says so, with a full bar", () => {
    render(<LauncherUpdateDialog update={controller({ installing: true, restarting: true })} />);
    expect(screen.getByRole("dialog")).toHaveTextContent("Restarting the launcher…");
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "100");
  });

  it("is up while an auto-mode install runs, so the restart doesn't look like a crash", () => {
    render(<LauncherUpdateDialog update={controller({ prompting: false, installing: true })} />);
    expect(screen.getByRole("dialog")).toHaveTextContent("Downloading the update…");
  });

  it("after a failed install: a plain line, Retry and Later; no technical detail", async () => {
    const c = controller({
      installFailed: true,
      error: { kind: "BadSignature", message: "signature mismatch at offset 42" } as never,
    });
    render(<LauncherUpdateDialog update={c} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Launcher update failed");
    expect(screen.getByRole("dialog")).not.toHaveTextContent(/signature|offset/);
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(c.install).toHaveBeenCalledOnce();
  });

  it("speaks the player's language, right to left in Hebrew", () => {
    setLanguage("he");
    render(<LauncherUpdateDialog update={controller()} />);
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveAttribute("dir", "rtl");
    expect(screen.getByRole("button", { name: "עדכן עכשיו" })).toBeInTheDocument();
  });

  it.each(["es", "pt-BR", "de", "fr", "pl", "tr", "ru"] as const)("has its text in %s", (lang) => {
    setLanguage(lang);
    render(<LauncherUpdateDialog update={controller()} />);
    expect(screen.getByRole("dialog").textContent).not.toMatch(/selfUpdate\.|Update now/);
  });
});

describe("LauncherUpdateNotice after Later", () => {
  it("offers Update now on the status line", async () => {
    const c = controller({ prompting: false, deferred: true, settled: true });
    render(<LauncherUpdateNotice launcher={c} />);
    expect(screen.getByRole("status")).toHaveTextContent("Launcher 1.5.0 is ready");
    await userEvent.click(screen.getByRole("button", { name: "Update now" }));
    expect(c.install).toHaveBeenCalledOnce();
  });

  it("waits while the game is busy", () => {
    render(<LauncherUpdateNotice launcher={controller({ prompting: false, deferred: true })} retryDisabled />);
    expect(screen.getByRole("button", { name: "Update now" })).toBeDisabled();
  });

  it("says nothing about an update nobody deferred (manual mode keeps its old quiet line)", () => {
    const { container } = render(<LauncherUpdateNotice launcher={controller({ prompting: false })} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("LauncherUpdateDialog without a version", () => {
  it("leaves the version out instead of an empty one", () => {
    render(<LauncherUpdateDialog update={controller({ available: undefined, prompting: false, installing: true })} />);
    const text = screen.getByRole("dialog").textContent ?? "";
    expect(text).toContain("Updating takes a moment");
    expect(text).not.toMatch(/Version\s+is/);
  });

  it("names the progress bar after what it shows", () => {
    render(<LauncherUpdateDialog update={controller({ installing: true, restarting: true })} />);
    expect(screen.getByRole("progressbar", { name: "Restarting the launcher…" })).toBeInTheDocument();
  });
});

describe("ProgressLine's launcher notice", () => {
  const deferred = () => controller({ prompting: false, deferred: true, settled: true });

  it("Update now is enabled while this game is idle", async () => {
    const { ProgressLine } = await import("../src/components/ProgressLine");
    const { fakeGame } = await import("./fakes");
    render(<ProgressLine game={fakeGame({ state: "ready" })} update={deferred()} />);
    expect(screen.getByRole("button", { name: "Update now" })).toBeEnabled();
  });

  it.each(["updating", "running"] as const)("waits while this game is %s", async (state) => {
    const { ProgressLine } = await import("../src/components/ProgressLine");
    const { fakeGame } = await import("./fakes");
    render(<ProgressLine game={fakeGame({ state })} update={deferred()} />);
    expect(screen.getByRole("button", { name: "Update now" })).toBeDisabled();
  });

  it("waits while something else is busy (another game updating)", async () => {
    const { ProgressLine } = await import("../src/components/ProgressLine");
    const { fakeGame } = await import("./fakes");
    render(<ProgressLine game={fakeGame({ state: "ready" })} update={deferred()} busy />);
    expect(screen.getByRole("button", { name: "Update now" })).toBeDisabled();
  });
});
