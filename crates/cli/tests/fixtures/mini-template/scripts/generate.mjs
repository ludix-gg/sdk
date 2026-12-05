// The mini template's generator (a test fixture): what a template's scripts/generate.mjs writes, minimally.
//   src-tauri/launcher.config.json  the config, values with defaults, images left out, launchOptions on top
//   src/generated/config.ts         the values for the page
//   src/generated/assets/<key>.png  the image values, copied
// Usage: node scripts/generate.mjs --config <config.json>
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const flag = process.argv.indexOf("--config");
if (flag < 0 || !process.argv[flag + 1]) {
  console.error("usage: node scripts/generate.mjs --config <config.json>");
  process.exit(2);
}
const configPath = resolve(process.argv[flag + 1]);
const readJson = (p) => JSON.parse(readFileSync(p, "utf8"));
const config = readJson(configPath);
const template = readJson(join(root, "template.json"));

const values = {};
const imports = [];
mkdirSync(join(root, "src", "generated", "assets"), { recursive: true });
for (const o of template.options) {
  const v = o.key in config.values ? config.values[o.key] : o.default;
  if (v === undefined) continue;
  if (o.type === "icon") continue;
  if (o.type === "image") {
    const name = `${o.key}${extname(v)}`;
    try {
      copyFileSync(join(dirname(configPath), v), join(root, "src", "generated", "assets", name));
    } catch (e) {
      console.error(`generate.mjs: image ${o.key} (${v}) cannot be copied: ${e.message}`);
      process.exit(1);
    }
    imports.push(`import ${o.key} from "./assets/${name}";`);
    continue;
  }
  values[o.key] = v;
}
const { launchOptions = [], ...rest } = values;
const baked = { template: config.template, values: rest, system: config.system, launchOptions };
writeFileSync(join(root, "src-tauri", "launcher.config.json"), JSON.stringify(baked, null, 2) + "\n");
writeFileSync(
  join(root, "src", "generated", "config.ts"),
  `${imports.join("\n")}\nexport const config = ${JSON.stringify(rest, null, 2)};\n`,
);
