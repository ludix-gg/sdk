// Builds @ludix/launcher-kit (and @ludix/sdk, which its build builds first) unless both are already built; with
// `--force`, always. For packages that type-check, test or build against the kit's dist/ (a template, the demo): on a
// clean checkout dist/ does not exist yet.
//
// Usage (from the dependent package): node node_modules/@ludix/launcher-kit/scripts/ensure-built.mjs [--force]
//
// It runs the kit's own `build` script in the kit's folder, never `pnpm --filter`: the caller may be a staged copy
// (`ldx launcher build`), which is no package of the repo's pnpm workspace, and there `pnpm --filter` matches
// nothing and exits 0. Nor `pnpm run`: under sdk/ the nearest workspace is sdk's own, and pnpm may install it.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { delimiter, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// Node resolves the node_modules link, so this is the kit's real folder.
const kit = join(dirname(fileURLToPath(import.meta.url)), "..");
const force = process.argv.includes("--force");
const built = [join(kit, "dist", "index.d.ts"), join(kit, "..", "sdk", "dist", "index.d.ts")].every((f) => existsSync(f));
if (force || !built) {
  if (!force) console.log("@ludix/launcher-kit is not built yet: building it");
  const { build } = JSON.parse(readFileSync(join(kit, "package.json"), "utf8")).scripts;
  const path = [join(kit, "node_modules", ".bin"), process.env.PATH ?? process.env.Path ?? ""].join(delimiter);
  const env = { ...process.env, PATH: path };
  delete env.Path; // Windows: one PATH, ours
  const r = spawnSync(build, { cwd: kit, stdio: "inherit", shell: true, env });
  process.exit(r.status ?? 1);
}
