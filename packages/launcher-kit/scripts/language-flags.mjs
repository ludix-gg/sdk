// The flag pictures a launcher build needs, for a template's generate.mjs. Plain node: it runs before the kit is built.
import { readFileSync } from "node:fs";

const read = (name) => JSON.parse(readFileSync(new URL(`../src/flag-data/${name}`, import.meta.url), "utf8"));

/** Flag code -> SVG source, for the languages a (checked) `languages` value offers; undefined when it shows none. */
export function languageFlags(languages) {
  if (languages?.flags !== true) return undefined;
  const usual = read("language-flags.json");
  const pictures = read("flags.json");
  const codes = languages.offered.map(({ id, flag }) => (flag === undefined ? usual[id] : flag));
  const out = Object.fromEntries(codes.filter((c) => c && Object.hasOwn(pictures, c)).map((c) => [c, pictures[c]]));
  return Object.keys(out).length > 0 ? out : undefined;
}
