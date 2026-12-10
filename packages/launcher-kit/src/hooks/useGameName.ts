import { useEffect, useState } from "react";
import { games } from "@ludix/sdk";

/**
 * The game's display name for a confirmation: the host's `gameName` (a template passes its `serverName`), else the
 * last part of the game's install folder ("Aurora Online" for D:\Games\Aurora Online), else the game id.
 */
export function useGameName(gameId: string, given: string | undefined, enabled: boolean): string {
  const [dirName, setDirName] = useState<{ id: string; name: string }>();
  useEffect(() => {
    if (given || !enabled) return;
    let live = true;
    games().then(
      (list) => {
        const dir = list.find((g) => g.id === gameId)?.installDir;
        const leaf = dir?.split(/[\\/]/).filter(Boolean).pop();
        if (live && leaf) setDirName({ id: gameId, name: leaf });
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [gameId, given, enabled]);
  return given || (dirName?.id === gameId ? dirName.name : gameId);
}
