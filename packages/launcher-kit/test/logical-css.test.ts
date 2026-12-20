import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
// @ts-expect-error: a plain .mjs script without types
import { checkDirs, findPhysical } from "../scripts/check-logical-css.mjs";

// The checkout's .tmp-test, never the system temp folder (on Windows that is on C:).
const tmp = resolve(dirname(fileURLToPath(import.meta.url)), "../../../.tmp-test");

const lines = (src: string) => findPhysical(src).map((f: { line: number; token: string }) => `${f.line}:${f.token}`);

describe("findPhysical", () => {
  it("flags physical spacing, inset, alignment, border and radius utilities", () => {
    expect(lines(`<div className="ml-2 pr-8 right-3 -left-[5px] text-left border-l-2 rounded-r-sm" />`)).toEqual([
      "1:ml-2", "1:pr-8", "1:right-3", "1:-left-[5px]", "1:text-left", "1:border-l-2", "1:rounded-r-sm",
    ]);
  });

  it("passes logical utilities and direction variants", () => {
    expect(lines(`<div className="ms-2 pe-8 end-3 -start-[5px] text-start border-s-2 rounded-e-sm rtl:-scale-x-100 ltr:ml-1 rtl:mr-1" />`)).toEqual([]);
  });

  it("flags a one-way gradient unless it has an rtl partner", () => {
    expect(lines(`cn("bg-linear-to-r from-black")`)).toEqual(["1:bg-linear-to-r"]);
    expect(lines(`cn("bg-linear-to-r rtl:bg-linear-to-l from-black")`)).toEqual([]);
    expect(lines(`cn("bg-linear-to-r rtl:-scale-x-100 from-black")`)).toEqual([]);
  });

  it("flags inline left/right styles", () => {
    expect(lines(`<img style={{ left: 40, marginRight: 4 }} />`)).toEqual(["1:left:", "1:marginRight:"]);
    expect(lines(`.a { padding-left: 4px }`)).toEqual(["1:padding-left:"]);
  });

  it("an ok comment on the line or the line above allows it", () => {
    expect(lines(`<div className="left-1/2 -translate-x-1/2" /> {/* logical-css-ok: centred */}`)).toEqual([]);
    expect(lines(`// logical-css-ok: centred\n<div className="left-1/2 -translate-x-1/2" />`)).toEqual([]);
  });

  it("ignores words in prose", () => {
    expect(lines(`"progress.eta": "{eta} left",\n// the right edge of the rail`)).toEqual([]);
    expect(lines(`// in a right-to-left language; left-to-right text`)).toEqual([]);
  });
});

describe("checkDirs", () => {
  it("reports file:line for every finding under the folders", () => {
    const dir = mkdtempSync(join(tmp, "logical-css-"));
    mkdirSync(join(dir, "src"));
    writeFileSync(join(dir, "src", "A.tsx"), `export const A = () => <p className="ps-2" />;\n`);
    writeFileSync(join(dir, "src", "B.tsx"), `\nexport const B = () => <p className="pl-2" />;\n`);
    writeFileSync(join(dir, "src", "notes.md"), `ml-2 in prose`);
    const found = checkDirs([join(dir, "src")]);
    rmSync(dir, { recursive: true, force: true });
    expect(found.map((f: { file: string; line: number; token: string }) => `${f.file.slice(dir.length + 1).replace(/\\/g, "/")}:${f.line}:${f.token}`)).toEqual([
      "src/B.tsx:2:pl-2",
    ]);
  });
});

describe("the kit", () => {
  it("uses only logical direction styles", () => {
    const found = checkDirs([join(__dirname, "..", "src")]);
    expect(found.map((f: { file: string; line: number; token: string }) => `${f.file.split(/[\\/]src[\\/]/)[1]}:${f.line} ${f.token}`)).toEqual([]);
  });
});

describe("variant-prefixed utilities", () => {
  it("flags a physical utility behind any variant but rtl:/ltr:", () => {
    expect(lines(`<a className="hover:pl-2 md:ml-4 group-hover:mr-2 before:left-0 data-[x=y]:ml-2 [&>svg]:ml-2 *:ml-2" />`)).toEqual([
      "1:hover:pl-2", "1:md:ml-4", "1:group-hover:mr-2", "1:before:left-0", "1:data-[x=y]:ml-2", "1:[&>svg]:ml-2", "1:*:ml-2",
    ]);
  });

  it("passes direction variants, also behind other variants", () => {
    expect(lines(`<a className="rtl:mr-1 ltr:ml-1 md:rtl:mr-2 rtl:hover:pl-2" />`)).toEqual([]);
  });

  it("flags the older bg-gradient-to-r spelling", () => {
    expect(lines(`cn("bg-gradient-to-r from-black")`)).toEqual(["1:bg-gradient-to-r"]);
  });
});
