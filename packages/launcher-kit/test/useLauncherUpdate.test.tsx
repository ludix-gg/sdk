import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { launcher, LudixError } from "@ludix/sdk";
import { relaunch } from "@tauri-apps/plugin-process";
import { useLauncherUpdate, type LauncherUpdateController } from "../src/hooks/useLauncherUpdate";
import { LauncherUpdateNotice } from "../src/components/LauncherUpdateNotice";
import { PlayButton } from "../src/components/PlayButton";
import { fakeGame } from "./fakes";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn(async () => {}) }));
vi.mock("@ludix/sdk", async (orig) => {
  const real = await orig<typeof import("@ludix/sdk")>();
  return { ...real, launcher: { check: vi.fn(), install: vi.fn() } };
});

const update = { available: true, version: "1.0.1" } as unknown as Awaited<ReturnType<typeof launcher.check>>;

beforeEach(() => {
  vi.mocked(launcher.check).mockReset();
  vi.mocked(launcher.install).mockReset();
  vi.mocked(relaunch).mockClear();
});

describe("useLauncherUpdate", () => {
  it("settles at once when there is no update", async () => {
    vi.mocked(launcher.check).mockResolvedValue({ available: false } as never);
    const { result } = renderHook(() => useLauncherUpdate({ autoInstall: true }));
    await waitFor(() => expect(result.current.settled).toBe(true));
    expect(result.current.installFailed).toBe(false);
    expect(launcher.install).not.toHaveBeenCalled();
  });

  it("is never settled between finding an update and installing it", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    vi.mocked(launcher.install).mockReturnValue(new Promise(() => {})); // installing forever
    const seen: boolean[] = [];
    const { result } = renderHook(() => {
      const c = useLauncherUpdate({ autoInstall: true });
      seen.push(c.settled);
      return c;
    });
    await waitFor(() => expect(result.current.installing).toBe(true));
    expect(result.current.checked).toBe(true);
    expect(seen.every((s) => !s)).toBe(true);
  });

  it("settles after a failed install, with the error, and retries on install()", async () => {
    vi.mocked(launcher.check).mockResolvedValue(update);
    vi.mocked(launcher.install).mockRejectedValueOnce({ kind: "BadSignature", message: "bad .sig" });
    const { result } = renderHook(() => useLauncherUpdate({ autoInstall: true }));
    await waitFor(() => expect(result.current.settled).toBe(true));
    expect(result.current.installFailed).toBe(true);
    expect(result.current.error).toBeInstanceOf(LudixError);
    expect(result.current.error?.kind).toBe("BadSignature");
    expect(relaunch).not.toHaveBeenCalled();

    vi.mocked(launcher.install).mockResolvedValueOnce(true);
    await act(() => result.current.install());
    expect(launcher.install).toHaveBeenCalledTimes(2);
    expect(relaunch).toHaveBeenCalledOnce();
    expect(result.current.installFailed).toBe(false);
  });

  it("settles after a failed check", async () => {
    vi.mocked(launcher.check).mockRejectedValue({ kind: "Network", message: "offline" });
    const { result } = renderHook(() => useLauncherUpdate({ autoInstall: true }));
    await waitFor(() => expect(result.current.settled).toBe(true));
    expect(result.current.installFailed).toBe(false);
    expect(result.current.error?.kind).toBe("Network");
  });
});

function controller(over: Partial<LauncherUpdateController> = {}): LauncherUpdateController {
  return {
    checked: true,
    installing: false,
    settled: true,
    installFailed: false,
    install: vi.fn(async () => {}),
    ...over,
  };
}

describe("LauncherUpdateNotice", () => {
  it("shows nothing when there is nothing to say", () => {
    const { container } = render(<LauncherUpdateNotice launcher={controller()} />);
    expect(container).toBeEmptyDOMElement();
  });

  it("shows the version being installed", () => {
    render(<LauncherUpdateNotice launcher={controller({ installing: true, settled: false, available: update })} />);
    expect(screen.getByRole("status")).toHaveTextContent("Updating the launcher to 1.0.1…");
  });

  it("offers a retry after a failed install", async () => {
    const c = controller({ installFailed: true, error: new LudixError("Network", "dropped") });
    render(<LauncherUpdateNotice launcher={c} />);
    expect(screen.getByRole("status")).toHaveTextContent("Launcher update failed");
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(c.install).toHaveBeenCalledOnce();
  });

  it("can disable the retry", () => {
    render(<LauncherUpdateNotice launcher={controller({ installFailed: true })} retryDisabled />);
    expect(screen.getByRole("button", { name: "Retry" })).toBeDisabled();
  });
});

describe("PlayButton disabled", () => {
  it("is disabled and inert while disabled, whatever the state", async () => {
    const game = fakeGame({ state: "idle" });
    render(<PlayButton game={game} disabled />);
    const b = screen.getByRole("button", { name: "UPDATE" });
    expect(b).toBeDisabled();
    await userEvent.click(b);
    expect(game.update).not.toHaveBeenCalled();
  });
});
