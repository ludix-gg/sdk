// Writes sdk/spec/launcher-text.json from the kit's tables: `pnpm gen:launcher-text`.
// test/launcher-text.test.tsx fails while the file is stale.
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
// vitest bundles Vite; the kit has no direct vite dependency.
import { createViteServer as createServer } from "vitest/node";

const kit = join(dirname(fileURLToPath(import.meta.url)), "..");
const vite = await createServer({ root: kit, configFile: false, logLevel: "silent", server: { middlewareMode: true, hmr: false } });
try {
  const { launcherTextSpec } = await vite.ssrLoadModule("/src/i18n/text.ts");
  const out = join(kit, "..", "..", "spec", "launcher-text.json");
  writeFileSync(out, `${JSON.stringify(launcherTextSpec(), null, 2)}\n`);
  console.log(`wrote ${out}`);
} finally {
  await vite.close();
}
