// A customer's option values, checked against their template: the port of `_check_values` in
// templates/ludix_templates/validate.py (with `_check_list_entry` and the launch option rules), for the console's
// live preview. The build stays the gate; this tells the editor early. The one difference is images: the build
// reads files next to the config, while the preview gets URLs (see `previewImageProblem`).
import {
  checkLaunchOptions,
  checkListEntry,
  isHttpUrl,
  MAX_URL_LENGTH,
  schemaErrors,
  validateLaunchOption,
  type CheckError,
  type Obj,
} from "./check";
import { codePointLength } from "./pattern";

/** At most this many launch options in a value (`MAX_LAUNCH_OPTIONS` in validate.py). */
export const MAX_LAUNCH_OPTIONS = 10;

/** The part of a template.json `checkValues` reads; the template itself is assumed to pass `checkTemplate`. */
export interface TemplateOptions {
  options: Obj[];
}

const COLOR = /^#[0-9a-fA-F]{6}$/;
const DATA_IMAGE = /^data:(image\/[a-z0-9.+-]+)((?:;[a-z0-9=._+-]+)*),(.*)$/is;
const FORMAT: Record<string, string> = { "image/png": "png", "image/jpeg": "jpeg", "image/webp": "webp" };
const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]"]);

function isLoopback(url: string): boolean {
  try {
    const h = new URL(url).hostname.toLowerCase().replace(/\.$/, "");
    return LOOPBACK.has(h) || h.endsWith(".localhost");
  } catch {
    return false;
  }
}

/**
 * Why `v` cannot stand for image option `opt` in a preview, or undefined. Accepted: a `data:image/…` URL in one of
 * the option's formats (an icon: png) within its `maxBytes`, a `blob:` URL, an https URL (http only on a loopback
 * host, like a local CDN), at most `MAX_URL_LENGTH` characters for blob and http(s).
 */
export function previewImageProblem(v: unknown, opt: Obj): string | undefined {
  if (typeof v !== "string" || v === "") return "must be an image URL (data:image/, blob: or https)";
  const allowed = opt.type === "icon" ? ["png"] : ((opt.formats as string[] | undefined) ?? []);
  const data = DATA_IMAGE.exec(v);
  if (data) {
    const fmt = FORMAT[data[1]!.toLowerCase()];
    if (!fmt) return `not a PNG, JPEG or WebP image (accepted: ${allowed.join(", ")})`;
    if (!allowed.includes(fmt)) return `is a ${fmt} image; accepted: ${allowed.join(", ")}`;
    const max = opt.type === "icon" ? undefined : (opt.maxBytes as number | undefined);
    if (max !== undefined && /;base64$/i.test(data[2]!)) {
      const b64 = data[3]!.replace(/\s/g, "");
      const size = Math.floor((b64.length * 3) / 4) - (b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0);
      if (size > max) return `file is ${size} bytes, over the limit of ${max} bytes`;
    }
    return undefined;
  }
  if (codePointLength(v) > MAX_URL_LENGTH) return `URL is longer than ${MAX_URL_LENGTH} characters`;
  if (/^blob:https?:\/\/\S+$/.test(v)) return undefined;
  if (/^https:\/\/\S+$/.test(v)) return undefined;
  if (/^http:\/\/\S+$/.test(v) && isLoopback(v)) return undefined;
  return "must be a data:image/, blob: or https URL";
}

/**
 * Check `values` (a config's `values`, images as URLs) against `template`: unknown keys, required values, each
 * value's type and limits, list entries and launch options. Paths are `/values/<key>[/…]`, as the build reports
 * them; messages are validate.py's. Returns an empty list when the values are good.
 */
export function checkValues(template: TemplateOptions, values: unknown): CheckError[] {
  if (typeof values !== "object" || values === null || Array.isArray(values)) {
    return [{ path: "/values", message: "values must be an object" }];
  }
  const v = values as Obj;
  const out: CheckError[] = [];
  const options = new Map(template.options.map((o) => [o.key as string, o]));
  for (const key of Object.keys(v)) {
    if (!options.has(key)) out.push({ path: `/values/${key}`, message: "unknown option" });
  }
  for (const [key, opt] of options) {
    const p = `/values/${key}`;
    if (!Object.hasOwn(v, key) || v[key] === undefined) {
      // A template default is checked by checkTemplate.
      if (!Object.hasOwn(opt, "default") && opt.required) out.push({ path: p, message: "required value missing" });
      continue;
    }
    const x = v[key];
    switch (opt.type) {
      case "text":
        if (typeof x !== "string" || codePointLength(x) > (opt.maxLength as number)) {
          out.push({ path: p, message: `must be a string of at most ${opt.maxLength} characters` });
        } else if (opt.required && x.trim() === "") {
          out.push({ path: p, message: "required value is empty" });
        }
        break;
      case "color":
        if (typeof x !== "string" || !COLOR.test(x)) out.push({ path: p, message: "must be a #rrggbb colour" });
        break;
      case "url":
        if (!isHttpUrl(x)) out.push({ path: p, message: "must be an http or https URL" });
        break;
      case "bool":
        if (typeof x !== "boolean") out.push({ path: p, message: "must be a boolean" });
        break;
      case "select":
        if (!(opt.choices as { id: string }[]).some((c) => c.id === x)) {
          out.push({ path: p, message: "must be one of the choices" });
        }
        break;
      case "image":
      case "icon": {
        const problem = previewImageProblem(x, opt);
        if (problem) out.push({ path: p, message: problem });
        break;
      }
      case "list":
        if (!Array.isArray(x)) {
          out.push({ path: p, message: "must be a list" });
          break;
        }
        if (x.length > (opt.maxItems as number)) out.push({ path: p, message: `at most ${opt.maxItems} entries allowed` });
        x.forEach((entry, j) => checkListEntry(out, `${p}/${j}`, entry, opt.item as Obj[]));
        break;
      case "launchOptions": {
        if (!Array.isArray(x)) {
          out.push({ path: p, message: "must be a list" });
          break;
        }
        if (x.length > MAX_LAUNCH_OPTIONS) {
          out.push({ path: p, message: `at most ${MAX_LAUNCH_OPTIONS} launch options allowed` });
        }
        const good = new Set<number>();
        x.forEach((entry, j) => {
          const errs = schemaErrors(validateLaunchOption, entry, `${p}/${j}`);
          if (errs.length) out.push(...errs);
          else good.add(j);
        });
        checkLaunchOptions(out, p, x as Obj[], good);
        break;
      }
    }
  }
  return out;
}
