import { act, render, renderHook, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { ReleaseNotes } from "../src/components/ReleaseNotes";
import { WhatsNew } from "../src/components/WhatsNew";
import { useReleaseNotes } from "../src/hooks/useReleaseNotes";
import { mockReleaseNotes } from "../src/news/mock";
import type { ReleaseNoteDto } from "../src/core";
import { fakeConfig } from "./fakes";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

afterEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(isTauri).mockReturnValue(false);
});

const P = "plugin:ludix-launcher|";

const NOTES: ReleaseNoteDto[] = [
  { releaseId: "r3", version: "1.3.0", publishedAt: "2026-12-01T10:00:00Z", markdown: "### Newest\n\n- shiny" },
  { releaseId: "r2", version: "1.2.0", publishedAt: "2026-11-20T10:00:00Z", markdown: "Older body" },
  { releaseId: "r1", version: "1.1.0", publishedAt: "2026-11-01T10:00:00Z", markdown: "Oldest body" },
];

/** A fake core: `unseen` answers `unseen_release_notes` (a function to vary per call). */
function fakeCore({ unseen = null as ReleaseNoteDto | null | (() => ReleaseNoteDto | null), notes = NOTES } = {}) {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke).mockImplementation((async (cmd: string) => {
    if (cmd === `${P}config`) return fakeConfig();
    if (cmd === `${P}release_notes`) return { updatedAt: "x", channel: "live", releases: notes };
    if (cmd === `${P}unseen_release_notes`) return typeof unseen === "function" ? unseen() : unseen;
    if (cmd === `${P}mark_release_notes_seen`) return null;
    throw new Error(`unexpected ${cmd}`);
  }) as never);
}

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter((c) => c[0] === `${P}${cmd}`);

describe("useReleaseNotes", () => {
  it("uses the mock outside Tauri", () => {
    const { result } = renderHook(() => useReleaseNotes());
    expect(result.current.notes.map((n) => n.version)).toEqual(mockReleaseNotes().map((n) => n.version));
    expect(result.current.loading).toBe(false);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("loads the core's notes inside Tauri, with the game id", async () => {
    fakeCore();
    const { result } = renderHook(() => useReleaseNotes({ gameId: "realm" }));
    expect(result.current.loading).toBe(true);
    await vi.waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.notes.map((n) => n.releaseId)).toEqual(["r3", "r2", "r1"]);
    expect(invoke).toHaveBeenCalledWith(`${P}release_notes`, { gameId: "realm" });
  });

  it("calls release_notes without args for the default game", async () => {
    fakeCore();
    const { result } = renderHook(() => useReleaseNotes());
    await vi.waitFor(() => expect(result.current.loading).toBe(false));
    expect(invoke).toHaveBeenCalledWith(`${P}release_notes`);
  });

  it("NotConfigured is an empty list without an error", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValue({ kind: "NotConfigured", message: "none" });
    const { result } = renderHook(() => useReleaseNotes());
    await vi.waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.notes).toEqual([]);
    expect(result.current.error).toBeNull();
  });
});

describe("ReleaseNotes", () => {
  it("shows the newest in full and older ones collapsed, expandable", async () => {
    render(<ReleaseNotes notes={NOTES} cdn="" />);
    expect(screen.getByText("Version 1.3.0")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Newest" })).toBeInTheDocument();
    expect(screen.queryByText("Older body")).toBeNull();
    expect(screen.queryByText("Oldest body")).toBeNull();

    const older = screen.getByRole("button", { name: /Version 1\.2\.0/ });
    expect(older).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(older);
    expect(older).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Older body")).toBeInTheDocument();
    expect(screen.queryByText("Oldest body")).toBeNull();
    expect(screen.getByRole("button", { name: /Version 1\.1\.0/ })).toHaveAttribute("aria-expanded", "false");
  });

  it("respects limit", () => {
    render(<ReleaseNotes notes={NOTES} cdn="" limit={2} />);
    expect(screen.getByRole("button", { name: /Version 1\.2\.0/ })).toBeInTheDocument();
    expect(screen.queryByText(/Version 1\.1\.0/)).toBeNull();
  });

  it("renders the fallback when there are no notes", async () => {
    render(<ReleaseNotes notes={[]} cdn="" fallback={<p>No notes yet</p>} />);
    expect(screen.getByText("No notes yet")).toBeInTheDocument();

    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValue({ kind: "NotConfigured", message: "none" });
    render(<ReleaseNotes fallback={<p>Nothing published</p>} />);
    expect(await screen.findByText("Nothing published")).toBeInTheDocument();
  });

  it("fetches the notes without the prop", async () => {
    fakeCore();
    render(<ReleaseNotes />);
    expect(await screen.findByText("Version 1.3.0")).toBeInTheDocument();
  });
});

describe("WhatsNew", () => {
  it("shows an unseen entry and marks it seen once on Got it", async () => {
    fakeCore({ unseen: NOTES[0]! });
    render(<WhatsNew gameId="main" version="1.3.0" />);
    expect(await screen.findByRole("dialog", { name: "What's new in 1.3.0" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Newest" })).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith(`${P}unseen_release_notes`, { gameId: "main" });

    await userEvent.click(screen.getByRole("button", { name: "Got it" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(calls("mark_release_notes_seen")).toEqual([[`${P}mark_release_notes_seen`, { releaseId: "r3", gameId: "main" }]]);
  });

  it("marks seen on Escape too", async () => {
    fakeCore({ unseen: NOTES[0]! });
    render(<WhatsNew />);
    await screen.findByRole("dialog");
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(calls("mark_release_notes_seen")).toEqual([[`${P}mark_release_notes_seen`, { releaseId: "r3" }]]);
  });

  it("renders nothing when there is nothing unseen, or the check fails", async () => {
    fakeCore({ unseen: null });
    const { container } = render(<WhatsNew />);
    await vi.waitFor(() => expect(calls("unseen_release_notes")).toHaveLength(1));
    await act(async () => {});
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(container).toBeEmptyDOMElement();

    vi.mocked(invoke).mockRejectedValue({ kind: "Network", message: "down" });
    render(<WhatsNew version="2" />);
    await act(async () => {});
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("checks again when the version changes", async () => {
    let next: ReleaseNoteDto | null = null;
    fakeCore({ unseen: () => next });
    const { rerender } = render(<WhatsNew version="1.2.0" />);
    await vi.waitFor(() => expect(calls("unseen_release_notes")).toHaveLength(1));
    await act(async () => {});
    expect(screen.queryByRole("dialog")).toBeNull();

    next = NOTES[0]!;
    rerender(<WhatsNew version="1.2.0" />);
    await act(async () => {});
    expect(calls("unseen_release_notes")).toHaveLength(1);

    rerender(<WhatsNew version="1.3.0" />);
    expect(await screen.findByRole("dialog", { name: "What's new in 1.3.0" })).toBeInTheDocument();
    expect(calls("unseen_release_notes")).toHaveLength(2);
  });

  it("All release notes calls onShowAll and marks seen", async () => {
    fakeCore({ unseen: NOTES[0]! });
    const onShowAll = vi.fn();
    render(<WhatsNew onShowAll={onShowAll} />);
    await userEvent.click(await screen.findByRole("button", { name: "All release notes" }));
    expect(onShowAll).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(calls("mark_release_notes_seen")).toEqual([[`${P}mark_release_notes_seen`, { releaseId: "r3" }]]);
  });

  it("has no All release notes button without onShowAll", async () => {
    fakeCore({ unseen: NOTES[0]! });
    render(<WhatsNew />);
    await screen.findByRole("dialog");
    expect(screen.queryByRole("button", { name: "All release notes" })).toBeNull();
  });

  it("outside Tauri shows the newest mock entry until dismissed, without the core", async () => {
    render(<WhatsNew />);
    const newest = mockReleaseNotes()[0]!;
    expect(screen.getByRole("dialog", { name: `What's new in ${newest.version}` })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Got it" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  });
});
