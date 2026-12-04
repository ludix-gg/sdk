// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

describe("styles.css", () => {
  it("paints Play and the progress fills with the accent gradient only while <html> has data-accent-fill", () => {
    expect(css).toMatch(/:root\[data-accent-fill\] \[data-lk-fill="play"\] \{[^}]*var\(--accent-fill\)[^}]*var\(--accent-fill-foreground\)/);
    expect(css).toMatch(/:root\[data-accent-fill\] \[data-lk-fill="bar"\] \{[^}]*background-image: var\(--accent-fill\)/);
  });
});
