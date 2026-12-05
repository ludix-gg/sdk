// Lockstep version check: every workspace crate and every public package must
// match [workspace.package].version in the root Cargo.toml, except ldx (ludix-cli), which has its own.
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");
const errors = [];

// Value of `version = "x"` inside a TOML section, or "workspace" for `version.workspace = true`.
function tomlVersion(text, section) {
  let inSection = false;
  for (const line of text.split(/\r?\n/)) {
    const header = line.match(/^\s*\[([^\]]+)\]\s*$/);
    if (header) {
      inSection = header[1] === section;
      continue;
    }
    if (!inSection) continue;
    if (/^\s*version\.workspace\s*=\s*true/.test(line)) return "workspace";
    const m = line.match(/^\s*version\s*=\s*"([^"]+)"/);
    if (m) return m[1];
  }
  return undefined;
}

const rootToml = read("Cargo.toml");
const expected = tomlVersion(rootToml, "workspace.package");
if (!expected) {
  console.error("Cargo.toml: [workspace.package] has no version");
  process.exit(1);
}

// Internal crates in [workspace.dependencies] carry a version for crates.io; it must match too.
const wsDeps = rootToml.split(/^\[workspace\.dependencies\][ \t]*\r?$/m)[1]?.split(/^\[/m)[0] ?? "";
for (const m of wsDeps.matchAll(/^\s*([\w-]+)\s*=\s*\{[^}]*\bpath\s*=[^}]*\bversion\s*=\s*"([^"]+)"/gm)) {
  if (m[2] !== expected) errors.push(`[workspace.dependencies] ${m[1]}: found ${m[2]}, expected ${expected}`);
}

// Crates released on their own schedule, with their own tags: ldx (`ldx-v<version>`). They carry a literal
// version of their own instead of the workspace's.
const OWN_VERSION = new Set(["ludix-cli"]);
const SEMVER = /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/;

const members = [...rootToml.match(/members\s*=\s*\[([^\]]*)\]/)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
for (const dir of members) {
  const text = read(`${dir}/Cargo.toml`);
  const name = text.match(/^\s*name\s*=\s*"([^"]+)"/m)?.[1] ?? dir;
  const found = tomlVersion(text, "package");
  if (OWN_VERSION.has(name)) {
    if (found === "workspace" || !SEMVER.test(found ?? "")) {
      errors.push(`${name}: needs its own version (it is released separately), found ${found ?? "none"}`);
    }
    continue;
  }
  if (found !== "workspace" && found !== expected) {
    errors.push(`${name}: found ${found ?? "none"}, expected ${expected}`);
  }
}

for (const group of ["packages", "examples"]) {
  if (!existsSync(join(root, group))) continue;
  for (const entry of readdirSync(join(root, group), { withFileTypes: true })) {
    const file = `${group}/${entry.name}/package.json`;
    if (!entry.isDirectory() || !existsSync(join(root, file))) continue;
    const pkg = JSON.parse(read(file));
    if (pkg.private) continue;
    if (pkg.version !== expected) {
      errors.push(`${pkg.name}: found ${pkg.version ?? "none"}, expected ${expected}`);
    }
  }
}

if (errors.length) {
  console.error(errors.join("\n"));
  process.exit(1);
}
console.log(`all versions ${expected}`);
