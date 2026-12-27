import type { CSSProperties } from "react";
import { cn } from "../components/ui/cn";
import { BLOCKS, type BlockNode, type BlocksValue } from "../blocks";
import type { GameController } from "../hooks/useGame";
import { t } from "../i18n";
import { usePage, type BlockViewProps } from "./context";

/** The room round the tiles: the ring and the glow of one stay whole. */
const ROOM = 8;

/** Whether the block is the game list, or a container with it inside. */
export const holdsGames = (node: BlockNode, blocks: BlocksValue["blocks"]): boolean =>
  blocks[node.id]?.type === "games" || (node.children ?? []).some((c) => holdsGames(c, blocks));

/** The list scrolls when it is lower than its games: one of them stays in sight. */
export const leastListHeight = (emblemSize: unknown): number =>
  (typeof emblemSize === "number" ? emblemSize : (BLOCKS.types.games!.settings.emblemSize!.default as number)) + 2 * ROOM;

/** 0 to 1 while a game downloads. */
function share(c: GameController | undefined): number | undefined {
  if (c?.state !== "updating" || !c.progress || c.progress.total <= 0) return undefined;
  return Math.min(1, c.progress.done / c.progress.total);
}

const ROUND: Record<string, number> = { rounded: 0.25, square: 0, circle: 0.5 };

/** The launcher's games to pick from, a tile each. Nothing with one game. */
export function GamesBlock({ s, color }: BlockViewProps) {
  const { games, game, controllers, onGame, settings } = usePage();
  if (games.length < 2) return null;
  const across = s.arrange === "row";
  const size: number = s.emblemSize;
  const corner = ROUND[s.shape]!;
  return (
    <ul aria-label={t("games.title")} className={cn("flex min-w-full", across ? "w-max flex-row" : "flex-col")} style={{ gap: s.gap, padding: across ? ROOM : `${ROOM}px 0` }}>
      {games.map((g) => {
        const c = controllers?.[g.id];
        const chosen = g.id === game.id;
        const shown = chosen && !settings;
        const accent = (s.chosenColor === "accent" ? g.accent : undefined) ?? color("chosenColor") ?? "var(--accent)";
        const p = s.downloads ? share(c) : undefined;
        const flag = !s.updates ? undefined : c?.state === "error" ? "error" : c?.available ? "update" : undefined;
        return (
          <li key={g.id} className={cn("relative flex min-w-0", across ? "shrink-0" : "w-full", !s.names && "justify-center")}>
            {chosen && (
              <span
                aria-hidden
                className={cn("absolute", across ? "inset-x-[20%] -bottom-2 h-1 rounded-t-sm" : "inset-y-[20%] start-0 w-1 rounded-e-sm")}
                style={{ background: accent }}
              />
            )}
            <button
              type="button"
              aria-label={g.name}
              aria-current={chosen ? "page" : undefined}
              title={g.name}
              data-game={g.id}
              data-shown={shown}
              data-flag={flag}
              onClick={() => onGame?.(g.id)}
              style={{ "--tile": accent } as CSSProperties}
              className={cn(
                "group flex min-w-0 cursor-pointer items-center gap-2.5 outline-none",
                s.names && (across ? "max-w-40 flex-col" : "w-full ps-3 pe-2 text-start"),
              )}
            >
              <span
                style={{ width: size, height: size, borderRadius: size * corner }}
                className={cn(
                  "relative grid shrink-0 place-items-center border transition [--tile-base:#0c1018] light:[--tile-base:var(--lk-panel)]",
                  "bg-[radial-gradient(70%_70%_at_50%_35%,color-mix(in_srgb,var(--tile)_25%,transparent),var(--tile-base)_75%)] group-focus-visible:ring-2 group-focus-visible:ring-(--tile)",
                  shown
                    ? "border-(--tile) shadow-[0_0_0_1px_var(--tile),0_0_22px_-4px_var(--tile)]"
                    : "border-white/10 opacity-60 group-hover:opacity-90 light:border-foreground/12 light:opacity-75",
                )}
              >
                {g.emblem ? (
                  <img
                    src={g.emblem}
                    alt=""
                    draggable={false}
                    className="size-3/4 object-contain drop-shadow-[0_2px_4px_rgba(0,0,0,0.8)] light:drop-shadow-[0_1px_3px_rgba(0,0,0,0.35)]"
                  />
                ) : (
                  <span className="font-bold" style={{ fontSize: Math.round(size / 3) }}>
                    {[...g.name.trim()][0]?.toUpperCase()}
                  </span>
                )}
                {p !== undefined && (
                  <svg aria-hidden data-progress viewBox="0 0 70 70" className="pointer-events-none absolute -inset-[12.5%] size-[125%] text-white/13 light:text-foreground/15">
                    <rect x="2" y="2" width="66" height="66" rx={corner * 72} fill="none" stroke="currentColor" strokeWidth="3" />
                    <rect x="2" y="2" width="66" height="66" rx={corner * 72} fill="none" stroke={accent} strokeWidth="3" pathLength={100} strokeDasharray={`${p * 100} 100`} />
                  </svg>
                )}
                {flag && (
                  <span
                    aria-hidden
                    className="absolute -end-1 -bottom-1 size-4 rounded-full border-[3px] border-[color-mix(in_srgb,var(--lk-background)_40%,#020607)] light:border-panel"
                    style={{ background: flag === "error" ? "#ef4444" : accent }}
                  />
                )}
              </span>
              {s.names && (
                <span dir="auto" className={cn("max-w-full min-w-0 truncate", shown ? "font-semibold" : "opacity-70 group-hover:opacity-100")}>
                  {g.name}
                </span>
              )}
            </button>
          </li>
        );
      })}
    </ul>
  );
}
