import { useEffect, useRef, useState } from "react";
import {
  core,
  mockNews,
  mockReleaseNotes,
  mockWelcome,
  NewsCards,
  LauncherUpdateNotice,
  PlayButton,
  ProgressBar,
  ReleaseNotes,
  SettingsModal,
  TitleBar,
  useGame,
  useLauncherUpdate,
  Welcome,
  WhatsNew,
  type GameController,
  type PublicConfig,
} from "@ludix/launcher-kit";

/** The demo's two games (ids from launcher.config.json). */
const GAMES = [
  { id: "alpha", name: "Alpha" },
  { id: "beta", name: "Beta" },
] as const;

/** Mocked news, welcome and patch notes: the demo shows what these slots look like. Not fetched. */
const NEWS = mockNews();
const WELCOME = mockWelcome();
const NOTES = mockReleaseNotes();

/**
 * The demo launcher: the Hero layout with a game switcher. Start-up checks for a launcher
 * self-update first (installing it and relaunching if found), then updates both games. Play
 * goes through the core, which builds the game's arguments natively.
 */
export function App() {
  const [config, setConfig] = useState<PublicConfig>();
  const [configError, setConfigError] = useState<string>();
  const [selected, setSelected] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [panel, setPanel] = useState<"welcome" | "notes">("welcome");
  const alpha = useGame("alpha");
  const beta = useGame("beta");
  const games: GameController[] = [alpha, beta];
  const game = games[selected]!;
  const launcher = useLauncherUpdate({ autoInstall: true });

  useEffect(() => {
    core.config().then(setConfig, (e: Error) => setConfigError(e.message));
  }, []);

  // Once the launcher check is done and no launcher install is running (none found, or it failed),
  // bring both games up to date.
  const started = useRef(false);
  useEffect(() => {
    if (started.current || !launcher.settled) return;
    started.current = true;
    void alpha.update();
    void beta.update();
  }, [launcher.settled, alpha, beta]);

  return (
    <div className="flex h-full flex-col bg-[radial-gradient(120%_90%_at_75%_20%,#3b2a6b_0%,#1a1530_45%,#0d0c16_100%)]">
      <TitleBar onSettings={() => setSettingsOpen(true)}>
        <span data-tauri-drag-region className="text-xs text-foreground/70">
          Ludix demo launcher
        </span>
      </TitleBar>

      <main className="relative flex-1">
        <div className="absolute top-8 left-8">
          <h1 className="text-4xl font-extrabold tracking-[0.08em]">DEMO LAUNCHER</h1>
          <p className="mt-1 text-sm text-foreground/60">Two games, one launcher, on the Ludix SDK</p>
          <div role="tablist" aria-label="Game" className="mt-5 flex gap-2">
            {GAMES.map((g, i) => (
              <button
                key={g.id}
                type="button"
                role="tab"
                aria-selected={selected === i}
                onClick={() => setSelected(i)}
                className={
                  "cursor-pointer rounded-md px-3 py-1.5 text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent/60 " +
                  (selected === i ? "bg-accent/30 text-foreground outline-1 outline-accent/70" : "bg-white/7 text-foreground/70 hover:bg-white/12")
                }
              >
                {g.name}
                <span className="ml-2 text-xs text-foreground/50">{stateLabel(games[i]!)}</span>
              </button>
            ))}
          </div>
        </div>

        <div className="absolute top-8 right-8 flex max-h-[45%] w-[32%] min-w-64 flex-col rounded-lg border border-white/10 bg-white/7 p-3 backdrop-blur-sm">
          <div role="tablist" aria-label="Panel" className="mb-2 flex gap-1">
            {(["welcome", "notes"] as const).map((p) => (
              <button
                key={p}
                type="button"
                role="tab"
                aria-selected={panel === p}
                onClick={() => setPanel(p)}
                className={
                  "cursor-pointer rounded px-2 py-0.5 text-xs outline-none focus-visible:ring-2 focus-visible:ring-accent/60 " +
                  (panel === p ? "bg-accent/30 text-foreground" : "text-foreground/60 hover:bg-white/10")
                }
              >
                {p === "welcome" ? "Welcome" : "Patch notes"}
              </button>
            ))}
          </div>
          <div className="min-h-0 overflow-y-auto">
            {panel === "welcome" ? <Welcome markdown={WELCOME} /> : <ReleaseNotes notes={NOTES} />}
          </div>
        </div>

        <NewsCards source={NEWS} className="absolute bottom-8 left-8 w-[56%]" />

        <div className="absolute right-8 bottom-8 w-[32%] min-w-64">
          <LauncherUpdateNotice
            launcher={launcher}
            retryDisabled={games.some((g) => g.state === "checking" || g.state === "updating")}
            className="mb-2"
          />
          {configError && (
            <p role="alert" className="mb-2 text-xs text-destructive">
              {configError}
            </p>
          )}
          <ProgressBar game={game} />
          <PlayButton game={game} disabled={launcher.installing} className="mt-2" />
        </div>
      </main>

      {/* After an update, the installed release's notes once (the mock's newest outside Tauri). */}
      <WhatsNew gameId={GAMES[selected]!.id} version={game.version} onShowAll={() => setPanel("notes")} />

      {config && <SettingsModal open={settingsOpen} onOpenChange={setSettingsOpen} config={config} game={game} />}
    </div>
  );
}

function stateLabel(g: GameController): string {
  switch (g.state) {
    case "checking":
      return "checking";
    case "updating":
      return "updating";
    case "ready":
      return "ready";
    case "running":
      return "running";
    case "error":
      return "error";
    default:
      return "";
  }
}
