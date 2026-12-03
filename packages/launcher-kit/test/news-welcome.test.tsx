import { act, render, renderHook, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { NewsCards } from "../src/components/NewsCards";
import { Welcome } from "../src/components/Welcome";
import { SafeMarkdown } from "../src/markdown";
import { underCdn } from "../src/cdn";
import { toNewsItems, useNews, useWelcome } from "../src/hooks/useContent";
import { GRADIENTS, mockNews } from "../src/news/mock";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {}, isTauri: vi.fn(() => false) }));

afterEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(isTauri).mockReturnValue(false);
});

const CDN = "http://localhost:9000/public";

describe("SafeMarkdown", () => {
  it("drops raw HTML", () => {
    const { container } = render(
      <SafeMarkdown cdn={CDN} markdown={"<script>alert(1)</script><img src=x onerror=alert(1)><iframe></iframe>"} />,
    );
    expect(container.querySelector("script, img, iframe")).toBeNull();
  });

  it("neuters javascript links and opens http(s) links through the core", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    const { container } = render(<SafeMarkdown cdn={CDN} markdown={"[x](javascript:alert(1)) [ok](https://example.com)"} />);
    expect(container.querySelector('a[href^="javascript"]')).toBeNull();
    expect(screen.getByText("x").closest("a")).toBeNull();
    await userEvent.click(screen.getByRole("link", { name: "ok" }));
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|open_url", { url: "https://example.com/" });
  });

  it("shows images only from the CDN", () => {
    const md = [
      `![a](${CDN}/p/x/media/a.png)`,
      "![b](http://localhost:9000/publicity/a.png)",
      "![c](https://evil.example/a.png)",
      "![d](data:image/png;base64,AAAA)",
    ].join("\n\n");
    const { container } = render(<SafeMarkdown cdn={CDN} markdown={md} />);
    const srcs = [...container.querySelectorAll("img")].map((i) => i.getAttribute("src"));
    expect(srcs).toEqual([`${CDN}/p/x/media/a.png`]);
  });

  it("keeps allowed blocks", () => {
    const md = "# Title\n\n- one\n- two\n\n> quote\n\n`code`\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    const { container } = render(<SafeMarkdown cdn={CDN} markdown={md} />);
    expect(screen.getByRole("heading", { name: "Title", level: 1 })).toBeInTheDocument();
    expect(container.querySelectorAll("li")).toHaveLength(2);
    expect(container.querySelector("blockquote")).not.toBeNull();
    expect(container.querySelector("code")).not.toBeNull();
    expect(container.querySelector("table td")?.textContent).toBe("1");
    expect(container.querySelector("h1")).toBeNull(); // headings are paragraphs with a role
  });
});

describe("SafeMarkdown code blocks", () => {
  it("keeps the base styling on fenced code with a language class", () => {
    const { container } = render(<SafeMarkdown cdn={CDN} markdown={"```js\nlet a = 1;\n```"} />);
    const code = container.querySelector("pre code");
    expect(code?.className).toContain("font-mono");
    expect(code?.className).toContain("language-js");
  });
});

describe("underCdn", () => {
  it("compares the full prefix, scheme, host and port", () => {
    expect(underCdn(CDN, `${CDN}/p/x/a.png`)).toBe(true);
    expect(underCdn(CDN, "http://localhost:9000/publicity/a.png")).toBe(false);
    expect(underCdn(CDN, CDN)).toBe(false);
    expect(underCdn(CDN, `${CDN}/../secret/a.png`)).toBe(false);
    expect(underCdn(CDN, "https://localhost:9000/public/a.png")).toBe(false);
    expect(underCdn(CDN, "http://localhost:9001/public/a.png")).toBe(false);
    expect(underCdn(CDN, "http://user@localhost:9000/public/a.png")).toBe(false);
    expect(underCdn(CDN, "/public/a.png")).toBe(false);
    expect(underCdn("https://cdn.ludix.gg", "https://cdn.ludix.gg:443/p/a.png")).toBe(true);
    expect(underCdn("https://cdn.ludix.gg", "https://cdn.ludix.gg/p/a.png")).toBe(true);
  });
});

describe("news and welcome hooks", () => {
  const dto = {
    updatedAt: "2026-12-03T10:00:00Z",
    posts: [
      { id: "a", title: "Season 3 is live", date: "2026-12-01T00:00:00Z" },
      { id: "b", title: "שלום עולם", date: "2026-11-20T00:00:00Z", url: "https://example.com/b" },
    ],
  };

  it("NewsCards shows the core's posts inside Tauri", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockResolvedValue(dto);
    render(<NewsCards />);
    expect(await screen.findByText("Season 3 is live")).toBeInTheDocument();
    expect(screen.getByText("שלום עולם")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|news");
  });

  it("a game's news and welcome are asked for with its id, and reload when it changes", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation((async (cmd: string, args?: { gameId?: string }) =>
      cmd.endsWith("|news")
        ? { updatedAt: "x", posts: [{ id: "p", title: `News of ${args?.gameId}`, date: "2026-12-01T00:00:00Z" }] }
        : { updatedAt: "x", markdown: `Welcome to ${args?.gameId}` }) as never);
    const { rerender } = render(<NewsCards gameId="aurora" />);
    expect(await screen.findByText("News of aurora")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|news", { gameId: "aurora" });
    rerender(<NewsCards gameId="vega" />);
    expect(await screen.findByText("News of vega")).toBeInTheDocument();
    const { result } = renderHook(() => useWelcome({ gameId: "vega" }));
    await vi.waitFor(() => expect(result.current.markdown).toBe("Welcome to vega"));
    expect(invoke).toHaveBeenCalledWith("plugin:ludix-launcher|welcome", { gameId: "vega" });
  });

  it("renders nothing when nothing is published", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValue({ kind: "NotConfigured", message: "no news" });
    const { container } = render(<NewsCards />);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalled());
    await act(async () => {});
    expect(container).toBeEmptyDOMElement();
  });

  it("useNews: NotConfigured is empty data, no error, not loading", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValue({ kind: "NotConfigured", message: "no news" });
    const { result } = renderHook(() => useNews());
    expect(result.current.loading).toBe(true);
    await vi.waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.error).toBeNull();
    expect(result.current.items).toEqual([]);
  });

  it("useNews: a Network failure sets error and keeps earlier items; the interval refetches", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(isTauri).mockReturnValue(true);
      vi.mocked(invoke).mockResolvedValueOnce(dto);
      const { result } = renderHook(() => useNews());
      await act(async () => {});
      expect(result.current.items.map((i) => i.id)).toEqual(["a", "b"]);
      expect(invoke).toHaveBeenCalledTimes(1);

      vi.mocked(invoke).mockRejectedValue({ kind: "Network", message: "down" });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(599_000);
      });
      expect(invoke).toHaveBeenCalledTimes(1);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1_000);
      });
      expect(invoke).toHaveBeenCalledTimes(2);
      expect(result.current.error?.kind).toBe("Network");
      expect(result.current.items.map((i) => i.id)).toEqual(["a", "b"]);
      expect(result.current.loading).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("useWelcome: NotConfigured is empty, no error; a Network failure sets error", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValueOnce({ kind: "NotConfigured", message: "none" });
    const { result } = renderHook(() => useWelcome());
    await vi.waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.error).toBeNull();
    expect(result.current.markdown).toBe("");

    vi.useFakeTimers();
    try {
      vi.mocked(invoke).mockReset();
      vi.mocked(invoke).mockRejectedValue({ kind: "Network", message: "down" });
      const second = renderHook(() => useWelcome());
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(second.result.current.error?.kind).toBe("Network");
      expect(second.result.current.loading).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("uses the mock outside Tauri", () => {
    render(<NewsCards />);
    for (const n of mockNews()) expect(screen.getByText(n.title)).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("gives a post a stable gradient from its id", () => {
    const items = toNewsItems(dto);
    expect(items.map((i) => i.gradient)).toEqual(toNewsItems(dto).map((i) => i.gradient));
    expect(GRADIENTS).toHaveLength(6);
    for (const i of items) expect(GRADIENTS).toContain(i.gradient);
  });
});

describe("Welcome", () => {
  it("renders the fallback when nothing is published", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockRejectedValue({ kind: "NotConfigured", message: "no welcome" });
    render(<Welcome fallback={<p>Nothing yet</p>} />);
    expect(await screen.findByText("Nothing yet")).toBeInTheDocument();
  });

  it("shows the fetched Markdown, with images checked against the baked CDN", async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(invoke).mockImplementation((async (cmd: string) =>
      cmd.endsWith("|config")
        ? { cdn: CDN }
        : { updatedAt: "x", markdown: `# Hi\n\n![a](${CDN}/p/x/a.png)\n\n![b](https://evil.example/a.png)` }) as never);
    const { container } = render(<Welcome />);
    expect(await screen.findByRole("heading", { name: "Hi" })).toBeInTheDocument();
    await vi.waitFor(() => expect(container.querySelectorAll("img")).toHaveLength(1));
    expect(container.querySelector("img")?.getAttribute("src")).toBe(`${CDN}/p/x/a.png`);
  });

  it("shows the markdown prop without fetching", () => {
    render(<Welcome markdown="**Hello**" />);
    expect(screen.getByText("Hello").tagName).toBe("STRONG");
    expect(invoke).not.toHaveBeenCalled();
  });
});
