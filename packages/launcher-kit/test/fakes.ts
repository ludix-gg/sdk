import { vi } from "vitest";
import type { GameController } from "../src/hooks/useGame";
import type { PublicConfig } from "../src/core";

export function fakeGame(over: Partial<GameController> = {}): GameController {
  return {
    id: "main",
    state: "idle",
    check: vi.fn(async () => {}),
    update: vi.fn(async () => {}),
    repair: vi.fn(async () => {}),
    play: vi.fn(async () => {}),
    ...over,
  };
}

export function fakeConfig(over: Partial<PublicConfig> = {}): PublicConfig {
  return {
    template: { id: "hero", version: "1.0.0" },
    values: { links: [{ label: "Discord", url: "https://discord.gg/abc" }] },
    launchOptions: [],
    games: [{ id: "main" }],
    launcherVersion: "1.4.0",
    cdn: "https://cdn.example.com",
    ...over,
  };
}
