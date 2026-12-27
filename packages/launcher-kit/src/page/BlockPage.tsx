import { createContext, useContext, useRef, type CSSProperties, type ReactNode, type RefObject } from "react";
import { BLOCKS, settingsOf, type BlockArea, type BlockLayout, type BlockNode } from "../blocks";
import { BackgroundMedia } from "../components/BackgroundMedia";
import { ProgressLine } from "../components/ProgressLine";
import { TitleBar } from "../components/TitleBar";
import { cn } from "../components/ui/cn";
import { blockFont } from "../fonts";
import { useChannels } from "../hooks/useChannels";
import { languageInfo, useLanguage } from "../i18n";
import { accentVars } from "../theme";
import { PageContext, usePage, type BlockPageProps } from "./context";
import { holdsGames } from "./GamesBlock";
import { useBesideRail, useCutLines, useLeastHeight, useStripSide, useWholeOrHidden } from "./measure";
import {
  colorOf,
  fade,
  filledSettings,
  frameStyle,
  freeStyle,
  givesWay,
  givesWayFirst,
  isWidget,
  layoutStyle,
  LEAST_WIDTH,
  leastListSize,
  leastWidth,
  paddingStyle,
  placedTypes,
  placeStyle,
  shadeStyles,
  textSizes,
  type Place,
  type Settings,
} from "./style";
import { ACCENTED, BASE_TEXT, ConfigError, SELF_FRAMED, TEXT_COLOR, VIEWS } from "./views";

export type { BlockGame, BlockPageProps } from "./context";
export type { PageColors } from "./style";

interface Surroundings {
  /** Nothing with a colour or a picture is between the text and the artwork. */
  onArt: boolean;
  inTitleBar: boolean;
  /** Where the window is moved by what isn't a button: in the title bar, and on a page that runs behind it. */
  moves: boolean;
  /** The player has more than one channel to pick. */
  picker: boolean;
  shadow: string | undefined;
  rtl: boolean;
  /** In something that fades in when another game is picked. */
  fading?: boolean;
}
const Around = createContext<Surroundings>({ onArt: true, inTitleBar: false, moves: false, picker: false, shadow: undefined, rtl: false });

const TEXT_SHADOW = {
  dark: "0 1px 2px rgb(0 0 0 / 0.9), 0 2px 10px rgb(0 0 0 / 0.8)",
  light: "0 1px 2px rgb(255 255 255 / 0.9), 0 2px 10px rgb(255 255 255 / 0.8)",
};
const SHADOWED = new Set(["text", "welcome"]);

/**
 * The launcher's page made of blocks: the artwork and its shades, the title bar with the window buttons (always
 * there), and the blocks where this window size places them. Dialogs and the splash are the template's.
 */
export function BlockPage(props: BlockPageProps) {
  const { value, size, colors, theme, background, games, game, onSettings, settings } = props;
  const rtl = languageInfo(useLanguage()).dir === "rtl";
  const picker = useChannels(game.id).channels.length > 1;
  const arrangement = value.sizes[size];
  const cover = useRef<HTMLDivElement>(null);
  const rail = games.length > 1 ? arrangement?.page.children?.find((n) => holdsGames(n, value.blocks))?.id : undefined;
  const { beside, start, end } = useBesideRail(cover, rail, settings !== undefined, rtl);
  if (!arrangement) return null;
  const s = filledSettings(BLOCKS.page, value.settings, arrangement.settings);
  const placed = placedTypes(value, size);
  // Art beside a panel stands on the other side of it in a right-to-left language: it is turned with the page.
  const turned = s.mirror !== (rtl && s.backgroundOffset > 0);

  const bar = colorOf(arrangement.titleBar?.background, colors, theme);
  const behind = arrangement.behindTitleBar === true;
  const around: Surroundings = { onArt: true, inTitleBar: false, moves: behind, picker, shadow: s.textShadow ? TEXT_SHADOW[theme] : undefined, rtl };
  return (
    <PageContext.Provider value={props}>
      {/* What the page is about, for screen readers: no block has to say it. */}
      <h1 className="sr-only">{game.name}</h1>
      {background && (
        <div key={game.id} data-background className={cn(games.length > 1 && FADE, "absolute inset-y-0 end-0 overflow-hidden")} style={{ insetInlineStart: s.backgroundOffset, "--focus": `${s.focusX}% ${s.focusY}%` } as CSSProperties}>
          <BackgroundMedia src={background.src} kind={background.kind} className={cn("object-(--focus)", turned && "-scale-x-100")} />
        </div>
      )}
      {shadeStyles(s, colors, theme, rtl).map((backgroundImage) => (
        <div key={backgroundImage} data-shade aria-hidden className="pointer-events-none absolute inset-0" style={{ backgroundImage }} />
      ))}
      {/* The window is moved by what no block of the page takes. */}
      {behind && <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-9" />}
      {/* Never in the way of the window buttons: the bar is above the page, whatever is placed there. */}
      <TitleBar
        onSettings={placed.has("settings") ? undefined : onSettings}
        maximizable={false}
        inert={settings !== undefined || undefined}
        className={cn("bg-transparent ps-0", behind && BUTTONS_ONLY)}
        style={bar ? { background: fade(bar, arrangement.titleBar?.backgroundOpacity ?? 100) } : undefined}
      >
        <Around.Provider value={{ ...around, inTitleBar: true, moves: true, onArt: !bar }}>
          <Area area={arrangement.titleBar} row titleBar className="h-full w-full" />
        </Around.Provider>
      </TitleBar>
      {!placed.has("progress") && <Strip />}
      <Around.Provider value={around}>
        <Area
          area={arrangement.page}
          className={cn("pointer-events-none", behind ? "absolute inset-0" : "relative min-h-0 flex-1")}
          background={colorOf(arrangement.page.background, colors, theme)}
          only={settings === undefined ? undefined : beside ? [rail!] : []}
        />
      </Around.Provider>
      {settings !== undefined && (
        <div ref={cover} data-settings className="absolute inset-y-0 z-50 flex flex-col" style={{ insetInlineStart: start, insetInlineEnd: end }}>
          {settings}
        </div>
      )}
    </PageContext.Provider>
  );
}

/** What belongs to a game comes in softly when it is picked. */
const FADE = "motion-safe:animate-[lk-game-in_0.3s_ease-out]";

/** Only what can be clicked takes the pointer. */
const BUTTONS_ONLY = "pointer-events-none [&_:is(a,button)]:pointer-events-auto";

/** The page's or the title bar's own container. */
function Area({ area, row = false, titleBar = false, background, only, className }: { area?: BlockArea; row?: boolean; titleBar?: boolean; background?: string; only?: string[]; className: string }) {
  const layout: BlockLayout = { ...(row ? { arrange: "row", align: "center" } : {}), ...area?.layout };
  return (
    <div
      data-area={titleBar ? "titleBar" : "page"}
      data-page={titleBar ? undefined : ""}
      data-tauri-drag-region={titleBar || undefined}
      className={cn("isolate", className)}
      style={{ ...layoutStyle(layout), ...paddingStyle(area?.padding), ...(background ? { background: fade(background, area?.backgroundOpacity ?? 100) } : {}) }}
    >
      <Blocks nodes={area?.children} layout={layout} only={only} />
    </div>
  );
}

/** `only`: the blocks that can still be used while the settings are open; undefined when they aren't. */
function Blocks({ nodes = [], layout, only }: { nodes?: BlockNode[]; layout: BlockLayout; only?: string[] }) {
  const { value, game } = usePage();
  let widgets = 0;
  return nodes.map((node) => {
    const widget = !node.free && isWidget(value.blocks[node.id]?.type) ? widgets++ : undefined;
    // Another game: what shows a game starts afresh, and the list of them stays as it is.
    const key = holdsGames(node, value.blocks) ? node.id : `${node.id} ${game.id}`;
    return <Placed key={key} node={node} layout={layout} widget={widget} inert={only !== undefined && !only.includes(node.id)} />;
  });
}

/**
 * A block's font, also for the titles inside its component (`font-display`; the launcher's own is the title font
 * already). The news' font is only its titles'.
 */
function fonts(type: string, id: unknown): CSSProperties {
  const font = blockFont(id);
  return { ...(type === "news" ? {} : font), ...(id === "title" ? {} : { "--lk-display": font.fontFamily }) } as CSSProperties;
}

function Placed({ node, layout, widget, inert }: { node: BlockNode; layout: BlockLayout; widget: number | undefined; inert: boolean }) {
  const { value, games, game, colors, theme, videos } = usePage();
  const around = useContext(Around);
  const block = value.blocks[node.id];
  const type = block && Object.hasOwn(BLOCKS.types, block.type) ? BLOCKS.types[block.type]! : undefined;
  if (!block || !type) return null;
  if (games.length > 1 && block.games && !block.games.includes(game.id)) return null;
  const View = VIEWS[block.type];
  const container = type.container === true;
  if (!View && !container && block.type !== "space") return null;

  const s: Settings = filledSettings(settingsOf(type), block.settings, node.settings);
  const color = (key: string) => colorOf(s[key], colors, theme);
  const frame = frameStyle(s, colors, theme);
  const selfFramed = SELF_FRAMED.has(block.type);
  // A logo's height is its picture's: a name under it comes on top of that, and one instead of it is lower.
  const box: Place = block.type === "logo" && typeof node.height === "number" ? { ...node, height: "auto" } : { ...node };
  // These have no width of their own: a bar takes the room there is, so nothing moves with its text.
  if (node.width === undefined || node.width === "auto") {
    if (block.type === "progress") box.width = node.free ? 240 : "fill";
    if (block.type === "trailer" && (node.free || layout.arrange === "row")) box.width = 240;
  }
  const protect = !givesWay(node, value.blocks);
  const place = node.free
    ? freeStyle(node.free, box, around.rtl)
    : placeStyle(box, layout, {
        protect,
        widget,
        holds: container && protect,
        first: givesWayFirst(node, value.blocks),
        least: container ? leastWidth(node, value.blocks, { picker: around.picker, games: games.length > 1 }) : block.type === "progress" ? LEAST_WIDTH.progress : undefined,
      });
  const fades = games.length > 1 && !around.fading && !holdsGames(node, value.blocks);
  const id = { "data-block": node.id, "data-type": block.type, inert: inert || undefined };

  if (container) {
    const picture: string | undefined = s.picture;
    const fill = color("background");
    const inside = { ...around, onArt: around.onArt && !fill && !picture, fading: around.fading || fades };
    // The colour is a layer of its own, so it can fade out without the blocks on it.
    const { background: _colour, opacity, ...edge } = frame;
    const [start, end] = around.rtl ? ["right", "left"] : ["left", "right"];
    const towards = ({ start, end, top: "top", bottom: "bottom" } as Record<string, string>)[s.fade];
    const mask = towards ? `linear-gradient(to ${towards}, #000, transparent)` : undefined;
    return (
      <Container {...id} node={node} holds={protect && !node.free} fades={fades} style={{ ...layoutStyle(node.layout), ...paddingStyle(node.padding), ...edge, opacity, ...place }}>
        {(fill || picture) && (
          <div aria-hidden className="absolute inset-0 -z-10 overflow-hidden rounded-[inherit]" style={{ maskImage: mask, WebkitMaskImage: mask }}>
            {picture && <BackgroundMedia src={picture} kind={videos?.has(`${node.id}/picture`) ? "video" : undefined} fit={s.pictureFit} className="absolute inset-0" />}
            {fill && <div className="absolute inset-0" style={{ background: fade(fill, picture && s.backgroundOpacity === 100 ? 100 : s.backgroundOpacity) }} />}
          </div>
        )}
        <Around.Provider value={inside}>
          <Blocks nodes={node.children} layout={node.layout ?? {}} />
        </Around.Provider>
      </Container>
    );
  }
  if (!View) return <div {...id} aria-hidden style={place} />;

  const size: number | undefined = node.textSize ?? (type.placement?.textSize?.default as number | undefined);
  const accent = ACCENTED[block.type] && s[ACCENTED[block.type]!] !== "accent" ? color(ACCENTED[block.type]!) : undefined;
  const text = color(TEXT_COLOR[block.type] ?? "color");
  const style: CSSProperties = {
    ...(size === undefined ? {} : BASE_TEXT[block.type] ? textSizes(size, BASE_TEXT[block.type]!(s)) : { fontSize: size }),
    ...(s.font && !selfFramed ? fonts(block.type, s.font) : {}),
    ...(text ? ({ color: text, "--lk-foreground": text } as CSSProperties) : {}),
    ...(accent ? accentVars(accent) : {}),
    ...(s.align ? { textAlign: sideOf(s.align, around.rtl) } : {}),
    ...(around.onArt && around.shadow && SHADOWED.has(block.type) && !color("background") ? { textShadow: around.shadow } : {}),
    ...(selfFramed ? {} : { ...frame, ...paddingStyle(node.padding) }),
    ...place,
    ...(block.type === "progress" ? { minWidth: LEAST_WIDTH.progress } : {}),
    ...(block.type === "games" ? { minHeight: leastListSize(s.emblemSize), minWidth: leastListSize(s.emblemSize), ...(node.free ? {} : { flexShrink: 1 }) } : {}),
    ...(LINES[block.type] ? wholeLines(LINES[block.type]!, node.padding) : {}),
  };
  const inRow = layout.arrange === "row";
  const view = <View id={node.id} block={block} node={node} s={s} frame={selfFramed ? { ...frame, ...paddingStyle(node.padding) } : {}} color={color} />;
  return (
    <Leaf
      {...id}
      data-lk-solid={accent ? "" : undefined}
      className={cn(
        "relative box-border min-w-0 empty:hidden",
        around.moves && (around.inTitleBar || STILL.has(block.type)) ? BUTTONS_ONLY : "pointer-events-auto",
        widget !== undefined ? !inRow && WHOLE : !protect && CLIPPED,
        // Only along the list: a mark that reaches past its tile adds no second scrollbar.
        block.type === "games" && (s.arrange === "row" ? "overflow-x-auto overflow-y-hidden" : "overflow-x-hidden overflow-y-auto"),
        fades && FADE,
      )}
      style={style}
      width={box.width}
      measured={widget !== undefined && inRow}
      lines={LINES[block.type] !== undefined}
    >
      {view}
    </Leaf>
  );
}

type Ids = { "data-block": string; "data-type": string; inert: boolean | undefined };

function Container({ node, holds, fades, style, children, ...id }: Ids & { node: BlockNode; holds: boolean; fades: boolean; style: CSSProperties; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLeastHeight(ref, node, usePage().value.blocks, holds);
  const filled = (node.children ?? []).length > 0;
  return (
    <div {...id} ref={ref} data-holds={filled ? "blocks" : "nothing"} className={cn("pointer-events-none relative isolate box-border", filled && GONE_WHEN_EMPTY, fades && FADE)} style={style}>
      {children}
    </div>
  );
}

function Leaf({ width, measured, lines, ...div }: Ids & { "data-lk-solid"?: string; className: string; style: CSSProperties; width: BlockNode["width"]; measured: boolean; lines: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useWholeOrHidden(ref, width, measured);
  useCutLines(ref, lines);
  return <div ref={ref} {...div} />;
}

/**
 * A container none of whose blocks has anything to show takes no room (in the console's editor it stays, so blocks can be
 * dropped in it). One without blocks is a coloured panel.
 */
const GONE_WHEN_EMPTY = "[html:not([data-editing])_&:not(:has([data-block]:not([data-holds]):not([data-type=space]):not(:empty),[data-holds=nothing]))]:hidden!";

/** Squeezed, a block shows less of itself and never lies over the next one. A little room for the focus ring. */
const CLIPPED = "overflow-clip [overflow-clip-margin:4px]";

/** Blocks with nothing to click but links: on a page behind the title bar the window is moved by them. */
const STILL = new Set(["text", "logo", "picture", "status", "countdown", "playerCount", "welcome", "progress"]);

/** The height of a line of the texts that are cut at whole lines. */
const LINES: Record<string, string> = { text: "1lh", welcome: "1.7em" };

/** The lines that fit (`useCutLines`), at least one. */
function wholeLines(line: string, padding: BlockNode["padding"]): CSSProperties {
  const p = paddingStyle(padding);
  const down = ((p.paddingBlockStart as number | undefined) ?? 0) + ((p.paddingBlockEnd as number | undefined) ?? 0);
  // The margin leaves the shadow of the text whole.
  return { overflowClipMargin: 12, minHeight: `calc(${line} + ${down}px)` } as CSSProperties;
}

/** A text's side of the page: its own direction, which the browser goes by, may be the other one. */
const sideOf = (align: string, rtl: boolean): CSSProperties["textAlign"] => (align === "center" ? "center" : (align === "end") === rtl ? "left" : "right");

/**
 * A widget shown whole or not at all (in a row, `useWholeOrHidden`): an empty first line, then the widget; when it is taller than the block's room it
 * wraps into a second column, out of sight.
 */
const WHOLE = "flex flex-col flex-wrap overflow-hidden before:h-0 before:w-full before:content-[''] [&>*]:w-full";

/** The title bar's height (`h-9`). */
const TITLE_BAR = 36;

/** Shown when no progress block is placed and there is something to say, so updates and errors are never hidden. */
function Strip() {
  const { controller, update, error } = usePage();
  const quiet = (controller.state === "ready" || controller.state === "running" || controller.state === "idle") && !error;
  const updating = update.installing || update.installFailed || (update.deferred && update.available);
  return quiet && !updating ? null : <StripMessage />;
}

function StripMessage() {
  const { controller, update, busy } = usePage();
  const ref: RefObject<HTMLDivElement | null> = useRef(null);
  const side = useStripSide(ref, TITLE_BAR);
  return (
    <div ref={ref} data-strip={side} className={cn("absolute inset-x-0 z-30 bg-background/85 px-4 py-2 backdrop-blur-sm", side === "top" ? "top-9" : "bottom-0")}>
      <ConfigError />
      <ProgressLine game={controller} update={update} busy={busy} wrapError />
    </div>
  );
}
