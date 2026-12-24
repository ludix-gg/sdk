import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { checkValues } from "../src/check-values";
import { launcherTextProblems, launcherTextSpec, placeholdersOf, setLanguage, setTextOverrides, t, useLanguage } from "../src/i18n";
import { BUILT_IN } from "../src/i18n/text";
import { en } from "../src/i18n/en";
import { he } from "../src/i18n/he";

const SPEC = join(__dirname, "..", "..", "..", "spec");

afterEach(() => {
  setTextOverrides({});
  setLanguage("en");
});

describe("t() with text overrides", () => {
  it("shows the customer's text in the current language", () => {
    setTextOverrides({ en: { "play.ready": "ENTER THE REALM" }, he: { "play.ready": "היכנס לממלכה" } });
    expect(t("play.ready")).toBe("ENTER THE REALM");
    setLanguage("he");
    expect(t("play.ready")).toBe("היכנס לממלכה");
  });

  it("without an override in this language, uses the built-in text of this language, not the English override", () => {
    setTextOverrides({ en: { "play.ready": "ENTER THE REALM" } });
    setLanguage("he");
    expect(t("play.ready")).toBe(he["play.ready"]);
  });

  it("fills placeholders in an override", () => {
    setTextOverrides({ en: { "releaseNotes.patch": "Version {version} is here" } });
    expect(t("releaseNotes.patch", { version: "2.1.0" })).toBe("Version 2.1.0 is here");
  });

  it("re-renders on a change of overrides", () => {
    function Play() {
      useLanguage();
      return <button>{t("play.ready")}</button>;
    }
    render(<Play />);
    expect(screen.getByRole("button")).toHaveTextContent("PLAY");
    act(() => setTextOverrides({ en: { "play.ready": "GO" } }));
    expect(screen.getByRole("button")).toHaveTextContent("GO");
  });

  it("ignores an override that breaks a rule, keeping the built-in text", () => {
    setTextOverrides({
      en: {
        "releaseNotes.patch": "New patch",
        "play.ready": "   ",
        "play.running": "x".repeat(121),
        "play.error": "RE\nTRY",
        "no.such.key": "x",
      },
      fr: { "play.ready": "JOUER" },
    } as never);
    expect(t("releaseNotes.patch", { version: "1" })).toBe("Patch 1");
    expect(t("play.ready")).toBe(en["play.ready"]);
    expect(t("play.running")).toBe(en["play.running"]);
    expect(t("play.error")).toBe(en["play.error"]);
  });

  it("ignores a value that isn't an object of objects", () => {
    setTextOverrides("nope" as never);
    expect(t("play.ready")).toBe("PLAY");
    setTextOverrides({ en: ["x"] } as never);
    expect(t("play.ready")).toBe("PLAY");
  });
});

describe("the built-in tables", () => {
  it("every language has every key, non-empty, with exactly the English placeholders", () => {
    const problems: string[] = [];
    for (const [lang, table] of Object.entries(BUILT_IN)) {
      for (const key of Object.keys(en) as (keyof typeof en)[]) {
        const text = table[key];
        if (!text?.trim()) problems.push(`${lang} ${key}: empty`);
        else if (placeholdersOf(text).join() !== placeholdersOf(en[key]).join()) problems.push(`${lang} ${key}: ${placeholdersOf(text).join()}`);
      }
    }
    expect(problems).toEqual([]);
  });
});

describe("launcherTextSpec", () => {
  const spec = launcherTextSpec();

  it("lists every key with its placeholders and every built-in text", () => {
    expect(spec.languages).toEqual(["en", "he", "es", "pt-BR", "de", "fr", "pl", "tr", "ru"]);
    expect(spec.maxLength).toBe(120);
    expect(Object.keys(spec.keys)).toEqual(Object.keys(en));
    expect(spec.keys["releaseNotes.patch"]).toEqual({
      placeholders: ["version"],
      text: {
        en: "Patch {version}",
        he: "עדכון {version}",
        es: "Parche {version}",
        "pt-BR": "Patch {version}",
        de: "Patch {version}",
        fr: "Patch {version}",
        pl: "Poprawka {version}",
        tr: "Yama {version}",
        ru: "Патч {version}",
      },
    });
    expect(spec.keys["time.hours"]!.placeholders).toEqual(["h", "m"]);
    expect(spec.renamed).toEqual({});
  });

  it("is what sdk/spec/launcher-text.json holds (pnpm gen:launcher-text rewrites it)", () => {
    expect(readFileSync(join(SPEC, "launcher-text.json"), "utf-8")).toBe(`${JSON.stringify(spec, null, 2)}\n`);
  });
});

interface Vector {
  name: string;
  value: unknown;
  errors: { path: string; message: string }[];
}

describe("launcherTextProblems (sdk/spec/vectors/launcher-text.json)", () => {
  const vectors = JSON.parse(readFileSync(join(SPEC, "vectors", "launcher-text.json"), "utf-8")) as { cases: Vector[] };

  it.each(vectors.cases.map((c) => [c.name, c] as const))("%s", (_, c) => {
    expect(launcherTextProblems(c.value, "")).toEqual(c.errors);
  });
});

const TEMPLATE = {
  options: [{ key: "textOverrides", type: "launcherText", label: "Launcher text", group: "Languages" }],
};

describe("checkValues with a launcherText option", () => {
  it("passes good overrides and reports bad ones under /values/textOverrides", () => {
    expect(checkValues(TEMPLATE, { textOverrides: { he: { "play.ready": "שחק עכשיו" } } })).toEqual([]);
    expect(checkValues(TEMPLATE, { textOverrides: { he: { "releaseNotes.patch": "עדכון" } } })).toEqual([
      { path: "/values/textOverrides/he/releaseNotes.patch", message: "must keep {version}" },
    ]);
  });

  it("an option with no value is fine", () => {
    expect(checkValues(TEMPLATE, {})).toEqual([]);
  });
});
