import { afterEach, describe, expect, it, vi } from "vitest";
import { installPreviewEmbed, PREVIEW_WINDOWS, previewOverridesFromUrl } from "../src/mock/embed";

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

  it("knows both window sizes", () => {
    expect(PREVIEW_WINDOWS).toEqual({ standard: { width: 1100, height: 688 }, compact: { width: 960, height: 550 } });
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
