// Where the blocks of a `BlockPage` are, for the console's block editor: it draws its outlines and handles over the
// page, and finds out what doesn't fit. Only the editor preview (`editor.ts`) uses this; a launcher never does.

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}
/** A placed block, in page pixels. */
export interface BlockBox extends Box {
  id: string;
  /** It takes room on the page. */
  shown: boolean;
  /** It has nothing to show: no news, no picture chosen, no private channel. */
  empty: boolean;
  /** Some of its text is cut off. */
  cut: boolean;
}
export interface PageLayout {
  /** The window's buttons at the end of the title bar, with the gear when it's there. */
  buttons?: Box;
  areas: { page?: Box; titleBar?: Box };
  /** In page order: a container before the blocks in it. */
  blocks: BlockBox[];
}

const round = (n: number) => Math.round(n * 10) / 10;
function boxOf(e: Element | null): Box | undefined {
  if (!e) return undefined;
  const r = e.getBoundingClientRect();
  return { x: round(r.x), y: round(r.y), width: round(r.width), height: round(r.height) };
}

const isContainer = (e: Element) => e.getAttribute("data-type") === "container";
const hasNothing = (e: Element): boolean =>
  isContainer(e)
    ? e.children.length > 0 && [...e.querySelectorAll("[data-block]")].every((b) => isContainer(b) || b.getAttribute("data-type") === "space" || hasNothing(b))
    : e.getAttribute("data-type") !== "space" && e.childNodes.length === 0;

/** These show less of themselves by design: fewer posts, or a list to scroll. Their titles still count. */
const SHOWS_LESS = new Set(["news", "releaseNotes", "picture", "trailer", "logo"]);
const spills = (e: Element) => e.scrollHeight > e.clientHeight + 1 || e.scrollWidth > e.clientWidth + 1;

function isCut(block: Element): boolean {
  const type = block.getAttribute("data-type")!;
  if (isContainer(block) || type === "space" || type === "releaseNotes") return false;
  if (!SHOWS_LESS.has(type) && getComputedStyle(block).overflow.includes("clip") && spills(block)) return true;
  return [...block.querySelectorAll("*")].some((e) => {
    if (!e.textContent?.trim() || !spills(e)) return false;
    const cs = getComputedStyle(e);
    // A post there is no room for: shown on the next page.
    if (cs.visibility === "hidden" && getComputedStyle(block).visibility !== "hidden") return false;
    if (!/hidden|clip/.test(`${cs.overflow} ${cs.overflowX} ${cs.overflowY}`)) return false;
    const clamped = Number.parseInt(cs.getPropertyValue("-webkit-line-clamp"), 10) > 0;
    return clamped || [...e.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim());
  });
}

/** What is on the page right now. */
export function pageLayout(doc: Document = document): PageLayout {
  const buttons = boxOf(doc.querySelector("[data-window-buttons]"));
  const page = boxOf(doc.querySelector('[data-area="page"]'));
  const titleBar = boxOf(doc.querySelector('[data-area="titleBar"]'));
  return {
    ...(buttons ? { buttons } : {}),
    areas: { ...(page ? { page } : {}), ...(titleBar ? { titleBar } : {}) },
    blocks: [...doc.querySelectorAll("[data-block]")].map((e) => {
      const box = boxOf(e)!;
      const shown = box.width > 0 && box.height > 0;
      return { id: e.getAttribute("data-block")!, ...box, shown, empty: hasNothing(e), cut: shown && isCut(e) };
    }),
  };
}

/** Calls `tell` with the layout now and after each change to it, until stopped. */
export function watchLayout(tell: (layout: PageLayout) => void): () => void {
  let last = "";
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = () => {
    timer = undefined;
    const layout = pageLayout();
    watchSizes();
    const now = JSON.stringify(layout);
    if (now === last) return;
    last = now;
    tell(layout);
  };
  const soon = () => (timer ??= setTimeout(look, 16));
  const sizes = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(soon);
  const watched = new Set<Element>();
  const watchSizes = () => {
    for (const e of watched) {
      if (e.isConnected) continue;
      sizes?.unobserve(e);
      watched.delete(e);
    }
    for (const e of document.querySelectorAll("[data-block],[data-area]")) {
      if (watched.has(e)) continue;
      watched.add(e);
      sizes?.observe(e);
    }
  };
  const changes = new MutationObserver(soon);
  changes.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["style", "class"], characterData: true });
  document.addEventListener("load", soon, true); // pictures
  soon();
  return () => {
    clearTimeout(timer);
    changes.disconnect();
    sizes?.disconnect();
    document.removeEventListener("load", soon, true);
  };
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
/** The layout once the page stands still: its fonts and pictures are there and nothing moved between two looks. */
export async function settledLayout(most = 2000): Promise<PageLayout> {
  const until = Date.now() + most;
  await Promise.race([document.fonts?.ready, wait(most)]);
  let last = "";
  for (;;) {
    await wait(40);
    const layout = pageLayout();
    const now = JSON.stringify(layout);
    const loading = [...document.images].some((i) => !i.complete);
    if ((now === last && !loading) || Date.now() > until) return layout;
    last = now;
  }
}

const EDITING = `
html[data-editing] [data-block]:empty:not([data-type="space"]) { display: block !important; min-width: 96px !important; min-height: 28px !important; }
html[data-editing] [data-holds="nothing"] { min-width: 96px !important; min-height: 48px !important; }
`;
/** While editing, a block with nothing to show keeps a small box, so it can be seen and picked. */
export function setEditing(on: boolean): void {
  document.documentElement.toggleAttribute("data-editing", on);
  if (!on || document.querySelector("style[data-editing-style]")) return;
  const style = document.createElement("style");
  style.setAttribute("data-editing-style", "");
  style.textContent = EDITING;
  document.head.append(style);
}
