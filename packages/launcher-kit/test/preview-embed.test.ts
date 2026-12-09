import { afterEach, describe, expect, it, vi } from "vitest";
import { installPreviewEmbed, PREVIEW_WINDOWS, previewOverridesFromUrl } from "../src/mock/embed";
import { getLanguage, setLanguage } from "../src/i18n";
import { setPreviewLanguage } from "../src/hooks/useLauncherLanguage";

describe("previewOverridesFromUrl", () => {
  it("reads every option the site may set", () => {
    expect(
      previewOverridesFromUrl("?windowSize=compact&accent=%23ff3366&titleFont=scifi&serverName=Nova&tagline=Hi&showName=1"),
    ).toEqual({ windowSize: "compact", accent: "#ff3366", titleFont: "scifi", serverName: "Nova", tagline: "Hi", showName: true });
  });

  it("takes a bare hex and showName=0", () => {
    expect(previewOverridesFromUrl("?accent=abc&showName=0")).toEqual({ accent: "#abc", showName: false });
  });

  it("ignores bad values", () => {
    expect(
      previewOverridesFromUrl(
        `?windowSize=huge&accent=red&titleFont=comic&serverName=${"x".repeat(41)}&tagline=${"y".repeat(61)}&showName=yes`,
      ),
    ).toEqual({});
    expect(previewOverridesFromUrl("?serverName=%20%20")).toEqual({});
  });

  it("knows every window size", () => {
    expect(PREVIEW_WINDOWS).toEqual({
      standard: { width: 1100, height: 688 },
      compact: { width: 960, height: 550 },
      wide: { width: 1280, height: 760 },
      mini: { width: 560, height: 480 },
    });
  });
});

describe("installPreviewEmbed", () => {
  let uninstall: (() => void) | undefined;
  afterEach(() => {
    uninstall?.();
    uninstall = undefined;
    document.body.innerHTML = "";
    document.documentElement.removeAttribute("style");
    vi.restoreAllMocks();
  });

  const send = (data: unknown) => window.dispatchEvent(new MessageEvent("message", { data }));

  it("applies accent and titleFont from a ludix-preview message", () => {
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "standard" });
    send({ type: "ludix-preview", accent: "#ff3366", titleFont: "scifi" });
    const s = document.documentElement.style;
    expect(s.getPropertyValue("--accent")).toBe("#ff3366");
    expect(s.getPropertyValue("--lk-display")).toContain("Orbitron");
  });

  it("ignores other messages and bad values", () => {
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "standard" });
    send({ type: "other", accent: "#ff3366" });
    send({ type: "ludix-preview", accent: "red", titleFont: "comic" });
    send("ludix-preview");
    const s = document.documentElement.style;
    expect(s.getPropertyValue("--accent")).toBe("");
    expect(s.getPropertyValue("--lk-display")).toBe("");
  });

  it("stops listening when uninstalled", () => {
    installPreviewEmbed({ template: "hero", windowSize: "standard" })();
    send({ type: "ludix-preview", accent: "#ff3366" });
    expect(document.documentElement.style.getPropertyValue("--accent")).toBe("");
  });

  it("tells the parent once the Play button is on the page", async () => {
    const post = vi.fn();
    uninstall = installPreviewEmbed({ template: "crest", windowSize: "compact", parent: { postMessage: post } });
    await Promise.resolve();
    expect(post).not.toHaveBeenCalled();
    const b = document.createElement("button");
    b.dataset.state = "ready";
    document.body.append(b);
    await vi.waitFor(() =>
      expect(post).toHaveBeenCalledWith(
        { type: "ludix-preview-ready", template: "crest", window: { width: 960, height: 550 } },
        "*",
      ),
    );
    document.body.append(document.createElement("div"));
    await new Promise((r) => setTimeout(r, 0));
    expect(post).toHaveBeenCalledTimes(1);
  });

  it("reports a template's own window size", () => {
    const post = vi.fn();
    const b = document.createElement("button");
    b.dataset.state = "ready";
    document.body.append(b);
    uninstall = installPreviewEmbed({ template: "realms", windowSize: "", window: { width: 1280, height: 760 }, parent: { postMessage: post } });
    expect(post.mock.calls[0]![0].window).toEqual({ width: 1280, height: 760 });
  });

  it("switches the demo game by reloading through the template's chooser, keeping the page's options", () => {
    const navigate = vi.fn();
    window.history.replaceState(null, "", "/previews/hero/aurora/?windowSize=compact&accent=%23ff3366");
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "compact", navigate });
    send({ type: "ludix-preview", game: "nova", titleFont: "scifi" });
    expect(navigate).toHaveBeenCalledTimes(1);
    const url = new URL(navigate.mock.calls[0]![0], location.href);
    expect(url.pathname).toBe("/previews/hero/index.html"); // named: next dev and some hosts serve no folder index
    expect(Object.fromEntries(url.searchParams)).toEqual({
      windowSize: "compact",
      accent: "#ff3366",
      titleFont: "scifi",
      game: "nova",
    });
    window.history.replaceState(null, "", "/");
  });

  it("ignores the current game and bad game names", () => {
    const navigate = vi.fn();
    window.history.replaceState(null, "", "/previews/hero/aurora/index.html");
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "standard", navigate });
    send({ type: "ludix-preview", game: "aurora" });
    send({ type: "ludix-preview", game: "../../etc" });
    send({ type: "ludix-preview", game: "Nova" });
    expect(navigate).not.toHaveBeenCalled();
    window.history.replaceState(null, "", "/");
  });

  it("names its demo game (the folder it is served from) in the ready message", async () => {
    const post = vi.fn();
    window.history.replaceState(null, "", "/previews/panel/nova/");
    const b = document.createElement("button");
    b.dataset.state = "ready";
    document.body.append(b);
    uninstall = installPreviewEmbed({ template: "panel", windowSize: "standard", parent: { postMessage: post } });
    expect(post).toHaveBeenCalledWith(
      { type: "ludix-preview-ready", template: "panel", game: "nova", window: { width: 1100, height: 688 } },
      "*",
    );
    window.history.replaceState(null, "", "/");
  });

  it("does not post to itself when not framed", async () => {
    const post = vi.spyOn(window, "postMessage");
    const b = document.createElement("button");
    b.dataset.state = "ready";
    document.body.append(b);
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "standard" });
    await new Promise((r) => setTimeout(r, 0));
    expect(post).not.toHaveBeenCalled();
  });
});

describe("the preview's display language", () => {
  let uninstall: (() => void) | undefined;
  afterEach(() => {
    uninstall?.();
    setPreviewLanguage(undefined);
    setLanguage("en");
    document.documentElement.dir = "ltr";
    history.replaceState(null, "", "/");
  });
  const send = (data: unknown) => window.dispatchEvent(new MessageEvent("message", { data }));

  it("?lang= picks it when the page loads", () => {
    history.replaceState(null, "", "/?lang=he");
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "standard" });
    expect(getLanguage()).toBe("he");
    expect(document.documentElement.dir).toBe("rtl");
  });

  it("the site's message switches it live, without a reload; an unknown one is ignored", () => {
    const navigate = vi.fn();
    uninstall = installPreviewEmbed({ template: "hero", windowSize: "standard", navigate });
    send({ type: "ludix-preview", language: "he" });
    expect(getLanguage()).toBe("he");
    send({ type: "ludix-preview", language: "xx" });
    expect(getLanguage()).toBe("he");
    send({ type: "ludix-preview", language: "en" });
    expect(getLanguage()).toBe("en");
    expect(navigate).not.toHaveBeenCalled();
  });
});
