import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsLauncher } from "../src/components/SettingsLauncher";
import type { Prefs } from "../src/core";
import flags from "../src/flag-data/flags.json";
import { flagUrl, registerFlags } from "../src/flags";
import { formatCount } from "../src/format";
import { useLauncherLanguage } from "../src/hooks/useLauncherLanguage";
import {
  configureLanguages, getLanguage, languagesOf, LANGUAGES, languagesSpec, matchLanguage, offeredLanguages, resolveLanguage, setLanguage,
  setTextOverrides, t, type LanguagesValue,
} from "../src/i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

const nl = { id: "nl", name: "Nederlands", dir: "ltr" } as const;
const ar = { id: "ar", name: "العربية", dir: "rtl", flag: null } as const;
const VALUE: LanguagesValue = { offered: [nl, { id: "en" }, ar], fallback: "ar" };

let saved: Prefs;
const system = (tags: string[]) => Object.defineProperty(window.navigator, "languages", { value: tags, configurable: true });

beforeEach(() => {
  saved = { gameChoices: {}, closeOnPlay: false, language: "", autostart: false, installDirs: {} };
  system(["nl-BE"]);
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "plugin:ludix-launcher|prefs") return saved;
    if (cmd === "plugin:ludix-launcher|set_prefs") return (saved = (args as { prefs: Prefs }).prefs);
    return undefined;
  });
});
afterEach(() => {
  configureLanguages(undefined);
  setTextOverrides({});
  setLanguage("en");
  document.documentElement.lang = "en";
  document.documentElement.dir = "ltr";
});

describe("languagesOf", () => {
  it("is the ready-made languages without a value, or with one that breaks a rule", () => {
    expect(languagesOf(undefined)).toBe(LANGUAGES);
    expect(languagesOf({ offered: [], fallback: "en" })).toBe(LANGUAGES);
  });

  it("fills in what a ready-made language leaves out, and takes the customer's name and direction over the built-in ones", () => {
    expect(languagesOf({ offered: [{ id: "he" }, { id: "en", name: "Inglish", dir: "rtl", flag: "gb" }], fallback: "he" })).toEqual([
      { id: "he", label: "עברית", dir: "rtl", locale: "he-IL", flag: "il" },
      { id: "en", label: "Inglish", dir: "rtl", locale: "en-US", flag: "gb" },
    ]);
  });

  it("uses a known language's default flag, none for null, and English numbers for a tag Intl can't read", () => {
    const own = languagesOf({ offered: [nl, ar, { id: "x_1", name: "Elvish", dir: "ltr" }], fallback: "nl" });
    expect(own.map((l) => [l.flag, l.locale])).toEqual([["nl", "nl"], [null, "ar"], [null, "en-US"]]);
  });
});

describe("matchLanguage", () => {
  const ids = (...x: string[]) => x.map((id) => ({ id }));
  it.each([
    ["fr-CA", ids("en", "fr"), "fr"],
    ["iw", ids("he"), "he"],
    ["pt-PT", ids("pt-BR"), "pt-BR"],
    ["pt-PT", ids("pt-BR", "pt"), "pt"],
    ["es-MX", ids("es", "es-MX"), "es-MX"],
    ["zh-TW", ids("zh-Hans", "zh-Hant"), "zh-Hant"],
    ["zh-CN", ids("zh-Hant", "zh-Hans"), "zh-Hans"],
    ["no", ids("nb"), "nb"],
    ["EN", ids("en"), "en"],
    ["de", ids("en", "fr"), undefined],
    ["", ids("en"), undefined],
  ])("%s", (tag, offered, want) => expect(matchLanguage(tag, offered)).toBe(want));
});

describe("resolveLanguage with a customer's list", () => {
  beforeEach(() => configureLanguages(VALUE));

  it("skips a stored choice, a system language and a fallback that are not offered", () => {
    expect(resolveLanguage("he", ["es", "nl-NL"], "ar")).toBe("nl");
    expect(resolveLanguage("he", ["es"], "ar")).toBe("ar");
    expect(resolveLanguage("he", ["es"], "pt-BR")).toBe("nl"); // the first offered
  });
});

describe("text in a customer's language", () => {
  it("is the customer's, else English", () => {
    setTextOverrides({ nl: { "play.ready": "SPELEN" } });
    setLanguage("nl");
    expect(t("play.ready")).toBe("SPELEN");
    expect(t("play.running")).toBe("RUNNING");
  });

  it("the customer's text wins in a language that is also ready-made; the rest is the ready-made text", () => {
    configureLanguages({ offered: [{ id: "es", name: "Castellano", dir: "ltr" }], fallback: "es" });
    setTextOverrides({ es: { "play.ready": "ENTRAR" } });
    setLanguage("es");
    expect(offeredLanguages()[0]!.label).toBe("Castellano");
    expect(t("play.ready")).toBe("ENTRAR");
    expect(t("launcher.language")).toBe("Idioma");
  });

  it("a tag that names something of an object is just a language", () => {
    configureLanguages({ offered: [{ id: "constructor", name: "Odd", dir: "ltr" }], fallback: "constructor" });
    setLanguage("constructor");
    expect(t("play.ready")).toBe("PLAY");
  });

  it("formats numbers the language's way, with Latin digits", () => {
    configureLanguages(VALUE);
    setLanguage("nl");
    expect(formatCount(1204)).toBe("1.204");
  });
});

describe("useLauncherLanguage with a languages value", () => {
  it("offers its languages and falls back to its fallback, not the template's", async () => {
    system(["ja"]);
    const { rerender } = renderHook(({ v }: { v?: LanguagesValue }) => useLauncherLanguage("es", undefined, v), { initialProps: { v: VALUE as LanguagesValue | undefined } });
    await waitFor(() => expect(getLanguage()).toBe("ar"));
    expect(document.documentElement.dir).toBe("rtl");
    // The language on screen is taken off the list, then the whole value.
    rerender({ v: { offered: [nl], fallback: "nl" } });
    expect(getLanguage()).toBe("nl");
    expect(document.documentElement.dir).toBe("ltr");
    rerender({ v: undefined });
    expect(getLanguage()).toBe("es");
    expect(offeredLanguages()).toBe(LANGUAGES);
  });
});

describe("the picker with a customer's list", () => {
  const user = () => userEvent.setup({ pointerEventsCheck: 0 });
  const open = async () => {
    const picker = await screen.findByRole("combobox", { name: "Language" });
    await waitFor(() => expect(picker).toBeEnabled());
    await user().click(picker);
    return screen.getAllByRole("option");
  };

  it("lists the offered languages in the customer's order, without flags unless turned on", async () => {
    registerFlags(flags);
    configureLanguages(VALUE);
    render(<SettingsLauncher />);
    const options = await open();
    expect(options.slice(1).map((o) => o.textContent)).toEqual(["Nederlands", "English", "العربية"]);
    expect(options.some((o) => o.querySelector("img"))).toBe(false);
  });

  it("with flags on, shows a decorative flag before the name, and only the name for a language without one", async () => {
    registerFlags(flags);
    configureLanguages({ ...VALUE, flags: true });
    render(<SettingsLauncher />);
    await open();
    const dutch = screen.getByRole("option", { name: "Nederlands" });
    expect(dutch.querySelector("img")).toHaveAttribute("src", flagUrl("nl"));
    expect(screen.getByRole("option", { name: "العربية" }).querySelector("img")).toBeNull();
  });

  it("shows markup in a name as typed", async () => {
    configureLanguages({ offered: [{ id: "en" }, { ...nl, name: "<b>Dutch</b>" }], fallback: "en" });
    render(<SettingsLauncher />);
    await open();
    expect(screen.getByRole("option", { name: "<b>Dutch</b>" }).querySelector("b")).toBeNull();
  });

  it("is left out when only one language is offered", async () => {
    configureLanguages({ offered: [nl], fallback: "nl" });
    render(<SettingsLauncher />);
    await screen.findAllByRole("switch");
    expect(screen.queryByRole("combobox")).toBeNull();
    act(() => configureLanguages(undefined));
    expect(screen.getByRole("combobox")).toBeInTheDocument();
  });
});

describe("flags.json", () => {
  it("has a safe picture for every flag code", () => {
    expect(Object.keys(flags)).toEqual(languagesSpec().flags);
    for (const svg of Object.values(flags)) expect(svg).toMatch(/^<svg [^]*<\/svg>$/);
    expect(Object.values(flags).filter((s) => /<script|<foreignObject|\son\w+=|https?:(?!\/\/www\.w3\.org)/i.test(s))).toEqual([]);
  });
});
