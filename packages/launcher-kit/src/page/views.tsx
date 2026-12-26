import type { ComponentType, CSSProperties, ReactNode } from "react";
import { Settings as Gear } from "lucide-react";
import { BackgroundMedia } from "../components/BackgroundMedia";
import { ChannelPicker } from "../components/ChannelPicker";
import { Countdown } from "../components/Countdown";
import { Discord } from "../components/Discord";
import { LaunchOptionField } from "../components/LaunchOptionField";
import { openExternal, safeUrl } from "../components/Links";
import { Logo } from "../components/Logo";
import { PlayButton } from "../components/PlayButton";
import { PlayerCount } from "../components/PlayerCount";
import { ProgressLine } from "../components/ProgressLine";
import { ReleaseNotes } from "../components/ReleaseNotes";
import { ServerStatus } from "../components/ServerStatus";
import { Trailer } from "../components/Trailer";
import { cn } from "../components/ui/cn";
import { Welcome } from "../components/Welcome";
import { blockFont, blockFontId } from "../fonts";
import { useWelcome } from "../hooks/useContent";
import { usePrefs } from "../hooks/usePrefs";
import { useReleaseNotes } from "../hooks/useReleaseNotes";
import { t } from "../i18n";
import { accentVars } from "../theme";
import { usePage, type BlockViewProps } from "./context";
import { LinksBlock } from "./LinksBlock";
import { NewsBlock } from "./NewsBlock";

/** What a `game`'s own content is asked for by: one game's launcher reads the launcher's. */
function useGameId(): string | undefined {
  const { games, game } = usePage();
  return games.length > 1 ? game.id : undefined;
}

/** `children` as a link when `link` is an http(s) address. */
function Linked({ link, className, children }: { link: string | undefined; className?: string; children: ReactNode }) {
  const url = link ? safeUrl(link) : null;
  if (!url) return <>{children}</>;
  return (
    <a href={url.href} target="_blank" rel="noreferrer noopener" onClick={openExternal} className={cn("block hover:opacity-85", className)}>
      {children}
    </a>
  );
}

const CORNERS: Record<string, number> = { rounded: 8, square: 0, pill: 999 };

function PlayBlock({ s, node, frame, color }: BlockViewProps) {
  const { controller, playDisabled, onInstall } = usePage();
  const hex = s.shape === "hex";
  const style: CSSProperties = {
    ...(hex ? {} : { borderRadius: CORNERS[s.shape] }),
    fontSize: node.textSize ?? 20,
    ...blockFont(s.font),
    ...(color("textColor") ? { color: color("textColor") } : {}),
    ...frame,
  };
  return (
    <PlayButton
      game={controller}
      disabled={playDisabled}
      icon={s.icon}
      shape={hex ? "hex" : "rect"}
      readyLabel={s.word === "start" ? "play.start" : "play.ready"}
      onInstall={onInstall}
      glow={s.glow}
      className={cn("w-full", node.height !== undefined && node.height !== "auto" && "h-full py-0")}
      style={style}
    />
  );
}

/** The core's error, if it couldn't start. */
export function ConfigError() {
  const { error } = usePage();
  if (!error) return null;
  return (
    <p role="alert" className="mb-1 truncate text-xs text-destructive">
      {error}
    </p>
  );
}

function ProgressBlock({ s }: BlockViewProps) {
  const { controller, update, busy } = usePage();
  return (
    <>
      <ConfigError />
      <ProgressLine game={controller} update={update} busy={busy} thickness={s.thickness} showText={s.text} />
    </>
  );
}

function StatusBlock({ s, color }: BlockViewProps) {
  const { game, controller, launcherVersion } = usePage();
  const gameId = useGameId();
  const version = s.version === "launcher" ? launcherVersion : s.version === "game" ? controller.version : undefined;
  return (
    <>
      <ServerStatus
        {...(game.statusUrl ? { url: game.statusUrl } : { gameId, showMessage: s.message, label: s.label })}
        showPlayers={s.players}
        dotColor={color("dotColor")}
      />
      {version && <span className="mt-1 block text-xs whitespace-nowrap tabular-nums opacity-60 first:mt-0">v{version}</span>}
    </>
  );
}

function LogoBlock({ s, node }: BlockViewProps) {
  const { game } = usePage();
  const src: string | undefined = s.source === "own" ? s.picture : s.source === "emblem" ? game.emblem : game.logo;
  if (!src && s.source === "own") return null;
  const height = typeof node.height === "number" ? node.height : undefined;
  if (src && s.name === "none") {
    // As big as its place: a width alone keeps the picture's shape.
    const wide = height === undefined && node.width !== undefined && node.width !== "auto";
    return (
      <Linked link={s.link}>
        <img
          src={src}
          alt=""
          draggable={false}
          style={{ height: node.height === "fill" ? "100%" : (height ?? (wide ? "auto" : 96)) }}
          className={cn("mx-auto max-w-full object-contain drop-shadow-[0_6px_18px_rgba(0,0,0,0.8)]", wide && "w-full")}
        />
      </Linked>
    );
  }
  return (
    <Linked link={s.link}>
      <Logo src={src} name={game.name} titleFont={blockFontId("title")} layout={s.name === "beside" ? "row" : "stack"} height={height ?? 96} hug />
    </Linked>
  );
}

function TextBlock({ s }: BlockViewProps) {
  const { game, serverName, launcherVersion } = usePage();
  const texts: Record<string, string | undefined> = {
    own: s.text,
    name: game.name,
    tagline: game.tagline,
    server: serverName,
    version: launcherVersion && `v${launcherVersion}`,
  };
  const text = texts[s.source]?.trim();
  if (!text) return null;
  const own = s.source === "own";
  return (
    <Linked link={s.link}>
      <span
        dir="auto"
        className={cn("block", own ? "break-words whitespace-pre-line" : "truncate", s.bold && "font-semibold", s.capitals && "uppercase")}
        style={{ letterSpacing: s.spacing ? `${s.spacing / 100}em` : undefined, ...blockFont(s.font, text), textAlign: "inherit" }}
      >
        {text}
      </span>
    </Linked>
  );
}

function PictureBlock({ id, s, node }: BlockViewProps) {
  const { videos } = usePage();
  if (!s.picture) return null;
  const sized = node.height !== undefined && node.height !== "auto";
  return (
    <Linked link={s.link} className="size-full">
      <BackgroundMedia src={s.picture} kind={videos?.has(`${id}/picture`) ? "video" : undefined} fit={s.fit} className={sized ? undefined : "h-auto max-h-full"} />
    </Linked>
  );
}

function ButtonBlock({ s, frame, color }: BlockViewProps) {
  const text = s.text?.trim();
  const url = s.link ? safeUrl(s.link) : null;
  if (!text || !url) return null;
  const vars = accentVars(color("color"));
  return (
    <a
      href={url.href}
      target="_blank"
      rel="noreferrer noopener"
      onClick={openExternal}
      className="flex size-full min-w-0 items-center justify-center px-[1.1em] py-[0.55em] font-semibold transition hover:brightness-110"
      style={{ background: vars["--accent"], color: color("textColor") ?? vars["--accent-foreground"], borderRadius: CORNERS[s.shape], ...blockFont(s.font, text), ...frame }}
    >
      <span className="min-w-0 truncate">
        <bdi>{text}</bdi>
      </span>
    </a>
  );
}

/** The message as running text, at most `lines` lines: headings and paragraphs follow one another. */
const FLOWING =
  "leading-relaxed opacity-80 [&_:is(h1,h2,h3,p,ul,li)]:inline [&_:is(h1,h2,h3,p,li)]:after:content-['_'] [&_:is(h1,h2,h3)]:text-sm [&_:is(h1,h2,h3)]:font-semibold";

function WelcomeBlock({ s }: BlockViewProps) {
  const { markdown } = useWelcome({ gameId: useGameId() });
  if (markdown.trim() === "") return null;
  return (
    <div data-lines dir="auto" className={cn("overflow-hidden", FLOWING)} style={{ display: "-webkit-box", WebkitBoxOrient: "vertical", WebkitLineClamp: s.lines }}>
      <Welcome markdown={markdown} />
    </div>
  );
}

function ReleaseNotesBlock({ s, color }: BlockViewProps) {
  const { game } = usePage();
  const { notes } = useReleaseNotes({ gameId: game.id });
  const { markdown } = useWelcome({ gameId: useGameId() });
  const instead = s.whenEmpty === "welcome" ? markdown : "";
  if (notes.length === 0 && instead.trim() === "") return null;
  return (
    <div className="h-full overflow-y-auto [&_:is(h1,h2,h3)]:text-(--heading)" style={{ "--heading": color("headingColor") } as CSSProperties}>
      <ReleaseNotes notes={notes} limit={s.count} fallback={<Welcome markdown={instead} />} />
    </div>
  );
}

function LaunchOptionBlock({ s }: BlockViewProps) {
  const { launchOptions = [], game } = usePage();
  const prefs = usePrefs();
  const option = s.option ? launchOptions.find((o) => o.id === s.option) : launchOptions.find((o) => o.kind === "select");
  return option ? <LaunchOptionField gameId={game.id} option={option} prefs={prefs} bare /> : null;
}

function SettingsBlock({ s }: BlockViewProps) {
  const { onSettings } = usePage();
  const name = t("window.settings");
  return (
    <button
      type="button"
      aria-label={name}
      title={s.show === "icon" ? name : undefined}
      onClick={onSettings}
      className="flex size-full min-w-0 cursor-pointer items-center justify-center gap-2 rounded-md p-1.5 opacity-85 transition outline-none hover:bg-foreground/10 hover:opacity-100 focus-visible:ring-2 focus-visible:ring-accent/60"
    >
      {s.show !== "text" && <Gear className="size-[1.25em] shrink-0" />}
      {s.show !== "icon" && <span className="min-w-0 truncate">{name}</span>}
    </button>
  );
}

function ChannelsBlock({ s, node, frame, color }: BlockViewProps) {
  const { game, pickerDisabled } = usePage();
  const sized = node.height !== undefined && node.height !== "auto";
  return (
    <ChannelPicker
      gameId={game.id}
      disabled={pickerDisabled}
      className={cn("w-full", sized && "h-full")}
      triggerClassName={cn("w-full max-w-full min-w-0", sized && "h-full")}
      triggerStyle={{ background: color("color"), color: color("textColor"), fontSize: "inherit", ...blockFont(s.font), ...frame }}
    />
  );
}

/** Each block type's view. A type without one is left out of the page. */
export const VIEWS: Record<string, ComponentType<BlockViewProps>> = {
  play: PlayBlock,
  progress: ProgressBlock,
  status: StatusBlock,
  links: LinksBlock,
  logo: LogoBlock,
  text: TextBlock,
  picture: PictureBlock,
  button: ButtonBlock,
  welcome: WelcomeBlock,
  news: NewsBlock,
  releaseNotes: ReleaseNotesBlock,
  countdown: ({ s }) => <Countdown target={s.at} label={s.title} endedLabel={s.done} hideWhenEnded={s.hideWhenEnded} variant={s.look === "line" ? "inline" : "tiles"} />,
  discord: ({ s, frame }) => (s.invite || s.serverId ? <Discord invite={s.invite} serverId={s.serverId} label={s.label} variant={s.look} style={frame} /> : null),
  trailer: ({ s, frame }) => <Trailer url={s.url} title={s.title} poster={s.poster} style={frame} />,
  playerCount: ({ s }) => <PlayerCount gameId={useGameId()} label={s.label} showMax={s.most} variant={s.look} />,
  settings: SettingsBlock,
  launchOption: LaunchOptionBlock,
  channels: ChannelsBlock,
};

/** These draw their own box, so the frame goes on it rather than around it. */
export const SELF_FRAMED = new Set(["play", "button", "channels", "discord", "trailer"]);

/** The size of the kit component's main text, which a block's text size replaces. */
export const BASE_TEXT: Record<string, (s: Record<string, unknown>) => number> = {
  progress: () => 12,
  status: () => 12,
  news: (s) => (s.show === "one" ? 20 : 14),
  welcome: () => 14,
  releaseNotes: () => 14,
  countdown: () => 20,
  discord: () => 14,
  trailer: () => 14,
  playerCount: (s) => (s.look === "big" ? 30 : 12),
  launchOption: () => 14,
};

/** Types that paint in the accent; the setting that replaces it. */
export const ACCENTED: Record<string, string> = { play: "color", progress: "color" };
/** The setting with the colour of a type's text. */
export const TEXT_COLOR: Record<string, string> = { progress: "textColor", channels: "textColor", play: "", button: "", news: "" };
