// The kit side of the customization option checks: the same cases, paths and messages as
// crates/spec/tests/customization.rs (media as preview URLs, not files).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { checkTemplate } from "../src/check";
import { isUtcDateTime } from "../src/check-custom";
import { checkValues } from "../src/check-values";

type Obj = Record<string, any>;
const fixture = (name: string): Obj =>
  JSON.parse(readFileSync(join(__dirname, "../../../spec/templates", name), "utf8"));
const pm = (issues: { path: string; message: string }[]) => issues.map((i) => [i.path, i.message]);
const one = (path: string, message: string) => [[path, message]];

describe("template rules", () => {
  it("accepts the customization fixture", () => {
    expect(checkTemplate(fixture("valid/customization.json"))).toEqual([]);
    expect(checkTemplate(fixture("valid/pergame-own-font.json"))).toEqual([]);
  });

  it.each([
    ["theme-default-not-in-modes", "/options/0/default", "default is not one of the modes"],
    ["theme-two", "/options/1", "at most one theme option is allowed"],
    ["palette-duplicate-role", "/options/0/roles/1/id", "duplicate colour id"],
    ["palette-duplicate-preset", "/options/0/presets/1/id", "duplicate preset id"],
    ["palette-preset-missing-colour", "/options/0/presets/0/light", "preset must set every colour"],
    ["palette-preset-unknown-colour", "/options/0/presets/0/dark/glow", "unknown colour"],
    ["palette-two", "/options/1", "at most one palette option is allowed"],
    ["font-unknown", "/options/0/fonts/1", "unknown font"],
    ["font-without-default", "/options/0", "needs a default (only a game's own font may go without)"],
    ["font-default-not-in-fonts", "/options/0/default", "default is not one of the fonts"],
    ["position-default", "/options/0/default", "default is not one of the positions"],
    ["sections-duplicate-id", "/options/0/sections/1/id", "duplicate section id"],
    ["sections-two", "/options/1", "at most one sections option is allowed"],
    ["widgets-duplicate-slot", "/options/0/slots/1/id", "duplicate slot id"],
    ["widgets-two", "/options/1", "at most one widgets option is allowed"],
    ["unsupported-duplicate", "/unsupported/1/feature", "duplicate feature"],
    ["unsupported-has-option", "/unsupported/1/feature", "template has this option"],
  ])("%s", (name, path, message) => {
    expect(pm(checkTemplate(fixture(`invalid/${name}.json`)))).toEqual(one(path, message));
  });

  it.each(["theme", "palette", "sections"])("refuses %s per game by the schema", (t) => {
    const issues = checkTemplate(fixture(`invalid/pergame-${t}.json`));
    expect(issues.length).toBeGreaterThan(0);
    expect(issues.every((i) => i.path.startsWith("/options/0"))).toBe(true);
  });

  it("allows one widgets option per perGame item", () => {
    const t = fixture("valid/customization.json");
    const w = { key: "widgets", type: "widgets", label: "W", kinds: ["trailer"], slots: [{ id: "side", label: "Side" }], max: 1 };
    t.options.push({ key: "games", type: "perGame", label: "Games", item: [w, { ...w, key: "more" }] });
    expect(pm(checkTemplate(t))).toEqual(one(`/options/${t.options.length - 1}/item/1`, "at most one widgets option is allowed"));
  });

  it.each([
    ["theme", "theme"],
    ["palette", "palette"],
    ["titleFont", "titleFont"],
    ["bodyFont", "bodyFont"],
    ["background", "background"],
    ["logoPosition", "logoPosition"],
    ["sections", "sections"],
    ["navigation", "navigation"],
    ["splash", "splashImage"],
    ["windowShape", "windowShape"],
    ["windowSize", "windowSize"],
    ["widgets", "widgets"],
  ])("unsupported %s conflicts with option %s only", (feature, key) => {
    const t = fixture("valid/customization.json");
    t.unsupported = [{ feature, reason: "No." }];
    if (!t.options.some((o: Obj) => o.key === key)) {
      t.options.push({ key, type: "select", label: "Size", choices: [{ id: "mini", label: "Mini" }, { id: "large", label: "Large" }] });
    }
    expect(pm(checkTemplate(t))).toEqual(one("/unsupported/0/feature", "template has this option"));
    t.options = t.options.filter((o: Obj) => o.key !== key);
    expect(checkTemplate(t)).toEqual([]);
  });

  it("reports a preset missing colours in both modes twice", () => {
    const t = fixture("valid/customization.json");
    const p = t.options.find((o: Obj) => o.type === "palette");
    delete p.presets[0].dark.foreground;
    delete p.presets[0].light.mutedForeground;
    expect(checkTemplate(t).map((i) => i.path)).toEqual(["/options/3/presets/0/dark", "/options/3/presets/0/light"]);
  });
});

const tpl = fixture("valid/customization.json") as { options: Obj[] };
const val = (key: string, v: unknown, template = tpl) =>
  pm(checkValues(template, { serverName: "My Server", [key]: v }, { skipMissingImages: true }));

describe("values", () => {
  it("choice-like values", () => {
    expect(val("theme", "light")).toEqual([]);
    expect(val("titleFont", "pixel")).toEqual([]);
    expect(val("logoPosition", "center")).toEqual([]);
    for (const [key, bad] of [
      ["theme", "sepia"],
      ["theme", 1],
      ["titleFont", "heebo"],
      ["bodyFont", null],
      ["logoPosition", "bottom"],
    ] as const) {
      expect(val(key, bad), `${key} ${bad}`).toEqual(one(`/values/${key}`, "must be one of the choices"));
    }
  });

  it("palette values", () => {
    expect(val("palette", {})).toEqual([]);
    expect(val("palette", { dark: { background: "#000000" } })).toEqual([]);
    expect(val("palette", { dark: {}, light: { foreground: "#ABCDEF", border: "#123456" } })).toEqual([]);
    for (const bad of ["#000000", [], { dim: {} }, null]) {
      expect(val("palette", bad)).toEqual(one("/values/palette", "must be a palette: {dark, light}"));
    }
    expect(val("palette", { light: ["#000000"] })).toEqual(one("/values/palette/light", "must be an object of colours"));
    expect(val("palette", { dark: { glow: "#000000" } })).toEqual(one("/values/palette/dark/glow", "unknown colour"));
    expect(val("palette", { dark: { "a/b": "#000000" } })).toEqual(one("/values/palette/dark/a~1b", "unknown colour"));
    expect(val("palette", { dark: { foreground: "red" } })).toEqual(one("/values/palette/dark/foreground", "must be a #rrggbb colour"));
  });

  const DECLARED = ["welcome", "play", "news", "changelog", "widgets"];
  const sec = (order: [string, boolean][]): Obj[] => order.map(([id, visible]) => ({ id, visible }));
  const all = (v: boolean) => sec(DECLARED.map((id) => [id, v]));

  it("sections values", () => {
    expect(val("sections", all(true))).toEqual([]);
    expect(val("sections", sec([["news", false], ["play", true], ["widgets", true], ["welcome", false], ["changelog", true]]))).toEqual([]);
    expect(val("sections", {})).toEqual(one("/values/sections", "must be a list of sections"));
    let v = all(true);
    v[2] = { id: "news" };
    expect(val("sections", v)).toEqual(one("/values/sections/2", "must be a section: {id, visible}"));
    v = all(true);
    v[2] = { id: "news", visible: "yes" };
    expect(val("sections", v)).toEqual(one("/values/sections/2", "must be a section: {id, visible}"));
    expect(val("sections", [...all(true), { id: "store", visible: true }])).toEqual(one("/values/sections/5/id", "unknown section"));
    expect(val("sections", [...all(true), { id: "news", visible: true }])).toEqual(one("/values/sections/5/id", "section listed twice"));
    v = all(true);
    v.splice(3, 1);
    expect(val("sections", v)).toEqual(one("/values/sections", "missing section: changelog"));
    v = all(true);
    v[1]!.visible = false;
    expect(val("sections", v)).toEqual(one("/values/sections/1/visible", "this section can't be hidden"));
    expect(val("sections", sec([["play", true], ["welcome", true], ["news", true], ["changelog", true], ["widgets", true]]))).toEqual(
      one("/values/sections/0/id", "this section can't be moved"),
    );
  });

  it("holds a move back while the list has other problems", () => {
    const moved: [string, boolean][] = [["play", true], ["welcome", true], ["news", true], ["changelog", true]];
    const w = { id: "widgets", visible: true };
    expect(val("sections", sec(moved))).toEqual(one("/values/sections", "missing section: widgets"));
    expect(val("sections", [...sec(moved), { id: "store", visible: true }, w])).toEqual(one("/values/sections/4/id", "unknown section"));
    expect(val("sections", [...sec(moved), { id: "news", visible: true }, w])).toEqual(one("/values/sections/4/id", "section listed twice"));
    expect(val("sections", [...sec(moved), { id: "widgets" }])).toEqual(one("/values/sections/4", "must be a section: {id, visible}"));
    const v = [...sec(moved), w];
    v[0]!.visible = false;
    expect(val("sections", v)).toEqual([
      ["/values/sections/0/visible", "this section can't be hidden"],
      ["/values/sections/0/id", "this section can't be moved"],
    ]);
  });

  const wid = (list: unknown, template = tpl) => val("widgets", list, template);
  const w1 = (v: Obj) => wid([v]);
  const p = "/values/widgets/0";

  it("accepts good widgets", () => {
    expect(
      wid([
        { kind: "serverStatus", slot: "side", label: "Status" },
        { kind: "countdown", slot: "bottom", title: "Season 3", at: "2027-02-28T18:30:00Z", done: "Live now", hideWhenEnded: true },
        { kind: "discord", slot: "side", invite: "https://discord.gg/abc-DEF9", serverId: "123456789012345678", label: "Join us" },
        { kind: "trailer", slot: "bottom", url: "https://example.com/trailer", title: "Trailer" },
      ]),
    ).toEqual([]);
    expect(
      wid([
        { kind: "playerCount", slot: "side" },
        { kind: "discord", slot: "side", invite: "https://discord.com/invite/xy" },
        { kind: "countdown", slot: "side", title: "Leap", at: "2028-02-29T23:59:59Z" },
      ]),
    ).toEqual([]);
  });

  it("widget common rules", () => {
    expect(wid({})).toEqual(one("/values/widgets", "must be a list of widgets"));
    const w = { kind: "playerCount", slot: "side" };
    expect(wid([w, w, w, w, w])).toEqual(one("/values/widgets", "at most 4 widgets"));
    expect(wid(["x"])).toEqual(one(p, "must be a widget"));
    expect(wid([{ kind: "weather", slot: "side" }])).toEqual(one(`${p}/kind`, "unknown widget kind"));
    expect(wid([{ slot: "side" }])).toEqual(one(`${p}/kind`, "unknown widget kind"));
    expect(wid([{ kind: "playerCount", slot: "top" }])).toEqual(one(`${p}/slot`, "unknown slot"));
    expect(wid([{ kind: "playerCount" }])).toEqual(one(`${p}/slot`, "required field missing"));
    expect(wid([{ kind: "playerCount", slot: "side", title: "x" }])).toEqual(one(`${p}/title`, "unknown field"));
    const t = fixture("valid/customization.json") as { options: Obj[] };
    t.options.find((o) => o.type === "widgets")!.kinds = ["trailer"];
    expect(wid([{ kind: "playerCount", slot: "side" }], t)).toContainEqual([`${p}/kind`, "unknown widget kind"]);
  });

  it("widget text fields and countdown times", () => {
    expect(w1({ kind: "serverStatus", slot: "side", label: "x".repeat(41) })).toEqual(one(`${p}/label`, "must be a string of at most 40 characters"));
    expect(w1({ kind: "serverStatus", slot: "side", label: "é".repeat(40) })).toEqual([]);
    expect(w1({ kind: "discord", slot: "side", invite: "https://discord.gg/ab", label: 3 })).toEqual(
      one(`${p}/label`, "must be a string of at most 40 characters"),
    );
    const cd = (extra: Obj) => {
      const v: Obj = { kind: "countdown", slot: "side", title: "T", at: "2027-01-01T00:00:00Z" };
      for (const [k, x] of Object.entries(extra)) {
        if (x === null) delete v[k];
        else v[k] = x;
      }
      return w1(v);
    };
    expect(cd({ title: null })).toEqual(one(`${p}/title`, "required field missing"));
    expect(cd({ title: "  " })).toEqual(one(`${p}/title`, "required value is empty"));
    expect(cd({ title: "x".repeat(61) })).toEqual(one(`${p}/title`, "must be a string of at most 60 characters"));
    expect(cd({ done: "x".repeat(61) })).toEqual(one(`${p}/done`, "must be a string of at most 60 characters"));
    expect(cd({ hideWhenEnded: false })).toEqual([]);
    expect(cd({ hideWhenEnded: "yes" })).toEqual(one(`${p}/hideWhenEnded`, "must be a boolean"));
    expect(cd({ at: null })).toEqual(one(`${p}/at`, "required field missing"));
    for (const bad of [
      "2027-01-01 00:00:00Z",
      "2027-01-01T00:00:00",
      "2027-01-01T00:00:00+02:00",
      "2027-01-01T00:00:00.000Z",
      "2027-13-01T00:00:00Z",
      "2027-00-10T00:00:00Z",
      "2027-02-29T00:00:00Z",
      "2100-02-29T00:00:00Z",
      "2027-04-31T00:00:00Z",
      "2027-01-00T00:00:00Z",
      "2027-01-01T24:00:00Z",
      "2027-01-01T23:60:00Z",
      "2027-01-01T23:59:60Z",
      "2027-01-01T00:00:00Z\n",
      "٢٠٢٧-01-01T00:00:00Z",
      "0000-01-01T00:00:00Z",
      5,
    ]) {
      expect(cd({ at: bad }), String(bad)).toEqual(one(`${p}/at`, "must be a date and time in UTC"));
    }
    for (const ok of ["2000-02-29T12:00:00Z", "2027-12-31T23:59:59Z", "0001-01-01T00:00:00Z"]) {
      expect(isUtcDateTime(ok), ok).toBe(true);
      expect(cd({ at: ok })).toEqual([]);
    }
  });

  it("discord and trailer fields", () => {
    const dc = (invite: unknown, server?: string) => {
      const v: Obj = { kind: "discord", slot: "side", invite };
      if (invite === null) delete v.invite;
      if (server !== undefined) v.serverId = server;
      return w1(v);
    };
    expect(dc(null)).toEqual(one(`${p}/invite`, "required field missing"));
    for (const bad of [
      "http://discord.gg/abc",
      "https://discord.gg/a",
      "https://discord.gg/abc/def",
      "https://discord.gg/abc?x=1",
      "https://discord.com/abc",
      "https://discordapp.com/invite/abc",
      "https://evil.example/discord.gg/abc",
      "https://discord.gg/abc_def",
    ]) {
      expect(dc(bad), bad).toEqual(one(`${p}/invite`, "must be a Discord invite link"));
    }
    const ok = "https://discord.gg/abc";
    expect(dc(ok, "12345678901234567")).toEqual([]);
    expect(dc(ok, "12345678901234567890")).toEqual([]);
    for (const bad of ["1234567890123456", "123456789012345678901", "12345678901234567a", ""]) {
      expect(dc(ok, bad), bad).toEqual(one(`${p}/serverId`, "must be a Discord server ID"));
    }
    const tr = (url: unknown) => w1({ kind: "trailer", slot: "side", url });
    for (const good of ["https://www.youtube.com/watch?v=dQw4w9WgXcQ", "https://youtu.be/dQw4w9WgXcQ", "https://vimeo.com/76979871", "https://cdn.example.com/t.mp4"]) {
      expect(tr(good), good).toEqual([]);
    }
    for (const bad of ["http://youtu.be/x", "HTTPS://x", "javascript:alert(1)", "https://x y", 1]) {
      expect(tr(bad), String(bad)).toEqual(one(`${p}/url`, "must be an https link"));
    }
    expect(w1({ kind: "trailer", slot: "side" })).toEqual(one(`${p}/url`, "required field missing"));
  });

  it("media values in a preview", () => {
    const b64 = (n: number) => btoa("x".repeat(n));
    expect(val("background", `data:video/mp4;base64,${b64(30)}`)).toEqual([]);
    expect(val("background", `data:video/webm;base64,${b64(30)}`)).toEqual([]);
    expect(val("background", `data:image/png;base64,${b64(30)}`)).toEqual([]);
    expect(val("background", "blob:http://localhost/1234")).toEqual([]);
    expect(val("background", `data:image/gif;base64,${b64(3)}`)).toEqual(
      one("/values/background", "not a supported picture or video (accepted: png, jpeg, webp, mp4, webm)"),
    );
    expect(val("background", `data:video/quicktime;base64,${b64(3)}`)).toEqual(
      one("/values/background", "not a supported picture or video (accepted: png, jpeg, webp, mp4, webm)"),
    );
    expect(val("background", "https://cdn.example.com/bg.mp4")[0]?.[0]).toBe("/values/background");
    const t = fixture("valid/customization.json") as { options: Obj[] };
    const opt = t.options.find((o) => o.type === "media")!;
    opt.formats = ["png", "jpeg"];
    opt.maxBytes = 30;
    expect(val("background", `data:video/mp4;base64,${b64(3)}`, t)).toEqual(one("/values/background", "is a mp4 video; accepted: png, jpeg"));
    opt.formats = ["webm"];
    expect(val("background", `data:video/webm;base64,${b64(53)}`, t)).toEqual(
      one("/values/background", "file is 53 bytes, over the limit of 30 bytes"),
    );
    // An image option still refuses a video.
    expect(val("appIcon", `data:video/mp4;base64,${b64(3)}`)).toEqual(one("/values/appIcon", "not a PNG, JPEG or WebP image (accepted: png)"));
  });
});
