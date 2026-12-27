// @vitest-environment node
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { checkConfig, checkTemplate, launchOptionsFor, codePointLength, compileLaunchPattern, patternDialectProblem } from "../src/index";

const dir = join(fileURLToPath(new URL(".", import.meta.url)), "../../../spec/templates");
const load = (sub: string, f: string) => JSON.parse(readFileSync(join(dir, sub, f), "utf8"));
const files = (sub: string) => readdirSync(join(dir, sub)).filter((f) => f.endsWith(".json"));

// Each invalid fixture breaks exactly one rule; the error must point at it.
const expectedPath: Record<string, string> = {
  "duplicate-key.json": "/options/1/key",
  "languages-key.json": "/options/1",
  "bad-id.json": "/id",
  "unknown-type.json": "/options/0",
  "argtemplate-no-value.json": "/options/0/default/0/argTemplate",
  "argtemplate-two-values.json": "/options/0/default/0/argTemplate",
  "select-default-missing.json": "/options/0/default",
  "list-no-maxitems.json": "/options/0",
  "url-file-scheme.json": "/options/0/default",
  "argtemplate-two-values-in-one-element.json": "/options/0/default/0/argTemplate",
  "launch-select-default-missing.json": "/options/0/default/0/default",
  "pattern-partial-match-default.json": "/options/0/default/0/default",
  "list-default-javascript-url.json": "/options/0/default/0/url",
  "list-default-too-many.json": "/options/0/default",
  "links-max-items-over-5.json": "/options/0/maxItems",
  "two-launch-options-options.json": "/options/1",
  "pattern-nested-class.json": "/options/0/default/0/pattern",
  "pattern-class-intersection.json": "/options/0/default/0/pattern",
  "pattern-repeat-over-1000.json": "/options/0/default/0/pattern",
  "pergame-key-not-games.json": "/options/1",
  "pergame-nested.json": "/options/1",
  "pergame-default.json": "/options/1",
  "pergame-two-launch-options.json": "/options/1/item/1",
  "pergame-and-top-launch-options.json": "/options/2",
  "pergame-duplicate-item-key.json": "/options/1/item/1/key",
  "target-unknown-kind.json": "/options/1/default/0/target",
  "target-extra-field.json": "/options/1/default/1/target",
  "target-file-outside.json": "/options/1/default/0/target/file",
  "gradient-default.json": "/options/0",
  "launchertext-key-not-textoverrides.json": "/options/1",
  "launchertext-default.json": "/options/1",
  "launchertext-in-pergame.json": "/options/1/item/1",
  "features-not-array.json": "/features",
  "features-duplicate.json": "/features",
  "features-empty-entry.json": "/features/0",
  "theme-default-not-in-modes.json": "/options/0/default",
  "theme-two.json": "/options/1",
  "palette-duplicate-role.json": "/options/0/roles/1/id",
  "palette-duplicate-preset.json": "/options/0/presets/1/id",
  "palette-preset-missing-colour.json": "/options/0/presets/0/light",
  "palette-preset-unknown-colour.json": "/options/0/presets/0/dark/glow",
  "palette-two.json": "/options/1",
  "font-unknown.json": "/options/0/fonts/1",
  "font-default-not-in-fonts.json": "/options/0/default",
  "font-without-default.json": "/options/0",
  "position-default.json": "/options/0/default",
  "sections-duplicate-id.json": "/options/0/sections/1/id",
  "sections-two.json": "/options/1",
  "widgets-duplicate-slot.json": "/options/0/slots/1/id",
  "widgets-two.json": "/options/1",
  "unsupported-duplicate.json": "/unsupported/1/feature",
  "unsupported-has-option.json": "/unsupported/1/feature",
  "pergame-theme.json": "/options/0",
  "pergame-palette.json": "/options/0",
  "pergame-sections.json": "/options/0",
  "blocks-key.json": "/options/1",
  "blocks-default.json": "/options/1",
  "blocks-two.json": "/options/2",
  "blocks-in-pergame.json": "/options/1",
};

describe("template.json fixtures", () => {
  for (const f of files("valid")) {
    it(`valid/${f} passes`, () => {
      expect(checkTemplate(load("valid", f))).toEqual([]);
    });
  }
  for (const f of files("invalid")) {
    it(`invalid/${f} fails at ${expectedPath[f]}`, () => {
      expect(expectedPath[f], "add an expectedPath entry").toBeDefined();
      const errors = checkTemplate(load("invalid", f));
      expect(errors.length).toBeGreaterThan(0);
      expect(errors.some((e) => e.path.startsWith(expectedPath[f]!))).toBe(true);
    });
  }
  it("every invalid fixture is listed", () => {
    expect(files("invalid").sort()).toEqual(Object.keys(expectedPath).sort());
  });
});

describe("extra rules beyond JSON Schema", () => {
  const tpl = (opt: object) => ({ ...load("valid", "minimal.json"), options: [opt] });
  it("text default longer than maxLength", () => {
    const e = checkTemplate(tpl({ key: "a", type: "text", label: "A", maxLength: 3, default: "toolong" }));
    expect(e.some((x) => x.path === "/options/0/default")).toBe(true);
  });
  it("launch option default must match its pattern", () => {
    const e = checkTemplate(tpl({ key: "l", type: "launchOptions", label: "L", default: [
      { id: "s", label: "S", kind: "text", argTemplate: ["{value}"], pattern: "^[0-9]+$", maxLength: 5, default: "abc" } ] }));
    expect(e.length).toBeGreaterThan(0);
  });
  it("launch option ids must be unique", () => {
    const o = { id: "a", label: "A", kind: "checkbox", argsOn: [], default: false };
    const e = checkTemplate(tpl({ key: "l", type: "launchOptions", label: "L", default: [o, o] }));
    expect(e.some((x) => x.path === "/options/0/default/1/id")).toBe(true);
  });
  it("maxLength above 200 is rejected", () => {
    const e = checkTemplate(tpl({ key: "l", type: "launchOptions", label: "L", default: [
      { id: "s", label: "S", kind: "text", argTemplate: ["{value}"], pattern: ".*", maxLength: 201, default: "" } ] }));
    expect(e.length).toBeGreaterThan(0);
  });
  it("more than 10 launch options is rejected", () => {
    const d = Array.from({ length: 11 }, (_, i) => ({ id: `o${i}`, label: "O", kind: "checkbox", argsOn: [], default: false }));
    expect(checkTemplate(tpl({ key: "l", type: "launchOptions", label: "L", default: d })).length).toBeGreaterThan(0);
  });
  it("list maxItems above 20 is rejected by the schema", () => {
    const item = [{ key: "x", type: "text", label: "X", maxLength: 5 }];
    expect(checkTemplate(tpl({ key: "l", type: "list", label: "L", maxItems: 21, item })).length).toBeGreaterThan(0);
  });
});

describe("fix round 1 rules", () => {
  const tpl = (opt: object) => ({ ...load("valid", "minimal.json"), options: [opt] });
  const textLo = (pattern: string, def: string) => ({ key: "l", type: "launchOptions", label: "L", default: [
    { id: "s", label: "S", kind: "text", argTemplate: ["{value}"], pattern, maxLength: 20, default: def } ] });
  it("pattern is a full match, unanchored authors included", () => {
    expect(checkTemplate(tpl(textLo("abc", "abc")))).toEqual([]);
    expect(checkTemplate(tpl(textLo("a|b", "ab"))).length).toBeGreaterThan(0);
    expect(checkTemplate(tpl(textLo("abc", "xxabcxx"))).length).toBeGreaterThan(0);
  });
  it("list default entries reject unknown fields and wrong types", () => {
    const item = [{ key: "a", type: "text", label: "A", maxLength: 5, required: true }];
    const list = (d: unknown[]) => tpl({ key: "l", type: "list", label: "L", maxItems: 3, item, default: d });
    expect(checkTemplate(list([{ a: "ok" }]))).toEqual([]);
    expect(checkTemplate(list([{ a: "ok", b: 1 }])).length).toBeGreaterThan(0);
    expect(checkTemplate(list([{ a: 5 }])).length).toBeGreaterThan(0);
    expect(checkTemplate(list([{}])).length).toBeGreaterThan(0);
  });
  it("links lists must be exactly {label: text, url: url}", () => {
    const item = [{ key: "label", type: "text", label: "L", maxLength: 30 }, { key: "extra", type: "bool", label: "E" }];
    const e = checkTemplate(tpl({ key: "links", type: "list", label: "Links", maxItems: 5, item }));
    expect(e.some((x) => x.path === "/options/0/item")).toBe(true);
  });
  it("a well-formed links list passes", () => {
    const item = [{ key: "label", type: "text", label: "L", maxLength: 30 }, { key: "url", type: "url", label: "U" }];
    expect(checkTemplate(tpl({ key: "links", type: "list", label: "Links", maxItems: 5, item }))).toEqual([]);
  });
});

describe("config.json", () => {
  const good = {
    template: { id: "hero", version: "1.0.0" },
    values: { serverName: "X" },
    system: {
      cdn: "https://cdn.example.com",
      games: [{ id: "main", project: "p1", publicKey: "AAAA", channel: "stable", exe: "game.exe", installDir: "Game" }],
      launcher: { project: "p2", channel: "stable" },
    },
  };
  it("accepts a valid config", () => expect(checkConfig(good)).toEqual([]));
  it("accepts updaterPubkey", () => {
    expect(checkConfig({ ...good, system: { ...good.system, updaterPubkey: "k" } })).toEqual([]);
  });
  it("accepts a config with no template (plain launcher)", () => {
    const { template: _t, ...noTemplate } = good;
    expect(checkConfig(noTemplate)).toEqual([]);
  });
  it("rejects zero games", () => {
    expect(checkConfig({ ...good, system: { ...good.system, games: [] } }).length).toBeGreaterThan(0);
  });
  it("rejects a bad game id", () => {
    const g = { ...good.system.games[0], id: "Main" };
    expect(checkConfig({ ...good, system: { ...good.system, games: [g] } }).length).toBeGreaterThan(0);
  });
  it("rejects duplicate game ids", () => {
    const g = good.system.games[0];
    expect(checkConfig({ ...good, system: { ...good.system, games: [g, g] } }).length).toBeGreaterThan(0);
  });
  it("rejects a non-http cdn", () => {
    expect(checkConfig({ ...good, system: { ...good.system, cdn: "file:///x" } }).length).toBeGreaterThan(0);
  });
  it("rejects non-object values", () => {
    expect(checkConfig({ ...good, values: [] }).length).toBeGreaterThan(0);
  });
});

describe("launch-option pattern dialect", () => {
  it.each(["[[a-z]+", "[a-z&&[^q]]+", "[a--b]", "[a~~b]", "a{1,5000}", "a{1001}", "a{2000,}", "é+"])("refuses %s", (p) => {
    expect(patternDialectProblem(p)).not.toBeNull();
    expect(compileLaunchPattern(p)).toBeNull();
  });
  it.each([String.raw`[\w.-]{1,253}`, String.raw`\w{1,500}`, "a{1,1000}", String.raw`[\[\]]+`, "[]a]+", "[^]a]+", String.raw`\{1,5000\}`, "[a-]+"])("accepts %s", (p) => {
    expect(patternDialectProblem(p)).toBeNull();
    expect(compileLaunchPattern(p)).not.toBeNull();
  });
  it("matches the whole value with ASCII classes", () => {
    const re = compileLaunchPattern(String.raw`[\w.-]{1,253}`)!;
    expect(re.test("play.example-1.com")).toBe(true);
    expect(re.test("café.com")).toBe(false);
    expect(re.test("a b")).toBe(false);
  });
  it("counts lengths in code points", () => {
    expect(codePointLength("😀😀")).toBe(2);
    const e = checkTemplate({ ...load("valid", "minimal.json"), options: [{ key: "l", type: "launchOptions", label: "L", default: [
      { id: "s", label: "S", kind: "text", argTemplate: ["{value}"], pattern: ".*", maxLength: 2, default: "😀😀" } ] }] });
    expect(e).toEqual([]);
  });
});

describe("perGame", () => {
  const realms = () => load("valid", "realms-like.json");
  it("checks the item fields like top-level options", () => {
    const t = realms();
    t.options[2].item[0].default = "x".repeat(41);
    expect(checkTemplate(t).map((e) => e.path)).toEqual(["/options/2/item/0/default"]);
  });
  it("launchOptionsFor picks a game's own options, else the first game's", () => {
    const lo = { kind: "checkbox" as const, id: "w", label: "W", argsOn: [], default: false };
    const base = { template: null, values: {}, launcherVersion: "1", cdn: "https://c", games: [{ id: "a" }, { id: "b" }] };
    expect(launchOptionsFor({ ...base, launchOptions: [lo] }, "a")).toEqual([lo]);
    expect(launchOptionsFor({ ...base, launchOptions: [lo] }, "b")).toEqual([]);
    expect(launchOptionsFor({ ...base, launchOptions: [], gameLaunchOptions: { b: [lo] } }, "b")).toEqual([lo]);
    expect(launchOptionsFor({ ...base, launchOptions: [], gameLaunchOptions: { b: [lo] } }, "a")).toEqual([]);
  });
});
