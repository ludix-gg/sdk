// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

describe("styles.css", () => {
  it("paints Play and the progress fills with the accent gradient only while <html> has data-accent-fill", () => {
    expect(css).toMatch(/:root\[data-accent-fill\] \[data-lk-fill="play"\]:not\(\[data-lk-solid\] \*\) \{[^}]*var\(--accent-fill\)[^}]*var\(--accent-fill-foreground\)/);
    expect(css).toMatch(/:root\[data-accent-fill\] \[data-lk-fill="bar"\]:not\(\[data-lk-solid\] \*\) \{[^}]*background-image: var\(--accent-fill\)/);
  });

  it("bundles the Hebrew subsets of Heebo and Frank Ruhl Libre, after the Latin fonts", () => {
    for (const w of [400, 500, 600, 700, 800]) expect(css).toContain(`@import "@fontsource/heebo/hebrew-${w}.css";`);
    for (const w of [600, 800]) expect(css).toContain(`@import "@fontsource/frank-ruhl-libre/hebrew-${w}.css";`);
    // Heebo is also a text font (`font` option `heebo`), so its Latin subset is bundled; Frank Ruhl Libre is only a
    // Hebrew fallback.
    expect(css).not.toMatch(/@fontsource\/frank-ruhl-libre\/(index|latin)/);
    expect(css).not.toMatch(/@fontsource\/[a-z0-9-]+\/index/);
    expect(css).toMatch(/font-family: var\(--lk-body\);/);
    expect(css).toMatch(/--lk-body: "Inter", "Heebo", system-ui/);
    expect(css).toMatch(/--lk-display: "Inter Tight", "Heebo",/);
  });
});
