// Regenerates the API reference into a temp dir and fails if it differs from docs/sdk/api.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const pkg = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const committed = resolve(pkg, "../../docs/sdk/api");
// The checkout's .tmp-test, never the system temp folder (on Windows that is on C:).
const tmp = mkdtempSync(join(resolve(pkg, "../../.tmp-test"), "ludix-sdk-docs-"));

function files(dir, base = dir) {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? files(p, base) : [relative(base, p).replaceAll("\\", "/")];
  }).sort();
}
const norm = (p) => readFileSync(p, "utf8").replaceAll("\r\n", "\n");

try {
  const typedoc = resolve(pkg, "node_modules/typedoc/bin/typedoc");
  execFileSync(process.execPath, [typedoc, "--out", tmp], { cwd: pkg, stdio: "inherit" });
  const a = files(committed);
  const b = files(tmp);
  const problems = [];
  for (const f of new Set([...a, ...b])) {
    if (!a.includes(f)) problems.push(`missing from docs/sdk/api: ${f}`);
    else if (!b.includes(f)) problems.push(`stale file in docs/sdk/api: ${f}`);
    else if (norm(join(committed, f)) !== norm(join(tmp, f))) problems.push(`out of date: ${f}`);
  }
  if (problems.length) {
    console.error(problems.join("\n"));
    console.error("\nAPI docs are stale. Run `pnpm --filter @ludix/sdk docs` and commit the result.");
    process.exitCode = 1;
  } else console.log("API docs are up to date.");
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
