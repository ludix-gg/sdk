import { act, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { core, type Prefs } from "../src/core";
import { PrefsProvider, usePrefs, type PrefsController } from "../src/hooks/usePrefs";

it("a provider inside another shares its preferences: a change below it shows above, and is not undone from there", async () => {
  let stored = { closeOnPlay: false, language: "", gameChoices: {} } as unknown as Prefs;
  vi.spyOn(core, "prefs").mockImplementation(async () => stored);
  vi.spyOn(core, "setPrefs").mockImplementation(async (p) => (stored = p as Prefs));
  const seen: Record<string, PrefsController> = {};
  const Reader = ({ id }: { id: string }) => {
    seen[id] = usePrefs();
    return <span data-testid={id}>{seen[id].prefs?.language}</span>;
  };
  render(
    <PrefsProvider>
      <Reader id="page" />
      <PrefsProvider>
        <Reader id="settings" />
      </PrefsProvider>
    </PrefsProvider>,
  );
  await act(async () => {});
  await act(async () => void (await seen.settings!.save({ language: "he" })));
  expect(screen.getByTestId("page")).toHaveTextContent("he");
  await act(async () => void (await seen.page!.save({ closeOnPlay: true })));
  expect(stored).toMatchObject({ closeOnPlay: true, language: "he" });
});
