#!/usr/bin/env node
// Right-to-left readiness: fail on physical-direction styles that don't mirror under dir="rtl" (Hebrew).
//   node scripts/check-logical-css.mjs <folder> [<folder> …]     exit 1 and list file:line for each finding
// Flags Tailwind utilities (ml-, mr-, pl-, pr-, left-, right-, text-left/right, border-l/r, rounded-l/r/tl/…,
// float-left/right, also behind variants like hover: or md:, a bg-linear-to-r/l (or bg-gradient-to-r/l) without an rtl: partner or rtl:-scale-x-100 on the line) and inline/CSS left/right styles
// (left:, marginLeft:, padding-left: …). Use the logical forms (ms-, pe-, start-, end-, text-start, border-s,
// rounded-e …) or an rtl:/ltr: variant. A symmetric use (left-1/2 -translate-x-1/2) is allowed with a
// "logical-css-ok" comment on its line or the line above. Scans .ts, .tsx, .css, .mjs files.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

// Any variant chain in front (hover:, md:, data-[x=y]:, [&>svg]:, *:); one with rtl:/ltr: in it is a direction variant.
const VARIANTS = String.raw`((?:(?:[\w-]+(?:\[[^\]\s]*\])?|\[[^\]\s]*\]|\*):)*)`;
const DIRECTION_VARIANT = /(?:^|:)(?:rtl|ltr):/;
const UTILITY = new RegExp(
  String.raw`(?<![\w:/[\]*-])` + VARIANTS + String.raw`(-?(?:` +
    [
      String.raw`(?:m|p|scroll-m|scroll-p)[lr]-[\w./[\]-]+`,
      String.raw`(?:left|right)-[\w./[\]-]+`,
      String.raw`text-(?:left|right)`,
      String.raw`float-(?:left|right)`,
      String.raw`border-[lr](?:-[\w./[\]#-]+)?`,
      String.raw`rounded-(?:[lr]|tl|tr|bl|br)(?:-[\w./[\]-]+)?`,
    ].join("|") +
    String.raw`))(?![\w-])`,
  "g",
);
const GRADIENT = /(?<![\w:/[-])bg-(?:linear|gradient)-to-[lr](?![\w-])/g;
const STYLE = /(?<![\w-])(left|right|marginLeft|marginRight|paddingLeft|paddingRight|borderLeft\w*|borderRight\w*|(?:margin|padding|border)-(?:left|right)(?:-\w+)?)\s*:/g;
const OK = "logical-css-ok";

/** Findings `{line, token}` in one file's text. */
export function findPhysical(text) {
  const lines = text.split(/\r?\n/);
  const found = [];
  lines.forEach((line, i) => {
    if (line.includes(OK) || (i > 0 && lines[i - 1].includes(OK))) return;
    for (const m of line.matchAll(UTILITY)) {
      if (DIRECTION_VARIANT.test(m[1]) || /^(?:right-to-left|left-to-right)$/.test(m[2])) continue;
      found.push({ line: i + 1, token: m[0] });
    }
    for (const m of line.matchAll(GRADIENT)) {
      const other = m[0].endsWith("r") ? "l" : "r";
      // Mirrored by its rtl: partner, or by flipping the whole element (rtl:-scale-x-100).
      const partner = [`rtl:bg-linear-to-${other}`, `rtl:bg-gradient-to-${other}`, "rtl:-scale-x-100"];
      if (!partner.some((p) => line.includes(p))) found.push({ line: i + 1, token: m[0] });
    }
    for (const m of line.matchAll(STYLE)) {
      // A JS object key or a CSS declaration, not prose ("{eta} left").
      if (/^\s*$|[{,;(]\s*$/.test(line.slice(0, m.index))) found.push({ line: i + 1, token: `${m[1]}:` });
    }
  });
  return found.sort((a, b) => a.line - b.line);
}

const EXT = /\.(tsx?|css|mjs)$/;
const SKIP = new Set(["node_modules", "dist", "generated", "target", "gen"]);

/** Findings `{file, line, token}` in every source file under `dirs`. */
export function checkDirs(dirs) {
  const found = [];
  const walk = (dir) => {
    for (const name of readdirSync(dir).sort()) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) {
        if (!SKIP.has(name)) walk(path);
      } else if (EXT.test(name)) {
        for (const f of findPhysical(readFileSync(path, "utf8"))) found.push({ file: path, ...f });
      }
    }
  };
  for (const d of dirs) walk(d);
  return found;
}

if (process.argv[1]?.endsWith("check-logical-css.mjs")) {
  const dirs = process.argv.slice(2);
  if (!dirs.length) {
    console.error("usage: node check-logical-css.mjs <folder> [<folder> …]");
    process.exit(2);
  }
  const found = checkDirs(dirs);
  for (const f of found) console.error(`${f.file}:${f.line}: ${f.token} doesn't mirror right to left; use the logical form`);
  if (found.length) process.exit(1);
  console.log(`logical CSS: ok (${dirs.join(", ")})`);
}
