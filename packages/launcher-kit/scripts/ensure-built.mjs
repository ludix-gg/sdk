// Builds @ludix/launcher-kit (and @ludix/sdk, which its build builds first) unless both are already built.
// For packages that type-check or test against the kit's dist/ (a template, the demo): on a clean checkout
// dist/ does not exist yet. A dist/ that exists is used as is; `pnpm --filter @ludix/launcher-kit build`
// refreshes it.
//
// Usage (from the dependent package): node node_modules/@ludix/launcher-kit/scripts/ensure-built.mjs
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const kit = join(dirname(fileURLToPath(import.meta.url)), "..");
const built = [join(kit, "dist", "index.d.ts"), join(kit, "..", "sdk", "dist", "index.d.ts")].every((f) => existsSync(f));
if (!built) {
  console.log("@ludix/launcher-kit is not built yet: building it");
  const r = spawnSync("pnpm", ["--filter", "@ludix/launcher-kit", "build"], { stdio: "inherit", shell: true } /* from the caller's folder: its pnpm workspace */);
  process.exit(r.status ?? 1);
}
