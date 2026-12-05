import { afterEach, describe, expect, it } from "vitest";
import { formatBytePair, formatBytes, formatCount, formatDuration } from "../src/format";
import { formatReleaseDate } from "../src/components/ReleaseNotes";
import { ago } from "../src/components/NewsCards";
import { ltr, setLanguage, t } from "../src/i18n";

afterEach(() => setLanguage("en"));

const LRI = "⁦";
const PDI = "⁩";
const HEBREW = /[֐-׿]/;

describe("ltr", () => {
  it("leaves text alone in a left-to-right language", () => {
    expect(ltr("412 / 660 MB")).toBe("412 / 660 MB");
    setLanguage("es");
    expect(ltr("2.1.0")).toBe("2.1.0");
  });

  it("isolates it left to right in Hebrew, so numbers and versions keep their order", () => {
    setLanguage("he");
    expect(ltr("412 / 660 MB")).toBe(`${LRI}412 / 660 MB${PDI}`);
  });
});

describe("numbers follow the language, with Latin digits", () => {
  it("counts", () => {
    expect(formatCount(1204)).toBe("1,204");
    setLanguage("pt-BR");
    expect(formatCount(1204)).toBe("1.204");
    setLanguage("es");
    expect(formatCount(12045)).toBe("12.045");
    setLanguage("he");
    expect(formatCount(1204)).toBe("1,204");
  });

  it("sizes: the decimal separator is the language's; in Hebrew the size is isolated", () => {
    expect(formatBytes(8_400_000)).toBe("8.4 MB");
    setLanguage("pt-BR");
    expect(formatBytes(8_400_000)).toBe("8,4 MB");
    expect(formatBytePair(1_500_000_000, 2_500_000_000)).toEqual({ done: "1,5", total: "2,5 GB" });
    setLanguage("he");
    expect(formatBytes(8_400_000)).toBe(`${LRI}8.4 MB${PDI}`);
  });

  it("a progress line in Hebrew keeps 412 / 660 MB in order", () => {
    setLanguage("he");
    const line = t("progress.downloading", formatBytePair(412_000_000, 660_000_000));
    expect(line).toContain(`${LRI}412${PDI}`);
    expect(line).toContain(`${LRI}660 MB${PDI}`);
  });

  it("durations stay in English as before", () => {
    expect(formatDuration(30)).toBe("30 s");
    expect(formatDuration(3900)).toBe("1 h 5 min");
  });
});

describe("dates follow the language", () => {
  const iso = "2026-12-03T12:00:00Z";

  it("release dates", () => {
    expect(formatReleaseDate(iso)).toBe("Dec 3, 2026");
    setLanguage("es");
    expect(formatReleaseDate(iso)).toMatch(/dic/);
    setLanguage("he");
    expect(formatReleaseDate(iso)).toMatch(HEBREW);
  });

  it("relative news dates", () => {
    const now = Date.parse("2026-12-06T12:00:00Z"); // 3 days: 2 is "anteayer" in Spanish
    expect(ago(iso, now)).toBe("3 days ago");
    setLanguage("es");
    expect(ago(iso, now)).toMatch(/hace/);
    setLanguage("pt-BR");
    expect(ago(iso, now)).toMatch(/há/);
  });
});

describe("speed", () => {
  it("the whole speed, unit and /s included, is one left-to-right run in Hebrew", async () => {
    const { formatSpeed } = await import("../src/format");
    expect(formatSpeed(8_400_000)).toBe("8.4 MB/s");
    setLanguage("he");
    expect(formatSpeed(8_400_000)).toBe(`${LRI}8.4 MB/s${PDI}`);
  });
});

describe("relative dates", () => {
  it("drop the count Chromium adds after a Hebrew dual ('לפני שבועיים (2)')", () => {
    const real = Intl.RelativeTimeFormat.prototype.format;
    Intl.RelativeTimeFormat.prototype.format = function () {
      return "לפני שבועיים (2)";
    };
    try {
      setLanguage("he");
      expect(ago("2026-11-21T00:00:00Z", Date.parse("2026-12-05T00:00:00Z"))).toBe("לפני שבועיים");
    } finally {
      Intl.RelativeTimeFormat.prototype.format = real;
    }
  });
});
