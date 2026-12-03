import { render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ minimize: vi.fn(), toggleMaximize: vi.fn(), close: vi.fn() }),
}));

import { TitleBar } from "../src/components/TitleBar";

describe("TitleBar", () => {
  it("has maximise by default", () => {
    render(<TitleBar onSettings={() => {}} />);
    expect(screen.getByRole("button", { name: /maximi/i })).toBeInTheDocument();
  });

  it("has the gear only when given onSettings", () => {
    const { unmount } = render(<TitleBar onSettings={() => {}} />);
    expect(screen.getByRole("button", { name: /settings/i })).toBeInTheDocument();
    unmount();
    render(<TitleBar />);
    expect(screen.queryByRole("button", { name: /settings/i })).toBeNull();
    expect(screen.getByRole("button", { name: /close/i })).toBeInTheDocument();
  });

  it("leaves maximise out when not maximizable", () => {
    render(<TitleBar onSettings={() => {}} maximizable={false} />);
    expect(screen.queryByRole("button", { name: /maximi/i })).toBeNull();
    expect(screen.getByRole("button", { name: /minimi/i })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /close/i })).toBeInTheDocument();
  });

  it("renders links after the left content, inside the header", () => {
    render(
      <TitleBar onSettings={() => {}} links={<a href="https://example.com">Site</a>}>
        <span>status</span>
      </TitleBar>,
    );
    const header = screen.getByRole("banner");
    const link = within(header).getByRole("link", { name: "Site" });
    expect(screen.getByText("status").compareDocumentPosition(link) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("clips long links on the left so they never run under the window controls", () => {
    render(<TitleBar onSettings={() => {}} links={<a href="https://example.com">Site</a>} />);
    const left = screen.getByRole("link", { name: "Site" }).parentElement!;
    expect(left).toHaveClass("min-w-0", "overflow-hidden");
  });
});
