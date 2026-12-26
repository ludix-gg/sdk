import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
// @ts-expect-error: a plain .mjs script without types
import { source } from "../scripts/gen-font-coverage.mjs";
import { applyFont, fontCovers, FONTS, fontStack, refreshLanguageFonts, SYSTEM_STACK, titleStyle } from "../src/fonts";
import { switchLanguage } from "../src/hooks/useLauncherLanguage";
import { configureLanguages, setLanguage, setTextOverrides } from "../src/i18n";
import { BUILT_IN } from "../src/i18n/text";

const font = (id: string) => FONTS.find((f) => f.id === id)!;
const css = (name: string) => document.documentElement.style.getPropertyValue(name);

describe("the font letter table", () => {
  it("is what the bundled font files hold (pnpm gen:font-coverage rewrites it)", () => {
    expect(readFileSync(join(__dirname, "..", "src", "font-coverage.ts"), "utf-8")).toBe(source());
  });

  it.each(FONTS.map((f) => [f.id, f] as const))("%s has every letter of the ready-made texts", (_, f) => {
    for (const [lang, texts] of Object.entries(BUILT_IN)) expect(fontCovers(f, Object.values(texts).join(" ")), lang).toBe(true);
  });
});

describe("titleStyle", () => {
  it.each(FONTS.filter((f) => f.kind === "display").map((f) => f.id))("%s: a Cyrillic name is all in the Windows font, a mixed one too", (id) => {
    expect(titleStyle(id, "Аврора")).toEqual({ fontFamily: SYSTEM_STACK });
    expect(titleStyle(id, "Aurora Онлайн")).toEqual({ fontFamily: SYSTEM_STACK });
  });

  it("leaves Latin and Hebrew names, digits and symbols in the title font", () => {
    for (const name of ["Aurora Online 2", "São Çeleste", "ממלכת האפר", "★ Nova ™ 🔥", ""]) expect(titleStyle("fantasy", name)).toEqual({});
  });

  it("judges the capitals, and letters written as a letter and a mark", () => {
    expect(titleStyle("scifi", "\u0131")).toEqual({}); // dotless i: its capital is I
    expect(titleStyle("fantasy", "Şahin")).toEqual({ fontFamily: SYSTEM_STACK });
    expect(titleStyle("fantasy", "S\u0327ahin")).toEqual({ fontFamily: SYSTEM_STACK });
  });

  it("takes the letter spacing out of joined letters", () => {
    expect(titleStyle("modern", "الشفق")).toEqual({ fontFamily: SYSTEM_STACK, letterSpacing: 0 });
  });
});

describe("the fonts of a customer's own language", () => {
  const own = (id: string, name: string, dir: "ltr" | "rtl" = "ltr") => ({ id, name, dir });
  beforeEach(() => {
    configureLanguages({ offered: [{ id: "en" }, own("nl", "Nederlands"), own("pl", "Polski"), own("ar", "العربية", "rtl")], fallback: "en" });
    applyFont("display", "fantasy");
    applyFont("text", "inter");
  });
  afterEach(() => {
    configureLanguages(undefined);
    setTextOverrides({});
    setLanguage("en");
    refreshLanguageFonts();
    document.documentElement.removeAttribute("style");
  });

  it("are the launcher's while they have its letters, the Windows font for all of it when they don't", () => {
    switchLanguage("nl", "en");
    expect([css("--lk-display"), css("--lk-body")]).toEqual([fontStack(font("fantasy")), fontStack(font("inter"))]);
    switchLanguage("pl", "en");
    expect(css("--lk-body")).toBe(fontStack(font("inter"))); // "Polski" alone has no letter Inter lacks
    setTextOverrides({ pl: { "play.error": "PONÓW PRÓBĘ" } });
    refreshLanguageFonts();
    expect([css("--lk-display"), css("--lk-body")]).toEqual([SYSTEM_STACK, SYSTEM_STACK]);
    switchLanguage("en", "en");
    expect([css("--lk-display"), css("--lk-body")]).toEqual([fontStack(font("fantasy")), fontStack(font("inter"))]);
  });

  it("leave a title in the title font when that has its letters", () => {
    switchLanguage("ar", "en");
    expect(css("--lk-display")).toBe(SYSTEM_STACK);
    expect(titleStyle("fantasy", "Frostveil")).toEqual({ fontFamily: fontStack(font("fantasy")) });
    expect(titleStyle("fantasy", "Аврора")).toEqual({ fontFamily: SYSTEM_STACK });
    switchLanguage("nl", "en");
    expect(titleStyle("fantasy", "Frostveil")).toEqual({});
  });

  it("stay so when the look's font changes, and mark joined letters", () => {
    switchLanguage("ar", "en");
    applyFont("display", "bold");
    expect(css("--lk-display")).toBe(SYSTEM_STACK);
    expect(document.documentElement).toHaveAttribute("data-joined-letters");
    switchLanguage("en", "en");
    expect(css("--lk-display")).toBe(fontStack(font("bold")));
    expect(document.documentElement).not.toHaveAttribute("data-joined-letters");
  });
});
