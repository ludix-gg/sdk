import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  LANGUAGES,
  applyDocumentLanguage,
  getLanguage,
  languageInfo,
  resolveLanguage,
  setLanguage,
  t,
  useLanguage,
} from "../src/i18n";
import { en } from "../src/i18n/en";
import { he } from "../src/i18n/he";
import { es as esTable } from "../src/i18n/es";
import { ptBR as ptBRTable } from "../src/i18n/pt-BR";

afterEach(() => {
  setLanguage("en");
  document.documentElement.removeAttribute("dir");
  document.documentElement.lang = "en";
});

describe("resolveLanguage", () => {
  it("prefers the stored choice", () => {
    expect(resolveLanguage("he", ["es-ES"], "en")).toBe("he");
    expect(resolveLanguage("pt-BR", [], "en")).toBe("pt-BR");
  });

  it("without a choice, takes the first system language it knows", () => {
    expect(resolveLanguage("", ["it-IT", "es-MX", "en-US"], "he")).toBe("es");
    expect(resolveLanguage("", ["iw-IL"], "en")).toBe("he");
    expect(resolveLanguage("", ["he"], "en")).toBe("he");
    expect(resolveLanguage("", ["pt-PT"], "en")).toBe("pt-BR");
    expect(resolveLanguage("", ["en-GB"], "he")).toBe("en");
  });

  it("maps the regional tags of German, French, Polish, Turkish and Russian to their language", () => {
    expect(resolveLanguage("", ["de-AT"], "en")).toBe("de");
    expect(resolveLanguage("", ["fr-CA"], "en")).toBe("fr");
    expect(resolveLanguage("", ["pl-PL"], "en")).toBe("pl");
    expect(resolveLanguage("", ["tr-TR"], "en")).toBe("tr");
    expect(resolveLanguage("", ["ru-UA"], "en")).toBe("ru");
  });

  it("an unknown stored choice falls through to the system language", () => {
    expect(resolveLanguage("it", ["es-ES"], "en")).toBe("es");
  });

  it("with no known system language, the customer's fallback, else English", () => {
    expect(resolveLanguage("", ["it-IT", "ja"], "he")).toBe("he");
    expect(resolveLanguage("", [], "pt-BR")).toBe("pt-BR");
    expect(resolveLanguage("", ["it"], "xx")).toBe("en");
    expect(resolveLanguage("", ["it"], "")).toBe("en");
  });
});

describe("LANGUAGES", () => {
  it("lists the languages by their own names, Hebrew right to left", () => {
    expect(LANGUAGES.map((l) => [l.id, l.label, l.dir, l.locale])).toEqual([
      ["en", "English", "ltr", "en-US"],
      ["he", "עברית", "rtl", "he-IL"],
      ["es", "Español", "ltr", "es-ES"],
      ["pt-BR", "Português (Brasil)", "ltr", "pt-BR"],
      ["de", "Deutsch", "ltr", "de-DE"],
      ["fr", "Français", "ltr", "fr-FR"],
      ["pl", "Polski", "ltr", "pl-PL"],
      ["tr", "Türkçe", "ltr", "tr-TR"],
      ["ru", "Русский", "ltr", "ru-RU"],
    ]);
  });
});

describe("t", () => {
  it("reads the current language's table", () => {
    expect(t("settings.title")).toBe(en["settings.title"]);
    setLanguage("he");
    expect(getLanguage()).toBe("he");
    expect(languageInfo().dir).toBe("rtl");
    expect(t("settings.title")).toBe(he["settings.title"]);
  });

  it("fills variables in any language", () => {
    setLanguage("he");
    expect(t("releaseNotes.version", { version: "2.1.0" })).toContain("2.1.0");
  });
});

describe("useLanguage", () => {
  it("re-renders when the language changes", () => {
    function Title() {
      useLanguage();
      return <h1>{t("settings.title")}</h1>;
    }
    render(<Title />);
    expect(screen.getByRole("heading").textContent).toBe(en["settings.title"]);
    act(() => setLanguage("he"));
    expect(screen.getByRole("heading").textContent).toBe(he["settings.title"]);
  });
});

describe("applyDocumentLanguage", () => {
  it("sets lang and dir on the root", () => {
    applyDocumentLanguage("he");
    expect(document.documentElement.lang).toBe("he");
    expect(document.documentElement.dir).toBe("rtl");
    applyDocumentLanguage("pt-BR");
    expect(document.documentElement.lang).toBe("pt-BR");
    expect(document.documentElement.dir).toBe("ltr");
  });
});

describe("the translations", () => {
  const tables = { he, es: esTable, "pt-BR": ptBRTable };
  const vars = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

  it("every key keeps exactly the English placeholders", () => {
    for (const [lang, table] of Object.entries(tables)) {
      for (const key of Object.keys(en) as (keyof typeof en)[]) {
        expect(vars(table[key]), `${lang} ${key}`).toEqual(vars(en[key]));
      }
    }
  });

  it("is really translated, not a copy of English", () => {
    for (const table of Object.values(tables)) {
      for (const key of ["play.ready", "settings.title", "progress.checking", "error.kind.DiskFull"] as const) {
        expect(table[key]).not.toBe(en[key]);
      }
    }
  });
});

describe("resolveLanguage matches tags loosely", () => {
  it("a fallback written in lower case (a template option id) still names the language", () => {
    expect(resolveLanguage("", ["it-IT"], "pt-br")).toBe("pt-BR");
  });

  it("a stored regional tag maps like a system one", () => {
    expect(resolveLanguage("he-IL", ["es-ES"], "en")).toBe("he");
  });
});

describe("Hebrew wording (reviewed)", () => {
  it("'launcher' is לאנצ'ר everywhere, never משגר", () => {
    const values = Object.values(he);
    expect(values.filter((v) => v.includes("משגר"))).toEqual([]);
    expect(he["settings.launcher"]).toBe("לאנצ'ר");
    expect(he["about.launcherVersion"]).toBe("גרסת הלאנצ'ר");
  });

  it("a release's notes are titled עדכון {version}", () => {
    expect(he["releaseNotes.patch"]).toBe("עדכון {version}");
  });
});
