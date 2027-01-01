// @vitest-environment node
// Fixed game args and settings targets: the shared cases in spec/vectors/targets.json (also run by the core and
// validate.py) and the release-file path rule (paths.json).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  checkConfig,
  checkTemplate,
  checkValues,
  crossErrors,
  gameArgsErrors,
  isFilePath,
  launchVarsErrors,
  optionSettingsErrors,
  registryKeyErrors,
  type CheckError,
} from "../src/index";
import { validateLaunchOption } from "../src/check";

const spec = join(fileURLToPath(new URL(".", import.meta.url)), "../../../spec");
const load = (p: string) => JSON.parse(readFileSync(join(spec, p), "utf8"));
type Cases<K extends string> = Record<K, { valid: any[]; invalid: any[] }>; // eslint-disable-line @typescript-eslint/no-explicit-any
const V: Cases<"args" | "registryKey" | "option" | "cross" | "launchVars"> = load("vectors/targets.json");
const P: Cases<"file"> = load("vectors/paths.json");
type Obj = Record<string, unknown>;

const run = (f: (out: CheckError[]) => void) => {
  const out: CheckError[] = [];
  f(out);
  return out;
};

const varKeys = (c: Obj) => ((c.launchVars as { key: string }[] | undefined) ?? []).map((v) => v.key);

describe("fixed args", () => {
  it.each(V.args.valid)("valid %j", (c: Obj) => {
    expect(run((o) => gameArgsErrors(o, "", c.args as string[], c.settings as string[], varKeys(c)))).toEqual([]);
  });
  it.each(V.args.invalid)("invalid %j", (c: Obj) => {
    expect(run((o) => gameArgsErrors(o, "", c.args as string[], c.settings as string[], varKeys(c)))).toEqual([
      { path: c.path, message: c.message },
    ]);
  });
});

describe("channel values", () => {
  it.each(V.launchVars.valid.map((l) => [l]))("valid %j", (l: unknown) => {
    expect(run((o) => launchVarsErrors(o, "", l))).toEqual([]);
  });
  it.each(V.launchVars.invalid)("invalid %j", (c: Obj) => {
    expect(run((o) => launchVarsErrors(o, "", c.launchVars))).toEqual([{ path: c.path, message: c.message }]);
  });
  it("checkValues and checkConfig check them with the args", () => {
    const template = load("templates/valid/settings-targets.json");
    const game = {
      id: "main",
      registryKey: "Studio\\Game",
      args: ["--server={channel.server}", "{channel.nope}"],
      launchVars: [{ key: "server", default: "a\nb" }, { key: "server", default: "" }, { key: 5 }] as never,
    };
    expect(checkValues(template, { serverName: "X" }, { games: [game], skipMissingImages: true })).toEqual([
      { path: "/games/0/launchVars/0/default", message: "must be at most 200 characters with no control characters" },
      { path: "/games/0/launchVars/1/key", message: "duplicate key" },
      { path: "/games/0/launchVars/2/key", message: "must be 1-64 letters, digits, underscores or hyphens, starting with a letter" },
      { path: "/games/0/args/1", message: 'unknown channel value "nope"' },
    ]);
    const good = { ...game, args: ["--server={channel.server}"], launchVars: [{ key: "server", default: "live.example.com" }] };
    expect(checkValues(template, { serverName: "X" }, { games: [good], skipMissingImages: true })).toEqual([]);
    const config = {
      template: { id: "settings-targets", version: "1.0.0" },
      values: {},
      system: {
        cdn: "https://cdn.example.com",
        launcher: { project: "p", channel: "live" },
        games: [{ id: "main", project: "p", publicKey: "k", channel: "live", exe: "g.exe", installDir: "G",
                  args: ["{channel.server}", "{channel.ghost}"], launchVars: [{ key: "server", default: "" }] }],
      },
    };
    expect(checkConfig(config)).toEqual([{ path: "/system/games/0/args/1", message: 'unknown channel value "ghost"' }]);
  });
  it("checkValues and checkConfig check a system's own args", () => {
    const systems = { macos: { exe: "G.app" }, linux: { args: ["{channel.server}", "{nope}"] } };
    const game = { id: "main", launchVars: [{ key: "server", default: "" }], systems };
    expect(
      checkValues(load("templates/valid/settings-targets.json"), { serverName: "X" }, { games: [{ ...game, registryKey: "Studio\\Game" }], skipMissingImages: true }),
    ).toEqual([{ path: "/games/0/systems/linux/args/1", message: 'unknown setting "nope"' }]);
    const config = (systems: unknown) => ({
      template: { id: "settings-targets", version: "1.0.0" },
      values: {},
      system: {
        cdn: "https://cdn.example.com",
        launcher: { project: "p", channel: "live" },
        games: [{ ...game, project: "p", publicKey: "k", channel: "live", exe: "g.exe", installDir: "G", systems }],
      },
    });
    expect(checkConfig(config(systems))).toEqual([]);
    expect(checkConfig(config({ linux: { args: ["{"] } }))).toEqual([{ path: "/system/games/0/systems/linux/args/0", message: "unmatched brace" }]);
    expect(checkConfig(config({ mac: {} }))).not.toEqual([]);
  });
  it("checkConfig takes system windows for a game, and no other", () => {
    const config = (system: string) => ({
      template: { id: "settings-targets", version: "1.0.0" },
      values: {},
      system: {
        cdn: "https://cdn.example.com",
        launcher: { project: "p", channel: "live" },
        games: [{ id: "main", project: "p", publicKey: "k", channel: "live", exe: "g.exe", installDir: "G", system }],
      },
    });
    expect(checkConfig(config("windows"))).toEqual([]);
    expect(checkConfig(config("linux")).map((e) => e.path)).toEqual(["/system/games/0/system"]);
  });
});

describe("registry keys", () => {
  it.each(V.registryKey.valid)("valid %s", (k: string) => {
    expect(run((o) => registryKeyErrors(o, "/k", k))).toEqual([]);
  });
  it.each(V.registryKey.invalid)("invalid %j", (c: Obj) => {
    expect(run((o) => registryKeyErrors(o, "/k", c.value))).toEqual([{ path: "/k", message: c.message }]);
  });
});

describe("option declarations", () => {
  it.each(V.option.valid)("valid %j", (lo: Obj) => {
    expect(validateLaunchOption(lo)).toBe(true);
    expect(run((o) => optionSettingsErrors(o, "", lo))).toEqual([]);
  });
  it.each(V.option.invalid)("invalid %j", (c: Obj) => {
    expect(validateLaunchOption(c.option)).toBe(true);
    expect(run((o) => optionSettingsErrors(o, "", c.option as Obj))).toContainEqual({ path: c.path, message: c.message });
  });
});

describe("cross rules", () => {
  const pairs = (opts: Obj[]) => opts.map((lo, i) => [i, lo] as [number, Obj]);
  it.each(V.cross.valid)("valid %j", (c: { game: Obj; options: Obj[] }) => {
    expect(run((o) => crossErrors(o, "", c.game.registryKey as string | undefined, pairs(c.options), c.game.args as string[]))).toEqual([]);
  });
  it.each(V.cross.invalid)("invalid %j", (c: { game: Obj; options: Obj[]; path: string; message: string }) => {
    expect(run((o) => crossErrors(o, "", c.game.registryKey as string | undefined, pairs(c.options), c.game.args as string[]))).toEqual([
      { path: c.path, message: c.message },
    ]);
  });
});

describe("file path rule", () => {
  it.each(P.file.valid)("valid %j", (p: string) => expect(isFilePath(p)).toBe(true));
  it.each(P.file.invalid)("invalid %j", (p: string) => expect(isFilePath(p)).toBe(false));
});

describe("checkValues with games", () => {
  const template = load("templates/valid/settings-targets.json");
  it("takes gameIds or games", () => {
    expect(() => checkValues(template, { serverName: "X" }, { gameIds: ["main"], games: [{ id: "main" }] })).toThrow();
  });
  it("checks args, registry key and targets of each game", () => {
    const good = [{ id: "main", args: ["connect", "/p11901", "{language}"], registryKey: "Studio\Game" }];
    expect(checkValues(template, { serverName: "X" }, { games: good, skipMissingImages: true })).toEqual([]);
    const bad = [{ id: "main", args: ["connect", "{language}", "{nope}", "{"], registryKey: "Microsoft" }];
    expect(checkValues(template, { serverName: "X" }, { games: bad })).toEqual([
      { path: "/games/0/args/2", message: 'unknown setting "nope"' },
      { path: "/games/0/args/3", message: "unmatched brace" },
      { path: "/games/0/registryKey", message: '"Microsoft" is reserved for Windows or Ludix' },
    ]);
    // null (the server's "no key") counts as absent.
    expect(checkValues(template, { serverName: "X" }, { games: [{ id: "main", registryKey: null }] })).toEqual([
      { path: "/values/launchOptions/2/target", message: "the game has no registry key" },
    ]);
    expect(checkValues(template, { serverName: "X" }, { games: [{ id: "main" }] })).toEqual([
      { path: "/values/launchOptions/2/target", message: "the game has no registry key" },
    ]);
  });
  it("template and config checks run the rules", () => {
    expect(checkTemplate(template)).toEqual([]);
    const cfg = load("templates/valid/settings-targets.json");
    cfg.options[1].default[0].target.file = "../x.ini";
    expect(checkTemplate(cfg)).toEqual([
      { path: "/options/1/default/0/target/file", message: "must be a relative path with / separators inside the install folder" },
    ]);
    const config = {
      template: { id: "settings-targets", version: "1.0.0" },
      values: {},
      system: {
        cdn: "https://cdn.example.com",
        launcher: { project: "p", channel: "live" },
        games: [{ id: "main", project: "p", publicKey: "k", channel: "live", exe: "g.exe", installDir: "G", args: ["{"], registryKey: "Ludix" }],
      },
    };
    expect(checkConfig(config)).toEqual([
      { path: "/system/games/0/args/0", message: "unmatched brace" },
      { path: "/system/games/0/registryKey", message: '"Ludix" is reserved for Windows or Ludix' },
    ]);
  });
});
