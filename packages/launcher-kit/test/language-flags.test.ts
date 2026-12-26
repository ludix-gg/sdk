// @vitest-environment node
// (a build runs the script in plain node; the page environment changes its file URLs)
import { expect, it } from "vitest";
// @ts-expect-error: a plain .mjs script without types
import { languageFlags } from "../scripts/language-flags.mjs";
import usual from "../src/flag-data/language-flags.json";
import { KNOWN_LANGUAGES } from "../src/i18n/language-data";

it("knows each language's usual flag (pnpm gen:launcher-text rewrites the file)", () => {
  expect(usual).toEqual(Object.fromEntries(KNOWN_LANGUAGES.map((l) => [l.id, l.flag])));
});

it("gives a build only the flags its picker shows", () => {
  const offered = [{ id: "en" }, { id: "he", flag: null }, { id: "elvish", name: "Elvish", dir: "ltr" }, { id: "nl", name: "Nederlands", dir: "ltr", flag: "be" }];
  const flags = languageFlags({ offered, fallback: "en", flags: true });
  expect(Object.keys(flags)).toEqual(["us", "be"]);
  expect(flags.us).toMatch(/^<svg/);
  expect(languageFlags({ offered, fallback: "en" })).toBeUndefined();
  expect(languageFlags({ offered: [{ id: "en", flag: null }], fallback: "en", flags: true })).toBeUndefined();
  expect(languageFlags(undefined)).toBeUndefined();
});
