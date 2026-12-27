import { createContext, useContext, type CSSProperties, type ReactNode } from "react";
import type { Block, BlockNode, BlocksValue, BlockSize } from "../blocks";
import type { LaunchOption } from "../core";
import type { GameController } from "../hooks/useGame";
import type { LauncherUpdateController } from "../hooks/useLauncherUpdate";
import type { EffectiveTheme } from "../look";
import type { Link } from "../components/Links";
import type { PageColors, Settings } from "./style";

/** A game of the launcher as its blocks show it. */
export interface BlockGame {
  id: string;
  name: string;
  tagline?: string;
  /** Pictures as URLs. */
  logo?: string;
  emblem?: string;
  links?: readonly Link[];
  /** The game's own status address; without one its blocks show the status published in the console. */
  statusUrl?: string;
  /** `#rrggbb`: its colour in the game list; without one, the page's accent. */
  accent?: string;
}

export interface BlockPageProps {
  /** A `blocks` option's value that passed `blocksProblems`, its pictures replaced by URLs. */
  value: BlocksValue;
  /** The arrangement to draw (`BLOCKS.windowSizes[windowSize]`). */
  size: BlockSize;
  /** The launcher's colours in the mode shown (`paletteColours` and the accent). */
  colors: PageColors;
  theme: EffectiveTheme;
  /** The artwork behind everything. */
  background?: { src: string; kind?: "image" | "video" };
  /** `<block>/<setting>` of every picture that is a video, for URLs that don't say so (the editor's blob: ones). */
  videos?: ReadonlySet<string>;
  serverName: string;
  games: readonly BlockGame[];
  /** The game the player picked. */
  game: BlockGame;
  controller: GameController;
  /** Every game's, by id: the game list shows their updates and downloads. */
  controllers?: Readonly<Record<string, GameController>>;
  /** The player picked a game in the list. */
  onGame?: (id: string) => void;
  /**
   * The open settings, over the page. A game list that is as high as the window, at one of its sides, stays beside them.
   * The settings bring the window's buttons.
   */
  settings?: ReactNode;
  update: LauncherUpdateController;
  /** Another game is updating or running. */
  busy?: boolean;
  /** Undefined until the core answered. */
  launcherVersion?: string;
  /** The launch options of `game`. */
  launchOptions?: readonly LaunchOption[];
  /** The core couldn't read the launcher's config. */
  error?: string;
  playDisabled?: boolean;
  pickerDisabled?: boolean;
  /** See `PlayButton`. */
  onInstall?: () => void;
  onSettings: () => void;
}

export const PageContext = createContext<BlockPageProps | null>(null);

export function usePage(): BlockPageProps {
  const page = useContext(PageContext);
  if (!page) throw new Error("a block is drawn only inside a BlockPage");
  return page;
}

/** What a block's view gets. */
export interface BlockViewProps {
  id: string;
  block: Block;
  node: BlockNode;
  /** Every setting: the defaults, the block's own, this window size's. */
  s: Settings;
  /** The block's frame, for the types that are their own frame (`SELF_FRAMED`); empty for the others. */
  frame: CSSProperties;
  /** `s[key]` as `#rrggbb`, or undefined for `auto` and `none`. */
  color: (key: string) => string | undefined;
}
