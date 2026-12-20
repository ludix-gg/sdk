import { render, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { Splash } from "../src/components/Splash";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

const calls = () => vi.mocked(invoke).mock.calls.map((c) => c[0]);

function answer(native: boolean | "fails") {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    if (cmd === "plugin:ludix-launcher|splash_state") {
      if (native === "fails") throw { kind: "Internal", message: "no core" };
      return { native };
    }
    return null;
  });
}

beforeEach(() => vi.mocked(invoke).mockReset());

describe("Splash with the core's native splash", () => {
  it("renders nothing and tells the core only once the launcher is ready", async () => {
    answer(true);
    const { container, rerender } = render(<Splash image="/splash.webp" minMs={0} ready={false} />);
    await waitFor(() => expect(container.querySelector("[data-splash]")).toBeNull());
    expect(calls()).not.toContain("plugin:ludix-launcher|app_ready");
    rerender(<Splash image="/splash.webp" minMs={0} ready />);
    await waitFor(() => expect(calls()).toContain("plugin:ludix-launcher|app_ready"));
    expect(calls().filter((c) => c === "plugin:ludix-launcher|app_ready")).toHaveLength(1);
  });

  it("tells the core even when the page has no picture of its own", async () => {
    answer(true);
    render(<Splash image={undefined} ready />);
    await waitFor(() => expect(calls()).toContain("plugin:ludix-launcher|app_ready"));
  });

  it("without one, shows the page's own splash and never calls app_ready", async () => {
    answer(false);
    const { container } = render(<Splash image="/splash.webp" minMs={5000} ready />);
    await waitFor(() => expect(calls()).toContain("plugin:ludix-launcher|splash_state"));
    expect(container.querySelector("[data-splash]")).not.toBeNull();
    expect(calls()).not.toContain("plugin:ludix-launcher|app_ready");
  });

  it("outside the launcher (the call fails) it is the page's own splash", async () => {
    answer("fails");
    const { container } = render(<Splash image="/splash.webp" minMs={5000} ready={false} />);
    await waitFor(() => expect(calls()).toContain("plugin:ludix-launcher|splash_state"));
    expect(container.querySelector("[data-splash]")).not.toBeNull();
  });
});
