import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { checkValues } from "../src/check-values";
import { languagesProblems, languagesSpec, LANGUAGES } from "../src/i18n";

const SPEC = join(__dirname, "..", "..", "..", "spec");
const read = (name: string) => readFileSync(join(SPEC, name), "utf-8");

describe("languagesProblems (sdk/spec/vectors/languages.json)", () => {
  const { cases } = JSON.parse(read("vectors/languages.json")) as { cases: { name: string; value: unknown; errors: unknown[] }[] };
  it.each(cases)("$name", ({ value, errors }) => {
    expect(languagesProblems(value, "")).toEqual(errors);
  });
});

describe("languagesSpec", () => {
  const spec = languagesSpec();

  it("is what sdk/spec/languages.json holds (pnpm gen:launcher-text rewrites it)", () => {
    expect(read("languages.json")).toBe(`${JSON.stringify(spec, null, 2)}\n`);
  });

  it("lists the ready-made languages first, as the launcher shows them", () => {
    expect(spec.known.slice(0, spec.readyMade.length).map(({ id, name, dir }) => ({ id, name, dir }))).toEqual(
      LANGUAGES.map(({ id, label, dir }) => ({ id, name: label, dir })),
    );
  });

  it("every known language makes a good value with its own name, direction and flag", () => {
    expect(new Set(spec.known.map((l) => l.id.toLowerCase())).size).toBe(spec.known.length);
    for (const { id, name, dir, flag } of spec.known) {
      expect(languagesProblems({ offered: [{ id, name, dir, flag }], fallback: id }, "")).toEqual([]);
    }
  });
});

describe("checkValues with a languages option", () => {
  const values = { serverName: "Aurora", textOverrides: { nl: { "play.ready": "SPELEN" } } };

  it("accepts texts of any language, offered or not", () => {
    expect(checkValues(JSON.parse(read("templates/valid/languages.json")), values)).toEqual([]);
  });

  it("without the option, only the built-in languages have texts", () => {
    expect(checkValues(JSON.parse(read("templates/valid/launcher-text.json")), values).map((e) => e.path)).toEqual(["/values/textOverrides/nl"]);
  });

  it("reports the option's problems under its path", () => {
    const bad = { serverName: "Aurora", languages: { offered: [{ id: "en" }], fallback: "nl" } };
    expect(checkValues(JSON.parse(read("templates/valid/languages.json")), bad).map((e) => e.path)).toEqual(["/values/languages/fallback"]);
  });
});
