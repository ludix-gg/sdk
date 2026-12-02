import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { checkConfig, checkTemplate } from "../src/index";

const dir = join(fileURLToPath(new URL(".", import.meta.url)), "../../../spec/templates");
const load = (sub: string, f: string) => JSON.parse(readFileSync(join(dir, sub, f), "utf8"));
const files = (sub: string) => readdirSync(join(dir, sub)).filter((f) => f.endsWith(".json"));

// Each invalid fixture breaks exactly one rule; the error must point at it.
const expectedPath: Record<string, string> = {
  "duplicate-key.json": "/options/1/key",
  "bad-id.json": "/id",
  "unknown-type.json": "/options/0",
  "argtemplate-no-value.json": "/options/0/default/0/argTemplate",
  "argtemplate-two-values.json": "/options/0/default/0/argTemplate",
  "select-default-missing.json": "/options/0/default",
  "list-no-maxitems.json": "/options/0",
  "url-file-scheme.json": "/options/0/default",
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
  it("list maxItems above 5 for links-style lists is allowed up to 20 only", () => {
    const item = [{ key: "x", type: "text", label: "X", maxLength: 5 }];
    expect(checkTemplate(tpl({ key: "l", type: "list", label: "L", maxItems: 21, item })).length).toBeGreaterThan(0);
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
