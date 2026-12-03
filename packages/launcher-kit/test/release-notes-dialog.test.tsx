import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ReleaseNotesDialog } from "../src/components/ReleaseNotesDialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

const NOTES = [
  { releaseId: "r2", version: "2.0.0", publishedAt: "2026-12-02T00:00:00Z", markdown: "### Frostpeak" },
  { releaseId: "r1", version: "1.9.0", publishedAt: "2026-11-20T00:00:00Z", markdown: "### Older" },
];

describe("ReleaseNotesDialog", () => {
  it("shows every release's notes while open and reports closing", async () => {
    const onOpenChange = vi.fn();
    render(<ReleaseNotesDialog open notes={NOTES} onOpenChange={onOpenChange} />);
    const dialog = await screen.findByRole("dialog", { name: "Release notes" });
    expect(dialog).toHaveTextContent("Version 2.0.0");
    expect(dialog).toHaveTextContent("Version 1.9.0");
    await userEvent.keyboard("{Escape}");
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("renders nothing while closed", () => {
    render(<ReleaseNotesDialog open={false} notes={NOTES} onOpenChange={() => {}} />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("says so when nothing is published", async () => {
    render(<ReleaseNotesDialog open notes={[]} onOpenChange={() => {}} />);
    expect(await screen.findByRole("dialog")).toHaveTextContent("No release notes yet.");
  });
});
