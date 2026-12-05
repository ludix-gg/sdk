// A stand-in for pnpm in `ldx launcher build` tests. Appends one JSON line per call to $FAKE_LOG
// ({argv, cwd, env}), fails the step named in $FAKE_FAIL ("frontend": `run ...`, "tauri": `exec tauri ...`) with
// exit 1, sleeps $FAKE_SLEEP_FRONTEND seconds in the frontend step, and for `exec tauri build` writes the installer
// where tauri would: <CARGO_TARGET_DIR>/[<--target>/]release/bundle/nsis/<productName>_<version>_<arch>-setup.exe (x64, x86 or arm64).
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const argv = process.argv.slice(2);
const env = {};
for (const k of ["CARGO_TARGET_DIR", "CARGO_PROFILE_RELEASE_STRIP", "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"]) {
  if (k in process.env) env[k] = process.env[k];
}
if (process.env.FAKE_LOG) appendFileSync(process.env.FAKE_LOG, JSON.stringify({ argv, cwd: process.cwd(), env }) + "\n");

const rest = argv.filter((a) => !a.startsWith("--config.")); // pnpm's own --config.<key>=<value> flags
const step = rest[0] === "exec" && rest[1] === "tauri" ? "tauri" : rest[0] === "run" ? "frontend" : "other";
if (step === "frontend" && process.env.FAKE_SLEEP_FRONTEND) {
  await new Promise((r) => setTimeout(r, Number(process.env.FAKE_SLEEP_FRONTEND) * 1000));
}
if (process.env.FAKE_FAIL === step) {
  console.error(`fake pnpm: ${step} fails`);
  process.exit(1);
}
if (step === "tauri" && rest[2] === "build" && process.env.FAKE_NO_INSTALLER !== "1") {
  const sep = rest.indexOf("--");
  const head = sep < 0 ? rest : rest.slice(0, sep); // what follows `--` goes to cargo
  const opt = (name) => (head.includes(name) ? head[head.indexOf(name) + 1] : undefined);
  const overrides = JSON.parse(readFileSync(opt("--config"), "utf8"));
  const conf = JSON.parse(readFileSync(join(process.cwd(), "src-tauri", "tauri.conf.json"), "utf8"));
  const product = overrides.productName ?? conf.productName;
  const version = overrides.version ?? conf.version;
  const target = opt("--target");
  const nsis = join(process.env.CARGO_TARGET_DIR, ...(target ? [target] : []), "release", "bundle", "nsis");
  mkdirSync(nsis, { recursive: true });
  // Tauri's NSIS arch names.
  const arch = { aarch64: "arm64", i686: "x86" }[(target ?? "x86_64").split("-")[0]] ?? "x64";
  writeFileSync(join(nsis, `${product}_${version}_${arch}-setup.exe`), "MZ fake installer");
}
