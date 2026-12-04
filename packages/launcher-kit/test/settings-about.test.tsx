import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SettingsAbout } from "../src/components/SettingsAbout";
import { fakeConfig } from "./fakes";

const powered = () => screen.getByRole("link", { name: "Powered by Ludix" });

describe("SettingsAbout's Powered by Ludix link", () => {
  it("opens the site the core reports (a staging build links to staging)", () => {
    render(<SettingsAbout config={fakeConfig({ site: "https://staging.ludix.gg" })} />);
    expect(powered()).toHaveAttribute("href", "https://staging.ludix.gg");
  });

  it("falls back to https://ludix.gg without one (an older core), or with one that is not http(s)", () => {
    const { unmount } = render(<SettingsAbout config={fakeConfig()} />);
    expect(powered()).toHaveAttribute("href", "https://ludix.gg");
    unmount();
    render(<SettingsAbout config={fakeConfig({ site: "javascript:alert(1)" })} />);
    expect(powered()).toHaveAttribute("href", "https://ludix.gg");
  });
});
