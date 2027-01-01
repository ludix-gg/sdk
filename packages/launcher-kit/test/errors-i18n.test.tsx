import { render, screen } from "@testing-library/react";
import { LudixError } from "@ludix/sdk";
import { afterEach, describe, expect, it } from "vitest";
import { ProgressBar } from "../src/components/ProgressBar";
import { ProgressLine } from "../src/components/ProgressLine";
import { errorText, localError } from "../src/i18n/errors";
import { setLanguage, t } from "../src/i18n";
import { fakeGame } from "./fakes";

afterEach(() => setLanguage("en"));

const diskFull = () => new LudixError("DiskFull", "os error 112: not enough space on C:\\Games");

describe("errorText", () => {
  it("in English, the core's own message, as before", () => {
    expect(errorText(diskFull())).toEqual({ text: "os error 112: not enough space on C:\\Games" });
  });

  it("in another language, the error kind's text, with the core's message as detail", () => {
    setLanguage("es");
    expect(errorText(diskFull())).toEqual({
      text: t("error.kind.DiskFull"),
      detail: "os error 112: not enough space on C:\\Games",
    });
  });

  it("every error kind has a text", () => {
    for (const kind of ["NotConfigured", "GameRunning", "Busy", "Cancelled", "Network", "BadSignature", "Damaged", "FileLocked",
      "DiskFull", "Io", "Invalid", "AccessEnded", "Unavailable"] as const) {
      expect(t(`error.kind.${kind}`)).not.toMatch(/^error\./);
    }
  });

  it("AccessEnded shows the native message; its kind text is the our-fault text, never a new sentence", () => {
    const ended = new LudixError("AccessEnded", "Your Beta access has ended.");
    expect(errorText(ended)).toEqual({ text: "Your Beta access has ended." });
    expect(t("error.kind.AccessEnded")).toBe("Something went wrong on our side. Try again.");
  });

  it("the kit's own errors are written in the current language and shown as they are", () => {
    setLanguage("pt-BR");
    const e = localError("Invalid", "error.prefsNotLoaded");
    expect(e.message).toBe(t("error.prefsNotLoaded"));
    expect(errorText(e)).toEqual({ text: t("error.prefsNotLoaded") });
  });
});

describe("progress errors", () => {
  it("a game that isn't on the server says only that, in every language", () => {
    const e = new LudixError("Unavailable", "This game isn't available right now. Try again later.");
    const { rerender } = render(<ProgressBar game={fakeGame({ state: "error", error: e })} />);
    expect(screen.getByRole("alert").textContent).toBe("This game isn't available right now. Try again later.");
    setLanguage("es");
    rerender(<ProgressBar game={fakeGame({ state: "error", error: e })} />);
    expect(screen.getByRole("alert").textContent).toBe(t("error.kind.Unavailable"));
  });

  it("ProgressBar shows the translated kind with the core's message as title", () => {
    setLanguage("he");
    render(<ProgressBar game={fakeGame({ state: "error", error: diskFull() })} />);
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent(`${t("error.title")}: ${t("error.kind.DiskFull")}`);
    expect(alert).toHaveAttribute("title", "os error 112: not enough space on C:\\Games");
  });

  it("ProgressLine in English is unchanged", () => {
    render(<ProgressLine game={fakeGame({ state: "error", error: diskFull() })} />);
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("Update failed: os error 112: not enough space on C:\\Games");
    expect(alert).not.toHaveAttribute("title");
  });
});
