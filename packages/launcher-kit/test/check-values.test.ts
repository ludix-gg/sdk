// @vitest-environment node
// Mirrors the value tests of templates/tests/test_validate.py (same template, same cases), plus the preview's
// image URLs, which replace the build's image files.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { beforeEach, describe, expect, it } from "vitest";
import { checkValues, previewImageProblem, type TemplateOptions } from "../src/index";

const dir = join(fileURLToPath(new URL(".", import.meta.url)), "../../../spec/templates/valid");
const heroLike = (): TemplateOptions => JSON.parse(readFileSync(join(dir, "hero-like.json"), "utf8"));

const PNG = "data:image/png;base64,iVBORw0KGgo=";
let template: TemplateOptions;
let values: Record<string, unknown>;
const paths = () => checkValues(template, values).map((e) => e.path);
const option = (key: string) => template.options.find((o) => o.key === key)!;

beforeEach(() => {
  template = heroLike();
  values = { serverName: "My Server", appIcon: PNG };
});

const lo = (i: number) => ({ id: `o${i}`, label: "L", kind: "checkbox", argsOn: ["-x"], default: false });

describe("checkValues (test_validate.py)", () => {
  it("accepts the baseline", () => {
    expect(checkValues(template, values)).toEqual([]);
  });

  it("reports an unknown key", () => {
    values.nope = 1;
    expect(paths()).toContain("/values/nope");
  });

  it("reports a missing required value", () => {
    delete values.appIcon;
    expect(checkValues(template, values)).toContainEqual({ path: "/values/appIcon", message: "required value missing" });
  });

  it.each([
    ["#8b5cf6", true],
    ["8b5cf6", false],
    ["#ggg", false],
    ["#8b5cf6\n", false],
  ])("colour %j ok=%s", (val, ok) => {
    values.accent = val;
    expect(!paths().includes("/values/accent")).toBe(ok);
  });

  it.each([
    ["https://example.com/s", true],
    ["http://example.com", true],
    ["file:///etc/passwd", false],
    ["javascript:alert(1)", false],
    ["https://example.com\n", false],
    [`https://e.com/${"a".repeat(2048)}`, false],
  ])("url %j ok=%s", (url, ok) => {
    values.statusUrl = url;
    expect(!paths().includes("/values/statusUrl")).toBe(ok);
  });

  it("checks URLs in links", () => {
    values.links = [{ label: "x", url: "file:///c:/x" }];
    expect(paths()).toContain("/values/links/0/url");
  });

  it("allows at most 5 links", () => {
    values.links = Array.from({ length: 6 }, (_, i) => ({ label: String(i), url: "https://e.com" }));
    expect(paths()).toContain("/values/links");
    values.links = (values.links as unknown[]).slice(0, 5);
    expect(paths()).toEqual([]);
  });

  it("checks list entries: unknown and missing fields, non-objects", () => {
    values.links = [{ label: "x", url: "https://e.com", extra: 1 }, { label: "y" }, "z"];
    expect(paths()).toEqual(["/values/links/0/extra", "/values/links/1/url", "/values/links/2"]);
    values.links = "x";
    expect(checkValues(template, values)).toEqual([{ path: "/values/links", message: "must be a list" }]);
  });

  it("allows at most 10 launch options", () => {
    values.launchOptions = Array.from({ length: 11 }, (_, i) => lo(i));
    expect(paths()).toContain("/values/launchOptions");
    values.launchOptions = Array.from({ length: 10 }, (_, i) => lo(i));
    expect(paths()).toEqual([]);
  });

  it("checks each launch option", () => {
    values.launchOptions = [
      lo(1),
      lo(1), // duplicate id
      { id: "s", label: "S", kind: "select", choices: [{ id: "a", label: "A", args: [] }], default: "zz" },
      { id: "t", label: "T", kind: "text", argTemplate: ["-c", "{value}"], pattern: "[a-z]+", maxLength: 10, default: "abc1" },
      { id: "bad", label: "B", kind: "checkbox", argsOn: [], default: false, extra: 1 },
    ];
    const p = paths();
    expect(p).toContain("/values/launchOptions/1/id");
    expect(p).toContain("/values/launchOptions/2/default");
    expect(p).toContain("/values/launchOptions/3/default");
    expect(p.some((x) => x.startsWith("/values/launchOptions/4"))).toBe(true);
    // A schema-invalid entry gets no further rules (its id is not counted as a duplicate).
    expect(p.filter((x) => x.startsWith("/values/launchOptions/4"))).not.toContain("/values/launchOptions/4/id");
  });

  it("limits text options", () => {
    values.serverName = "x".repeat(41);
    expect(paths()).toContain("/values/serverName");
    values.serverName = "😀".repeat(40); // code points, as Python counts
    expect(paths()).toEqual([]);
    values.serverName = "   ";
    expect(checkValues(template, values)).toEqual([{ path: "/values/serverName", message: "required value is empty" }]);
  });

  it("checks select and bool", () => {
    values.language = "fr";
    values.showNews = "yes";
    expect(new Set(paths())).toEqual(new Set(["/values/language", "/values/showNews"]));
  });

  it("collects all errors", () => {
    values.accent = "red";
    values.statusUrl = "javascript:1";
    values.nope = true;
    expect(paths().sort()).toEqual(["/values/accent", "/values/nope", "/values/statusUrl"]);
  });

  it("needs an object", () => {
    expect(checkValues(template, null)).toEqual([{ path: "/values", message: "values must be an object" }]);
    expect(checkValues(template, [])).toEqual([{ path: "/values", message: "values must be an object" }]);
  });
});

describe("image values in a preview", () => {
  it.each([
    [PNG, true],
    ["data:image/webp;base64,UklGRg==", true],
    ["blob:https://console.ludix.gg/6f1c0b8e-1d7b-4b8a-9f0e-2a3c4d5e6f70", true],
    ["blob:http://localhost:5174/6f1c0b8e", true],
    ["https://cdn.ludix.gg/public/p/x/media/logo.png", false], // launcher images never come from the CDN
    ["http://localhost:9000/public/p/x/media/logo.png", false],
    [`blob:https://console.ludix.gg/${"a".repeat(2048)}`, false],
    ["http://cdn.example.com/logo.png", false],
    ["data:image/jpeg;base64,/9j/4AA=", false], // logo: png and webp only
    ["data:image/svg+xml,<svg/>", false],
    ["data:text/html,<b>", false],
    ["javascript:alert(1)", false],
    ["logo.png", false],
    ["", false],
    [5, false],
  ])("logo %j ok=%s", (url, ok) => {
    values.logo = url;
    expect(!paths().includes("/values/logo")).toBe(ok);
  });

  it("holds an icon to PNG", () => {
    values.appIcon = "data:image/webp;base64,UklGRg==";
    expect(paths()).toEqual(["/values/appIcon"]);
  });

  it("checks a data URL's size against maxBytes", () => {
    option("logo").maxBytes = 3;
    expect(previewImageProblem("data:image/png;base64,AAAA", option("logo"))).toBeUndefined();
    expect(previewImageProblem("data:image/png;base64,AAAAAA==", option("logo"))).toBe(
      "file is 4 bytes, over the limit of 3 bytes",
    );
  });
});
