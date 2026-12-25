import { useLayoutEffect } from "react";
import { render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { SettingsLauncher } from "../src/components/SettingsLauncher";
import { useLauncherLanguage } from "../src/hooks/useLauncherLanguage";
import type { Prefs } from "../src/core";
import { getLanguage, setLanguage, t } from "../src/i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

const mockInvoke = vi.mocked(invoke);
let saved: Prefs;

function systemLanguages(tags: string[]) {
  Object.defineProperty(window.navigator, "languages", { value: tags, configurable: true });
}

beforeEach(() => {
  saved = { gameChoices: {}, closeOnPlay: false, language: "", autostart: false, installDirs: {} };
  systemLanguages(["es-ES", "en-US"]);
  mockInvoke.mockReset();
  mockInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "plugin:ludix-launcher|prefs") return saved;
    if (cmd === "plugin:ludix-launcher|set_prefs") {
      saved = (args as { prefs: Prefs }).prefs;
      return saved;
    }
    throw new Error(`unexpected ${cmd}`);
  });
});

afterEach(() => {
  setLanguage("en");
  document.documentElement.lang = "en";
  document.documentElement.dir = "ltr";
});

const user = () => userEvent.setup({ pointerEventsCheck: 0 });

describe("the language picker", () => {
  it("offers the system default (named) first, then the four languages by their own names", async () => {
    render(<SettingsLauncher defaultLanguage="en" />);
    const picker = await screen.findByRole("combobox", { name: "Language" });
    await waitFor(() => expect(picker).toBeEnabled());
    expect(picker).toHaveTextContent("System default (Español)");
    await user().click(picker);
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual([
      "System default (Español)",
      "English",
      "עברית",
      "Español",
      "Português (Brasil)",
    ]);
  });

  it("picking a language stores it and switches the launcher at once", async () => {
    render(<SettingsLauncher defaultLanguage="en" />);
    const picker = await screen.findByRole("combobox", { name: "Language" });
    await waitFor(() => expect(picker).toBeEnabled());
    await user().click(picker);
    await user().click(screen.getByRole("option", { name: "עברית" }));
    await waitFor(() => expect(saved.language).toBe("he"));
    expect(getLanguage()).toBe("he");
    expect(document.documentElement.dir).toBe("rtl");
    expect(document.documentElement.lang).toBe("he");
  });

  it("shows the language a stored choice means, as the launcher does", async () => {
    saved.language = "es-MX";
    render(<SettingsLauncher defaultLanguage="en" />);
    const picker = await screen.findByRole("combobox");
    await waitFor(() => expect(picker).toHaveTextContent(/^Español$/));
  });

  it("picking the system default stores an empty choice and follows the system", async () => {
    saved.language = "he";
    setLanguage("he");
    render(<SettingsLauncher defaultLanguage="en" />);
    const picker = await screen.findByRole("combobox");
    await waitFor(() => expect(picker).toBeEnabled());
    await user().click(picker);
    await user().click(screen.getByRole("option", { name: t("launcher.systemDefault", { language: "Español" }) }));
    await waitFor(() => expect(saved.language).toBe(""));
    expect(getLanguage()).toBe("es");
    expect(document.documentElement.dir).toBe("ltr");
  });
});

describe("useLauncherLanguage", () => {
  it("applies the stored choice once the prefs load", async () => {
    saved.language = "he";
    renderHook(() => useLauncherLanguage("en"));
    await waitFor(() => expect(getLanguage()).toBe("he"));
    expect(document.documentElement.dir).toBe("rtl");
  });

  it("without a stored choice, the system language; with an unknown one, the customer's fallback", async () => {
    systemLanguages(["fr-FR"]);
    const { result } = renderHook(() => useLauncherLanguage("pt-BR"));
    await waitFor(() => expect(mockInvoke).toHaveBeenCalled());
    await waitFor(() => expect(result.current).toBe("pt-BR"));
    expect(document.documentElement.lang).toBe("pt-BR");
  });
});

describe("useLauncherLanguage with text overrides", () => {
  it("shows the customer's texts, and the built-in ones again without them", async () => {
    const { rerender } = renderHook(({ o }: { o?: unknown }) => useLauncherLanguage("en", o), {
      initialProps: { o: { es: { "play.ready": "ENTRAR" } } as unknown }, // the system language is Spanish
    });
    await waitFor(() => expect(t("play.ready")).toBe("ENTRAR"));
    rerender({ o: undefined });
    await waitFor(() => expect(t("play.ready")).toBe("JUGAR"));
  });
});

describe("one fallback", () => {
  it("the picker uses the fallback the root hook was given, without a second prop", async () => {
    systemLanguages(["fr-FR"]);
    renderHook(() => useLauncherLanguage("he"));
    render(<SettingsLauncher />);
    const picker = await screen.findByRole("combobox", { name: t("launcher.language") });
    await waitFor(() => expect(picker).toHaveTextContent("עברית"));
  });

  it("the language is set before paint, so the first frame is already right to left", () => {
    systemLanguages(["he-IL"]);
    let dirAtLayout = "";
    function Probe() {
      useLayoutEffect(() => {
        dirAtLayout = document.documentElement.dir;
      });
      return null;
    }
    function Root() {
      useLauncherLanguage("en");
      return null;
    }
    render(<><Root /><Probe /></>);
    expect(dirAtLayout).toBe("rtl");
  });
});
