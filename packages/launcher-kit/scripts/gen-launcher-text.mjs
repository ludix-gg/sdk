// Writes sdk/spec/launcher-text.json and languages.json from the kit's tables, and the spec crate's copies of them:
// `pnpm gen:launcher-text`. test/launcher-text.test.tsx and test/languages.test.ts fail while a file is stale.
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
// vitest bundles Vite; the kit has no direct vite dependency.
import { createViteServer as createServer } from "vitest/node";

const kit = join(dirname(fileURLToPath(import.meta.url)), "..");
const vite = await createServer({ root: kit, configFile: false, logLevel: "silent", server: { middlewareMode: true, hmr: false } });
try {
  const { launcherTextSpec } = await vite.ssrLoadModule("/src/i18n/text.ts");
  const { languagesSpec } = await vite.ssrLoadModule("/src/i18n/languages.ts");
  const root = join(kit, "..", "..");
  for (const [name, spec] of [["launcher-text.json", launcherTextSpec()], ["languages.json", languagesSpec()]]) {
    for (const dir of ["spec", join("crates", "spec", "schemas")]) {
      const out = join(root, dir, name);
      writeFileSync(out, `${JSON.stringify(spec, null, 2)}\n`);
      console.log(`wrote ${out}`);
    }
  }
  // The usual flag of each known language, for scripts/language-flags.mjs (which runs without the built kit).
  const out = join(kit, "src", "flag-data", "language-flags.json");
  writeFileSync(out, `${JSON.stringify(Object.fromEntries(languagesSpec().known.map((l) => [l.id, l.flag])), null, 2)}\n`);
  console.log(`wrote ${out}`);
} finally {
  await vite.close();
}
