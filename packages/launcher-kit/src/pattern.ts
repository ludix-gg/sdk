/**
 * The launch-option pattern dialect, shared by `checkTemplate` and the settings field so the two never
 * disagree. It is the subset that reads the same in the native core (Rust `regex`, ASCII mode), Python
 * `re.ASCII` (the build's gate) and JavaScript without the `u` flag: ASCII patterns only; `\w \d \s`
 * are ASCII classes; no nested `[` and no `&&`, `--` or `~~` inside a class (Rust reads those as set
 * operations); repetition bounds at most {@link MAX_REPEAT}. Lengths count code points, as the core does.
 */

/** Largest number allowed in a `{n}`, `{n,}` or `{n,m}` quantifier. */
export const MAX_REPEAT = 1000;

const BRACE = /^\{(\d+)(?:,(\d*))?\}/;

/** Why `src` is outside the shared dialect, or null. Does not compile it (see {@link compileLaunchPattern}). */
export function patternDialectProblem(src: string): string | null {
  if (!/^[\x00-\x7f]*$/.test(src)) return "patterns must be ASCII";
  let inClass = false;
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (c === "\\") {
      i++;
      continue;
    }
    if (inClass) {
      if (c === "]") inClass = false;
      else if (c === "[") return "a [ inside a character class must be escaped";
      else if (["&&", "--", "~~"].includes(src.slice(i, i + 2)))
        return `${src.slice(i, i + 2)} inside a character class is not supported`;
      continue;
    }
    if (c === "[") {
      inClass = true;
      if (src[i + 1] === "^") i++;
      if (src[i + 1] === "]") i++; // a leading ] is a literal
      continue;
    }
    if (c === "{") {
      const m = BRACE.exec(src.slice(i));
      if (m && [m[1], m[2]].some((n) => n !== undefined && n !== "" && Number(n) > MAX_REPEAT))
        return `repetition counts above ${MAX_REPEAT} are not supported`;
    }
  }
  return null;
}

/** The pattern as a whole-value matcher (`^(?:pattern)$`, no `u` flag), or null if it is outside the dialect. */
export function compileLaunchPattern(src: string): RegExp | null {
  if (patternDialectProblem(src)) return null;
  try {
    return new RegExp(`^(?:${src})$`);
  } catch {
    return null;
  }
}

/** Length in code points, as the core counts `maxLength`. */
export function codePointLength(s: string): number {
  return [...s].length;
}
