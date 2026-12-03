import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { SettingsModal } from "../src/components/SettingsModal";
import { SettingsGame } from "../src/components/SettingsGame";
import { textError } from "../src/components/LaunchOptionField";
import type { LaunchOption, Prefs } from "../src/core";
import { fakeConfig, fakeGame } from "./fakes";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@ludix/sdk", async (orig) => ({
  ...(await orig<typeof import("@ludix/sdk")>()),
  games: vi.fn(async () => [
    { id: "main", project: "p", channel: "stable", installDir: "C:\\Games\\MyGame", launchable: true, allowExtraArgs: true },
  ]),
}));

const mockInvoke = vi.mocked(invoke);
let saved: Prefs;

beforeEach(() => {
  saved = { gameChoices: {}, closeOnPlay: false, language: "", autostart: false, installDirs: {} };
  mockInvoke.mockReset();
  mockInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "plugin:ludix-launcher|prefs") return saved;
    if (cmd === "plugin:ludix-launcher|set_prefs") {
      saved = (args as { prefs: Prefs }).prefs;
      return saved;
    }
    if (cmd === "plugin:ludix-launcher|set_install_dir") {
      const { gameId, path } = args as { gameId: string; path: string };
      return { id: gameId, project: "p", channel: "stable", installDir: path, launchable: true, allowExtraArgs: true };
    }
    throw new Error(`unexpected ${cmd}`);
  });
});

const user = () => userEvent.setup({ pointerEventsCheck: 0 });

function Harness() {
  const [open, setOpen] = useState(true);
  return (
    <>
      <span>{open ? "is-open" : "is-closed"}</span>
      <SettingsModal open={open} onOpenChange={setOpen} config={fakeConfig()} game={fakeGame()} />
    </>
  );
}

function calls(cmd: string) {
  return mockInvoke.mock.calls.filter(([c]) => c === `plugin:ludix-launcher|${cmd}`);
}

describe("SettingsModal", () => {
  it("shows the Game, Launcher and About sections; About credits Ludix", async () => {
    render(<Harness />);
    const dialog = await screen.findByRole("dialog");
    for (const s of ["Game", "Launcher", "About"]) {
      expect(screen.getByRole("tab", { name: s })).toBeInTheDocument();
    }
    expect(dialog).toHaveTextContent("Install folder");
    await user().click(screen.getByRole("tab", { name: "Launcher" }));
    expect(await screen.findByRole("switch", { name: /Close the launcher on Play/ })).toBeInTheDocument();
    await user().click(screen.getByRole("tab", { name: "About" }));
    expect(await screen.findByText("Powered by Ludix")).toBeInTheDocument();
    expect(screen.getByText("1.4.0")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Discord" })).toBeInTheDocument();
    await user().click(screen.getByRole("link", { name: "Powered by Ludix" }));
    expect(calls("open_url")[0]![1]).toEqual({ url: "https://ludix.gg/" });
  });

  it("closes on Esc", async () => {
    render(<Harness />);
    await screen.findByRole("dialog");
    await user().keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("is-closed")).toBeInTheDocument();
  });

  it("closes on a click outside", async () => {
    render(<Harness />);
    await screen.findByRole("dialog");
    await user().click(screen.getByTestId("dialog-backdrop"));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("closes with the close button", async () => {
    render(<Harness />);
    await screen.findByRole("dialog");
    await user().click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });
});

const options: LaunchOption[] = [
  { kind: "checkbox", id: "windowed", label: "Windowed", argsOn: ["-windowed"], default: false },
  {
    kind: "select",
    id: "quality",
    label: "Quality",
    choices: [
      { id: "low", label: "Low", args: [] },
      { id: "high", label: "High", args: ["-high"] },
    ],
    default: "low",
  },
  {
    kind: "text",
    id: "nick",
    label: "Nickname",
    argTemplate: ["-name={value}"],
    pattern: "[a-z]+",
    maxLength: 12,
    default: "",
  },
];

describe("SettingsGame", () => {
  it("renders one control per launch option and the install folder", async () => {
    render(<SettingsGame config={fakeConfig({ launchOptions: options })} game={fakeGame()} />);
    expect(await screen.findByRole("switch", { name: "Windowed" })).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Quality" })).toHaveTextContent("Low");
    expect(screen.getByRole("textbox", { name: "Nickname" })).toBeInTheDocument();
    expect(await screen.findByText("C:\\Games\\MyGame")).toBeInTheDocument();
  });

  it("saves a checkbox through set_prefs", async () => {
    render(<SettingsGame config={fakeConfig({ launchOptions: options })} game={fakeGame()} />);
    const sw = await screen.findByRole("switch", { name: "Windowed" });
    await waitFor(() => expect(sw).toBeEnabled());
    await user().click(sw);
    await waitFor(() => expect(calls("set_prefs")).toHaveLength(1));
    expect(calls("set_prefs")[0]![1]).toEqual({
      prefs: expect.objectContaining({ gameChoices: { main: { windowed: true } } }),
    });
    await waitFor(() => expect(sw).toHaveAttribute("aria-checked", "true"));
  });

  it("saves a valid text value on blur", async () => {
    render(<SettingsGame config={fakeConfig({ launchOptions: options })} game={fakeGame()} />);
    const box = await screen.findByRole("textbox", { name: "Nickname" });
    await waitFor(() => expect(box).toBeEnabled());
    await user().type(box, "neo");
    await user().tab();
    await waitFor(() => expect(calls("set_prefs")).toHaveLength(1));
    expect(calls("set_prefs")[0]![1]).toEqual({
      prefs: expect.objectContaining({ gameChoices: { main: { nick: "neo" } } }),
    });
  });

  it("shows an inline error for a text value failing its pattern, and does not save it", async () => {
    render(<SettingsGame config={fakeConfig({ launchOptions: options })} game={fakeGame()} />);
    const box = await screen.findByRole("textbox", { name: "Nickname" });
    await waitFor(() => expect(box).toBeEnabled());
    await user().type(box, "Bad 1");
    await user().tab();
    expect(await screen.findByRole("alert")).toHaveTextContent("Not a valid value");
    expect(box).toHaveAttribute("aria-invalid", "true");
    expect(calls("set_prefs")).toHaveLength(0);
  });

  it("shows the core's rejection inline", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "plugin:ludix-launcher|prefs") return saved;
      throw { kind: "Invalid", message: "choice rejected" };
    });
    render(<SettingsGame config={fakeConfig({ launchOptions: options })} game={fakeGame()} />);
    const sw = await screen.findByRole("switch", { name: "Windowed" });
    await waitFor(() => expect(sw).toBeEnabled());
    await user().click(sw);
    expect(await screen.findByRole("alert")).toHaveTextContent("choice rejected");
    expect(sw).toHaveAttribute("aria-checked", "false");
  });

  it("shows a game's own launch options and saves its choices under that game", async () => {
    saved = { ...saved, gameChoices: { main: { windowed: true } } };
    const config = fakeConfig({
      games: [{ id: "main" }, { id: "vega" }],
      gameLaunchOptions: { vega: [options[0]!], main: [options[1]!] },
    });
    render(<SettingsGame config={config} game={fakeGame({ id: "vega" })} />);
    const sw = await screen.findByRole("switch", { name: "Windowed" });
    expect(screen.queryByRole("combobox", { name: "Quality" })).not.toBeInTheDocument();
    await waitFor(() => expect(sw).toBeEnabled());
    // main's saved choice is not vega's.
    expect(sw).toHaveAttribute("aria-checked", "false");
    await user().click(sw);
    await waitFor(() => expect(calls("set_prefs")).toHaveLength(1));
    expect(calls("set_prefs")[0]![1]).toEqual({
      prefs: expect.objectContaining({ gameChoices: { main: { windowed: true }, vega: { windowed: true } } }),
    });
  });

  it("a second game has no launch options in a single-game config", async () => {
    const config = fakeConfig({ games: [{ id: "main" }, { id: "vega" }], launchOptions: options });
    render(<SettingsGame config={config} game={fakeGame({ id: "vega" })} />);
    await screen.findByRole("button", { name: "Verify" });
    expect(screen.queryByRole("switch", { name: "Windowed" })).not.toBeInTheDocument();
  });

  it("runs check & repair", async () => {
    const game = fakeGame({ state: "ready" });
    render(<SettingsGame config={fakeConfig()} game={game} />);
    await user().click(await screen.findByRole("button", { name: "Verify" }));
    expect(game.repair).toHaveBeenCalledOnce();
  });

  it("changes the install folder through the dialog and set_install_dir, then syncs", async () => {
    vi.mocked(openDialog).mockResolvedValue("D:\\Games\\Moved");
    const game = fakeGame({ state: "ready" });
    render(<SettingsGame config={fakeConfig()} game={game} />);
    await screen.findByText("C:\\Games\\MyGame");
    await user().click(screen.getByRole("button", { name: "Change" }));
    expect(await screen.findByText("D:\\Games\\Moved")).toBeInTheDocument();
    expect(openDialog).toHaveBeenCalledWith(expect.objectContaining({ directory: true }));
    expect(calls("set_install_dir")[0]![1]).toEqual({ gameId: "main", path: "D:\\Games\\Moved" });
    expect(game.update).toHaveBeenCalledOnce();
  });
});

describe("textError (the settings field's check)", () => {
  const opt = (pattern: string, maxLength = 10) =>
    ({ kind: "text", id: "s", label: "S", argTemplate: ["{value}"], pattern, maxLength, default: "" }) satisfies LaunchOption & { kind: "text" };
  it("uses checkTemplate's dialect: ASCII classes, whole value, no u flag", () => {
    expect(textError(opt(String.raw`[\w.-]{1,253}`, 200), "play.example.com")).toBeNull();
    expect(textError(opt(String.raw`[\w.-]{1,253}`, 200), "café")).not.toBeNull();
    expect(textError(opt("abc"), "xabc")).not.toBeNull();
  });
  it("counts code points", () => {
    expect(textError(opt(".*", 2), "😀😀")).toBeNull();
    expect(textError(opt(".*", 2), "😀😀😀")).not.toBeNull();
  });
});
