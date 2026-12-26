import { createContext, useContext, type CSSProperties } from "react";
import { BLOCKS, settingsOf, type BlockArea, type BlockLayout, type BlockNode } from "../blocks";
import { BackgroundMedia } from "../components/BackgroundMedia";
import { ProgressLine } from "../components/ProgressLine";
import { TitleBar } from "../components/TitleBar";
import { cn } from "../components/ui/cn";
import { blockFont } from "../fonts";
import { languageInfo, useLanguage } from "../i18n";
import { accentVars } from "../theme";
import { PageContext, usePage, type BlockPageProps } from "./context";
import {
  colorOf,
  fade,
  filledSettings,
  frameStyle,
  freeStyle,
  givesWay,
  isWidget,
  layoutStyle,
  leastWidth,
  paddingStyle,
  placedTypes,
  placeStyle,
  shadeStyles,
  textSizes,
  type Settings,
} from "./style";
import { ACCENTED, BASE_TEXT, ConfigError, SELF_FRAMED, TEXT_COLOR, VIEWS } from "./views";

export type { BlockGame, BlockPageProps } from "./context";
export type { PageColors } from "./style";

interface Surroundings {
  /** Nothing with a colour or a picture is between the text and the artwork. */
  onArt: boolean;
  inTitleBar: boolean;
  shadow: string | undefined;
  rtl: boolean;
}
const Around = createContext<Surroundings>({ onArt: true, inTitleBar: false, shadow: undefined, rtl: false });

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
  const { value, size, colors, theme, background, onSettings } = props;
  const rtl = languageInfo(useLanguage()).dir === "rtl";
  const arrangement = value.sizes[size];
  if (!arrangement) return null;
  const s = filledSettings(BLOCKS.page, value.settings, arrangement.settings);
  const placed = placedTypes(value, size);

  const bar = colorOf(arrangement.titleBar?.background, colors, theme);
  const around: Surroundings = { onArt: true, inTitleBar: false, shadow: s.textShadow ? TEXT_SHADOW[theme] : undefined, rtl };
  return (
    <PageContext.Provider value={props}>
      {background && (
        <div data-background className="absolute inset-0 overflow-hidden" style={{ "--focus": `${s.focusX}% ${s.focusY}%` } as CSSProperties}>
          <BackgroundMedia src={background.src} kind={background.kind} className={cn("object-(--focus)", s.mirror && "-scale-x-100")} />
        </div>
      )}
      {shadeStyles(s, colors, theme, rtl).map((backgroundImage) => (
        <div key={backgroundImage} data-shade aria-hidden className="pointer-events-none absolute inset-0" style={{ backgroundImage }} />
      ))}
      {/* Never in the way of the window buttons: the bar is above the page, whatever is placed there. */}
      <TitleBar
        onSettings={placed.has("settings") ? undefined : onSettings}
        maximizable={false}
        className="bg-transparent ps-0"
        style={bar ? { background: fade(bar, arrangement.titleBar?.backgroundOpacity ?? 100) } : undefined}
      >
        <Around.Provider value={{ ...around, inTitleBar: true, onArt: !bar }}>
          <Area area={arrangement.titleBar} row titleBar className="h-full w-full" />
        </Around.Provider>
      </TitleBar>
      {!placed.has("progress") && <Strip />}
      <Around.Provider value={around}>
        <Area
          area={arrangement.page}
          className={arrangement.behindTitleBar ? "absolute inset-0" : "relative min-h-0 flex-1"}
          background={colorOf(arrangement.page.background, colors, theme)}
        />
      </Around.Provider>
    </PageContext.Provider>
  );
}

/** The page's or the title bar's own container. */
function Area({ area, row = false, titleBar = false, background, className }: { area?: BlockArea; row?: boolean; titleBar?: boolean; background?: string; className: string }) {
  const layout: BlockLayout = { ...(row ? { arrange: "row", align: "center" } : {}), ...area?.layout };
  return (
    <div
      data-area={titleBar ? "titleBar" : "page"}
      data-page={titleBar ? undefined : ""}
      data-tauri-drag-region={titleBar || undefined}
      className={cn("isolate", className)}
      style={{ ...layoutStyle(layout), ...paddingStyle(area?.padding), ...(background ? { background: fade(background, area?.backgroundOpacity ?? 100) } : {}) }}
    >
      <Blocks nodes={area?.children} layout={layout} />
    </div>
  );
}

function Blocks({ nodes = [], layout }: { nodes?: BlockNode[]; layout: BlockLayout }) {
  const { value } = usePage();
  let widgets = 0;
  return nodes.map((node) => {
    const widget = !node.free && isWidget(value.blocks[node.id]?.type) ? widgets++ : undefined;
    return <Placed key={node.id} node={node} layout={layout} widget={widget} />;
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

function Placed({ node, layout, widget }: { node: BlockNode; layout: BlockLayout; widget: number | undefined }) {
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
  const box = block.type === "logo" && typeof node.height === "number" ? { ...node, height: "auto" as const } : node;
  const place = node.free
    ? freeStyle(node.free, box, around.rtl)
    : placeStyle(box, layout, { protect: !givesWay(node, value.blocks), widget, least: container ? leastWidth(node, value.blocks) : undefined });
  const id = { "data-block": node.id, "data-type": block.type };

  if (container) {
    const picture: string | undefined = s.picture;
    const fill = color("background");
    const inside = { ...around, onArt: around.onArt && !fill && !picture };
    // The colour is a layer of its own, so it can fade out without the blocks on it.
    const { background: _colour, opacity, ...edge } = frame;
    const [start, end] = around.rtl ? ["right", "left"] : ["left", "right"];
    const towards = ({ start, end, top: "top", bottom: "bottom" } as Record<string, string>)[s.fade];
    const mask = towards ? `linear-gradient(to ${towards}, #000, transparent)` : undefined;
    return (
      <div {...id} className="pointer-events-none relative isolate box-border" style={{ ...layoutStyle(node.layout), ...paddingStyle(node.padding), ...edge, opacity, ...place }}>
        {(fill || picture) && (
          <div aria-hidden className="absolute inset-0 -z-10 overflow-hidden rounded-[inherit]" style={{ maskImage: mask, WebkitMaskImage: mask }}>
            {picture && <BackgroundMedia src={picture} kind={videos?.has(`${node.id}/picture`) ? "video" : undefined} fit={s.pictureFit} className="absolute inset-0" />}
            {fill && <div className="absolute inset-0" style={{ background: fade(fill, picture && s.backgroundOpacity === 100 ? 100 : s.backgroundOpacity) }} />}
          </div>
        )}
        <Around.Provider value={inside}>
          <Blocks nodes={node.children} layout={node.layout ?? {}} />
        </Around.Provider>
      </div>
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
    ...(s.align ? { textAlign: s.align } : {}),
    ...(around.onArt && around.shadow && SHADOWED.has(block.type) && !color("background") ? { textShadow: around.shadow } : {}),
    ...(selfFramed ? {} : { ...frame, ...paddingStyle(node.padding) }),
    ...place,
  };
  const whole = widget !== undefined && layout.arrange !== "row" && layout.arrange !== "grid";
  const view = <View id={node.id} block={block} node={node} s={s} frame={selfFramed ? { ...frame, ...paddingStyle(node.padding) } : {}} color={color} />;
  return (
    <div
      {...id}
      data-lk-solid={accent ? "" : undefined}
      // In the title bar only what can be clicked takes the pointer: the rest moves the window.
      className={cn("relative box-border min-w-0 empty:hidden", around.inTitleBar ? "pointer-events-none [&_:is(a,button)]:pointer-events-auto" : "pointer-events-auto", whole && WHOLE)}
      style={style}
    >
      {view}
    </div>
  );
}

/**
 * A widget shown whole or not at all: an empty first line, then the widget; when it is taller than the block's room it
 * wraps into a second column, out of sight.
 */
const WHOLE = "flex flex-col flex-wrap overflow-hidden before:h-0 before:w-full before:content-[''] [&>*]:w-full";

/** Shown when no progress block is placed and there is something to say, so updates and errors are never hidden. */
function Strip() {
  const { controller, update, busy, error } = usePage();
  const quiet = (controller.state === "ready" || controller.state === "running" || controller.state === "idle") && !error;
  const updating = update.installing || update.installFailed || (update.deferred && update.available);
  if (quiet && !updating) return null;
  return (
    <div data-strip className="absolute inset-x-0 top-9 z-30 bg-background/85 px-4 py-2 backdrop-blur-sm">
      <ConfigError />
      <ProgressLine game={controller} update={update} busy={busy} />
    </div>
  );
}
