import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { BlockNode, BlocksValue } from "../blocks";
import { givesWay, spanOf } from "./style";

// What CSS can't say: rules that need the size something really has. All of them write only when something changed, so
// a page that stands still costs nothing.

/** Run `check` after every render, and when one of `watched()` changes its size. `watched` is read again with `key`. */
function useMeasure(check: () => void, watched: () => (Element | null | undefined)[], enabled = true, key = ""): void {
  const latest = useRef(check);
  latest.current = check;
  useLayoutEffect(() => {
    if (enabled) latest.current();
  });
  useEffect(() => {
    if (!enabled || typeof ResizeObserver === "undefined") return;
    let frame = 0;
    // In the next frame: a change of size made while sizes are reported is an error in browsers.
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => latest.current());
    });
    for (const e of watched()) if (e) observer.observe(e);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `watched` reads refs
  }, [enabled, key]);
}

const px = (v: string): number => Number.parseFloat(v) || 0;
const childOf = (e: Element, id: string): HTMLElement | null => e.querySelector<HTMLElement>(`:scope > [data-block="${CSS.escape(id)}"]`);

/** The height of what is inside `e`, however much `e` itself is stretched. */
function contentHeight(e: HTMLElement): number {
  const first = e.firstElementChild?.getBoundingClientRect();
  const last = e.lastElementChild?.getBoundingClientRect();
  return first && last ? last.bottom - first.top : 0;
}

/** Play of the height "fill" keeps at least this. */
const PLAY_HEIGHT = 44;

/** The least height of a block: what never gives way in it. Undefined when it isn't shown. */
function leastHeight(e: HTMLElement | null, node: BlockNode, blocks: BlocksValue["blocks"]): number | undefined {
  if (!e) return undefined;
  const cs = getComputedStyle(e);
  if (cs.display === "none") return undefined;
  const frame = px(cs.paddingTop) + px(cs.paddingBottom) + px(cs.borderTopWidth) + px(cs.borderBottomWidth);
  const set = typeof node.height === "number" ? node.height : undefined;
  if (givesWay(node, blocks)) return Math.max(frame, px(cs.minHeight));
  // A list of games scrolls.
  if (blocks[node.id]?.type === "games") return Math.max(frame, px(cs.minHeight));
  if (!node.children) return set ?? (node.height === "fill" ? (blocks[node.id]?.type === "play" ? PLAY_HEIGHT : 0) : frame + contentHeight(e));

  const { arrange = "column", columns = 2 } = node.layout ?? {};
  const rows: number[] = [];
  let column = 0;
  for (const child of node.children) {
    if (child.free) continue;
    const least = leastHeight(childOf(e, child.id), child, blocks);
    if (least === undefined) continue;
    const span = arrange === "column" ? 1 : spanOf(child.span, columns);
    const breaks = arrange === "column" || (arrange === "grid" && column + span > columns);
    if (breaks || rows.length === 0) {
      rows.push(least);
      column = span;
    } else {
      rows[rows.length - 1] = Math.max(rows.at(-1)!, least);
      column += span;
    }
  }
  const inside = rows.reduce((a, b) => a + b, 0) + px(cs.rowGap) * Math.max(0, rows.length - 1);
  return Math.min(frame + inside, set ?? Infinity);
}

/** A container that holds Play, progress and the like gets smaller with its page, but never smaller than those. */
export function useLeastHeight(ref: RefObject<HTMLElement | null>, node: BlockNode, blocks: BlocksValue["blocks"], enabled: boolean): void {
  useMeasure(
    () => {
      const e = ref.current;
      const least = leastHeight(e, node, blocks);
      const minHeight = least === undefined ? "" : `${Math.ceil(least)}px`;
      if (e && e.style.minHeight !== minHeight) e.style.minHeight = minHeight;
    },
    () => [...(ref.current?.querySelectorAll("[data-block]") ?? [])].flatMap((b) => [b, b.firstElementChild]),
    enabled,
    JSON.stringify(node.children),
  );
}

/**
 * A text (`data-lines`, with the most lines it may have) that is cut where its block ends: the browser's line limit ends
 * it in "…". Measured without the limit each time, so it gets longer again when there is more room.
 */
export function useCutLines(ref: RefObject<HTMLElement | null>, enabled: boolean): void {
  useMeasure(
    () => {
      const e = ref.current;
      const text = e?.querySelector<HTMLElement>("[data-lines]");
      if (!e || !text) return;
      const most = Number(text.dataset.lines) || 0;
      const limit = (lines: number) =>
        Object.assign(text.style, lines ? { display: "-webkit-box", webkitBoxOrient: "vertical", webkitLineClamp: `${lines}`, overflow: "hidden" } : { display: "", webkitBoxOrient: "", webkitLineClamp: "", overflow: "" });
      limit(most);
      const cs = getComputedStyle(e);
      const room = e.clientHeight - px(cs.paddingTop) - px(cs.paddingBottom);
      const line = px(getComputedStyle(text).lineHeight);
      if (line && text.offsetHeight > room + 1) limit(Math.max(1, Math.floor((room + 1) / line)));
    },
    () => [ref.current],
    enabled,
  );
}

/** Less than this of a widget says nothing. */
const LEAST_WIDGET = 100;

/** A widget in a row is hidden when it doesn't fit whole (in a column, `WHOLE` does it without measuring). */
export function useWholeOrHidden(ref: RefObject<HTMLElement | null>, width: BlockNode["width"], enabled: boolean): void {
  useMeasure(
    () => {
      const e = ref.current;
      if (!e) return;
      let wants = typeof width === "number" ? width : 0;
      if (!wants) {
        const { width: w, flexShrink } = e.style;
        Object.assign(e.style, { width: "max-content", flexShrink: "0" });
        wants = e.offsetWidth;
        Object.assign(e.style, { width: w, flexShrink });
      }
      const whole = e.scrollWidth <= e.clientWidth + 1 && e.scrollHeight <= e.clientHeight + 1 && e.offsetWidth >= Math.min(wants, LEAST_WIDGET) - 1;
      const visibility = whole ? "" : "hidden";
      if (e.style.visibility !== visibility) e.style.visibility = visibility;
    },
    () => [ref.current],
    enabled,
  );
}

/**
 * How many of `count` posts one page of the news shows: those that don't fit wrap into a second column, out of sight, and
 * the next page has to start with them. The list always holds `count` posts, so page 0 (`page`) shows more again when it
 * gets higher. A later page only lowers the number: what it starts with depends on it. `key` starts afresh.
 */
export function useFittingPosts(count: number, key: string, page: number): { list: RefObject<HTMLDivElement | null>; fits: number } {
  const list = useRef<HTMLDivElement>(null);
  const [found, setFound] = useState({ key, fits: count });
  const check = useCallback(() => {
    const posts = [...(list.current?.children ?? [])] as HTMLElement[];
    const fits = posts.filter((p) => p.offsetLeft === posts[0]!.offsetLeft).length;
    if (fits < posts.length) setFound((f) => (f.key === key && (f.fits === fits || (page > 0 && f.fits < fits)) ? f : { key, fits }));
    else if (page === 0) setFound((f) => (f.key === key && f.fits === count ? f : { key, fits: count }));
  }, [key, count, page]);
  useMeasure(check, () => [list.current], true, key);
  return { list, fits: found.key === key ? found.fits : count };
}

/** Is the top of the page, where the message strip goes, taken by Play? Then the strip goes to the bottom. */
export function useStripSide(ref: RefObject<HTMLElement | null>, top: number): "top" | "bottom" {
  const [side, setSide] = useState<"top" | "bottom">("top");
  useMeasure(
    () => {
      const strip = ref.current;
      const page = strip?.offsetParent;
      const play = page?.querySelector('[data-type="play"]')?.getBoundingClientRect();
      if (!strip || !page || !play) return;
      const area = page.getBoundingClientRect();
      const height = strip.offsetHeight;
      const covers = (from: number) => Math.max(0, Math.min(play.bottom, from + height) - Math.max(play.top, from));
      setSide(covers(area.top + top) > covers(area.bottom - height) ? "bottom" : "top");
    },
    () => [ref.current],
  );
  return side;
}

/**
 * Where what covers the page goes (`BlockPageProps.settings`): all of it, or beside the block `rail` when that is as high as
 * the page and stands at one of its sides.
 */
export function useBesideRail(cover: RefObject<HTMLElement | null>, rail: string | undefined, open: boolean, rtl: boolean): { start: number; end: number; beside: boolean } {
  const [at, setAt] = useState({ start: 0, end: 0, beside: false });
  const railOf = () => (rail === undefined ? null : cover.current?.parentElement?.querySelector<HTMLElement>(`[data-block="${CSS.escape(rail)}"]`));
  useMeasure(
    () => {
      const [page, box] = [cover.current?.parentElement?.getBoundingClientRect(), railOf()?.getBoundingClientRect()];
      let next = { start: 0, end: 0, beside: false };
      if (page && box && box.width > 0 && box.width < page.width / 2 && box.height >= page.height - 1) {
        const onLeft = box.left <= page.left + 1;
        const taken = onLeft ? box.right - page.left : page.right - box.left;
        if (onLeft || box.right >= page.right - 1) next = { ...next, [onLeft === rtl ? "end" : "start"]: taken, beside: true };
      }
      if (next.start !== at.start || next.end !== at.end || next.beside !== at.beside) setAt(next);
    },
    () => [cover.current, railOf()],
    open,
    rail,
  );
  return at;
}
