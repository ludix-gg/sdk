import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { BLOCKS, blocksProblems, fieldProblems, type FieldSpec } from "../src/blocks";
import { checkTemplate } from "../src/check";
import { checkValues } from "../src/check-values";

const SPEC = join(__dirname, "..", "..", "..", "spec");
const read = (name: string) => JSON.parse(readFileSync(join(SPEC, name), "utf-8"));
type Problem = { path: string; message: string };
const sorted = (list: Problem[]) => list.map((p) => `${p.path}: ${p.message}`).sort();
const picture = (v: unknown) => (v === "picture.png" ? undefined : "bad picture");

describe("blocksProblems (sdk/spec/vectors/blocks.json)", () => {
  const { cases } = read("vectors/blocks.json") as {
    cases: { name: string; value: unknown; games?: string[]; size?: string; errors: Problem[] }[];
  };
  it.each(cases)("$name", ({ value, games, size, errors }) => {
    expect(sorted(blocksProblems(value, "", { gameIds: games, size, image: picture }))).toEqual(sorted(errors));
  });
});

it("a value over 256 KB is refused without looking further", () => {
  const value = (letters: number) => ({ start: "hero", blocks: {}, sizes: {}, x: "é".repeat(letters) });
  const check = (letters: number) => blocksProblems(value(letters), "", { image: picture }).map((p) => p.message);
  const room = 256 * 1024 - JSON.stringify(value(0)).length;
  expect(check(Math.floor(room / 2))).toEqual(["unknown field"]);
  expect(check(Math.floor(room / 2) + 1)).toEqual(["is larger than 256 KB"]);
});

describe("blocks.json", () => {
  const groups: [string, Record<string, FieldSpec>][] = [
    ["page", BLOCKS.page],
    ["area", BLOCKS.area],
    ["layout", BLOCKS.layout],
    ["placement", BLOCKS.placement],
    ["free", BLOCKS.free],
    ["frame", BLOCKS.frame],
    ...Object.entries(BLOCKS.types).flatMap(([id, t]): [string, Record<string, FieldSpec>][] => [
      [`${id} settings`, t.settings],
      [`${id} placement`, t.placement ?? {}],
    ]),
  ];

  it.each(groups)("%s: every default is a good value", (_, fields) => {
    const defaults = Object.fromEntries(Object.entries(fields).flatMap(([k, f]) => (f.default === undefined ? [] : [[k, f.default]])));
    const required = Object.entries(fields).flatMap(([k, f]) => (f.required ? [k] : []));
    expect(fieldProblems(defaults, fields, "", picture).filter((p) => !required.includes(p.path.slice(1)))).toEqual([]);
  });

  it("a block's own settings and placement don't share a name with the common ones", () => {
    for (const t of Object.values(BLOCKS.types)) {
      expect(Object.keys(t.settings).filter((k) => k in BLOCKS.frame)).toEqual([]);
      expect(Object.keys(t.placement ?? {}).filter((k) => k in BLOCKS.placement || k in BLOCKS.free)).toEqual([]);
    }
  });
});

describe("checkValues with a blocks option", () => {
  const template = read("templates/valid/blocks.json");
  const page = (sizes: object, blocks: object = { p: { type: "play" } }) => ({ start: "hero", blocks, sizes });
  const placed = { page: { children: [{ id: "p" }] } };
  const values = (more: object) => ({ serverName: "Aurora", games: { main: {} }, ...more });
  const paths = (v: object, options = {}) => checkValues(template, v, options).map((e) => `${e.path}: ${e.message}`);

  it("the template itself is good", () => expect(checkTemplate(template)).toEqual([]));

  it("only one, whatever its key", () => {
    const messages = checkTemplate(read("templates/invalid/blocks-two.json")).map((e) => e.message);
    expect(messages).toContain("at most one blocks option is allowed");
  });

  it("its window sizes are ones with an arrangement", () => {
    const withSize = (more: object) =>
      checkTemplate({ ...template, options: template.options.map((o: { key: string }) => (o.key === "windowSize" ? { ...o, ...more } : o)) });
    const huge = [{ id: "large", label: "L" }, { id: "wide", label: "W" }];
    expect(withSize({ choices: huge, default: "wide" })).toEqual([{ path: "/options/1/choices/0/id", message: "not a window size blocks can be arranged for" }]);
    expect(withSize({ default: undefined })).toEqual([{ path: "/options/1", message: "needs a default" }]);
  });

  it("always needs a value", () => {
    expect(paths(values({}))).toEqual(["/values/page: required value missing"]);
  });

  it.each([
    [undefined, "large"],
    ["standard", "large"],
    ["wide", "large"],
    ["compact", "compact"],
    ["mini", "mini"],
  ])("window size %s builds %s", (windowSize, size) => {
    const v = (sizes: object) => values({ page: page(sizes), ...(windowSize && { windowSize }) });
    expect(paths(v({ [size]: placed }))).toEqual([]);
    expect(paths(v({}))).toEqual([`/values/page/sizes/${size}: required value missing`]);
  });

  it("an unknown window size is reported once", () => {
    expect(paths(values({ page: page({}), windowSize: "huge" }))).toEqual(["/values/windowSize: must be one of the choices"]);
  });

  it("without a windowSize option the large size is built", () => {
    const t = { ...template, options: template.options.filter((o: { key: string }) => o.key !== "windowSize") };
    expect(checkValues(t, values({ page: page({}) })).map((e) => e.path)).toEqual(["/values/page/sizes/large"]);
  });

  it("a window size of null is wrong, not missing", () => {
    expect(paths(values({ page: page({}), windowSize: null }))).toEqual(["/values/windowSize: must be one of the choices"]);
  });

  it("a picture's own bytes don't count towards the 256 KB", () => {
    const picture = `data:image/png;base64,${"A".repeat(400_000)}`;
    const v = values({ page: page({ large: placed }, { p: { type: "play" }, l: { type: "logo", settings: { picture } } }) });
    expect(paths(v)).toEqual([]);
  });

  it("very deep and very wide values are problems, not crashes", () => {
    let deep: unknown = 1;
    for (let i = 0; i < 20_000; i++) deep = [deep];
    expect(paths(values({ page: { ...page({ large: placed }), x: deep } }))).toEqual(["/values/page: is nested too deeply"]);
    const wide = page({ large: { page: { children: Array(125_000).fill(1) } } });
    expect(checkValues(template, values({ page: wide })).length).toBeGreaterThan(50);
  });

  it("counts the games it was given, or else those with an entry", () => {
    const missing = ["/values/page/sizes/large: needs a Game list: the launcher has several games"];
    const two = values({ page: page({ large: placed }), games: { a: {}, b: {} } });
    expect(paths(two)).toEqual(missing);
    expect(paths(two, { gameIds: ["a", "b"] })).toEqual(missing);
  });

  it("checks pictures like any other picture", () => {
    const v = (picture: string) => values({ page: page({ large: placed }, { p: { type: "play" }, l: { type: "logo", settings: { picture } } }) });
    expect(paths(v("blob:https://console.example/1"))).toEqual([]);
    expect(paths(v("https://cdn.example/a.png"))).toEqual([
      "/values/page/blocks/l/settings/picture: must be a data:image/ or blob: URL (launcher images are not served from the CDN)",
    ]);
  });
});
