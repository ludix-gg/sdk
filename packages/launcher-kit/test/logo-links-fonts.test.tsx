import { render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

import { applyTitleFont, TITLE_FONTS } from "../src/fonts";
import { Logo } from "../src/components/Logo";
import { linkIcon, Links } from "../src/components/Links";

afterEach(() => document.documentElement.style.removeProperty("--lk-display"));

describe("applyTitleFont", () => {
  it("sets the display font", () => {
    applyTitleFont("scifi");
    expect(document.documentElement.style.getPropertyValue("--lk-display")).toBe(TITLE_FONTS.scifi);
    expect(TITLE_FONTS.scifi).toMatch(/Orbitron/);
    expect(TITLE_FONTS.fantasy).toMatch(/Cinzel/);
    // Hebrew glyphs fall through to a Hebrew face of the same feel.
    expect(TITLE_FONTS.fantasy).toMatch(/^"Cinzel", "Frank Ruhl Libre",/);
    expect(TITLE_FONTS.scifi).toMatch(/^"Orbitron", "Heebo",/);
    expect(TITLE_FONTS.modern).toMatch(/^"Inter Tight", "Heebo",/);
  });

  it("falls back to modern for an unknown value", () => {
    applyTitleFont("nope");
    expect(document.documentElement.style.getPropertyValue("--lk-display")).toBe(TITLE_FONTS.modern);
    expect(TITLE_FONTS.modern).toMatch(/Inter Tight/);
  });
});

describe("Logo", () => {
  it("shows only the image when the name is off", () => {
    const { container } = render(<Logo src="/logo.png" name="Aurora Online" showName={false} />);
    expect(container.querySelector("img[data-logo]")).toHaveAttribute("src", "/logo.png");
    expect(container.querySelector("[data-wordmark]")).toBeNull();
  });

  it("shows the name as a wordmark without an image", () => {
    const { container } = render(<Logo name="Aurora Online" showName={false} />);
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("[data-wordmark]")).toHaveTextContent("Aurora Online");
    expect(container.querySelector("[data-wordmark]")).toHaveClass("font-display", "truncate");
  });

  it("shows both by default", () => {
    const { container } = render(<Logo src="/logo.png" name="Aurora Online" />);
    expect(container.querySelector("img[data-logo]")).not.toBeNull();
    expect(container.querySelector("[data-wordmark]")).not.toBeNull();
  });

  it("lays out as a row or a stack", () => {
    const { container, rerender } = render(<Logo src="/l.png" name="A" layout="row" />);
    expect(container.firstElementChild).toHaveAttribute("data-layout", "row");
    rerender(<Logo src="/l.png" name="A" />);
    expect(container.firstElementChild).toHaveAttribute("data-layout", "stack");
  });

  it("shrinks the wordmark to fit a long name in its width rather than cutting it", () => {
    // 0.42 of a 220 px logo is 92 px, which cut "Aurora Online" to "AURO…" in Hero's 400 px column.
    const html = renderToStaticMarkup(<Logo src="/l.png" name="Aurora Online" height={220} />);
    expect(html).toContain("container-type:inline-size");
    expect(html).toMatch(/font-size:min\(92px, ?calc\(100cqi ?\/ ?10\.\d+\)\)/);
    // In a row the wordmark fits the room beside the image (44 px cut "Aurora Online" in Hero compact).
    const row = renderToStaticMarkup(<Logo src="/l.png" name="Aurora Online" layout="row" height={88} />);
    expect(row).toMatch(/font-size:min\(44px, ?calc\(100cqi ?\/ ?10\.\d+\)\)/);
    // Only the wordmark's own box is a container, so the Logo still sizes to its content.
    expect(row).toMatch(/<div data-layout="row" class="[^"]*">/);
  });
});

const LINKS = [
  { label: "Website", url: "https://example.com" },
  { label: "Discord", url: "https://discord.gg/abc" },
  { label: "Forum", url: "https://example.com/forum" },
];

describe("Links variants", () => {
  it("text: uppercase spaced labels, the first in the accent colour", () => {
    render(<Links links={LINKS} variant="text" />);
    const links = within(screen.getByRole("navigation")).getAllByRole("link");
    for (const a of links) expect(a).toHaveClass("uppercase");
    expect(links[0]).toHaveClass("text-accent");
    expect(links[1]).not.toHaveClass("text-accent");
    expect(links[0]).not.toHaveClass("rounded-md");
  });

  it("stack: a column of buttons, each with an icon", () => {
    render(<Links links={LINKS} variant="stack" />);
    const nav = screen.getByRole("navigation");
    expect(nav).toHaveClass("flex-col");
    for (const a of within(nav).getAllByRole("link")) {
      expect(a.querySelector("svg")).not.toBeNull();
      expect(a).toHaveClass("border-s-accent");
    }
  });

  it("stack: long labels truncate inside a narrow side bar, the full label in title", () => {
    const label = "Community Tournaments"; // past the 20-character limit, to be sure
    render(<Links links={[{ label, url: "https://example.com/t" }]} variant="stack" />);
    const nav = screen.getByRole("navigation");
    expect(nav).toHaveClass("min-w-0", "max-w-full");
    const a = within(nav).getByRole("link");
    expect(a).toHaveClass("min-w-0", "max-w-full", "overflow-hidden");
    expect(a).toHaveAttribute("title", label);
    expect(a.querySelector("span.truncate")).toHaveTextContent(label);
  });

  it("pill stays the default", () => {
    render(<Links links={LINKS} />);
    expect(within(screen.getByRole("navigation")).getAllByRole("link")[0]).toHaveClass("rounded-md");
  });
});

describe("linkIcon", () => {
  const html = (l: { label: string; url: string }) => renderToStaticMarkup(<>{linkIcon(l)}</>);
  it("picks by host, then by label keyword, else a globe", () => {
    const globe = html({ label: "Site", url: "https://example.com" });
    expect(html({ label: "Forum", url: "https://example.com/forum" })).not.toBe(globe);
    expect(html({ label: "Wiki", url: "https://example.com/wiki" })).not.toBe(globe);
    expect(html({ label: "Vote for us", url: "https://example.com/v" })).not.toBe(globe);
    expect(html({ label: "Chat", url: "https://discord.gg/x" })).toContain('data-icon="discord"');
    expect(html({ label: "Stream", url: "https://www.twitch.tv/x" })).toContain('data-icon="twitch"');
    expect(globe).toContain('data-icon="globe"');
  });
});
