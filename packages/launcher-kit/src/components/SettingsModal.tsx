import { useEffect, useState, type KeyboardEvent } from "react";
import type { PublicConfig } from "../core";
import type { GameController } from "../hooks/useGame";
import { PrefsProvider } from "../hooks/usePrefs";
import { languageInfo, ltr, t } from "../i18n";
import { SettingsAbout } from "./SettingsAbout";
import { SettingsGame } from "./SettingsGame";
import type { Language } from "../i18n";
import { SettingsLauncher } from "./SettingsLauncher";
import { cn } from "./ui/cn";
import { Dialog, DialogContent, DialogTitle } from "./ui/dialog";

export interface SettingsModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  config: PublicConfig;
  /** The game the Game section acts on (install folder, repair, launch options). */
  game: GameController;
  /** Languages offered under Launcher (default: the kit's). */
  languages?: readonly Pick<Language, "id" | "label">[];
  defaultLanguage?: string;
}

const SECTIONS = ["game", "launcher", "about"] as const;
type Section = (typeof SECTIONS)[number];

/**
 * Settings, centred over a dimmed, blurred backdrop: sections on the left (Game, Launcher,
 * About), content on the right, ✕ top right. Esc and a click outside close it too.
 */
export function SettingsModal({ open, onOpenChange, config, game, languages, defaultLanguage }: SettingsModalProps) {
  const [section, setSection] = useState<Section>("game");
  useEffect(() => {
    if (open) setSection("game");
  }, [open]);

  const onTabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    // Left and right swap in a right-to-left language: "forward" is toward the end edge.
    const forward = languageInfo().dir === "rtl" ? "ArrowLeft" : "ArrowRight";
    const back = forward === "ArrowLeft" ? "ArrowRight" : "ArrowLeft";
    const step = e.key === "ArrowDown" || e.key === forward ? 1 : e.key === "ArrowUp" || e.key === back ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const next = SECTIONS[(SECTIONS.indexOf(section) + step + SECTIONS.length) % SECTIONS.length]!;
    setSection(next);
    document.getElementById(`settings-tab-${next}`)?.focus();
  };

  const versions = game.version
    ? t("settings.versionsGame", { launcher: ltr(config.launcherVersion), game: ltr(game.version) })
    : t("settings.versions", { launcher: ltr(config.launcherVersion) });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        closeLabel={t("settings.close")}
        aria-describedby={undefined}
        className="flex h-[min(78vh,560px)] w-[min(76vw,820px)]"
      >
        <nav className="flex w-[28%] min-w-40 flex-col gap-0.5 bg-background/25 px-2.5 py-4">
          <DialogTitle className="mb-3 ms-1 text-base font-bold">{t("settings.title")}</DialogTitle>
          <div role="tablist" aria-orientation="vertical" onKeyDown={onTabKey} className="flex flex-col gap-0.5">
            {SECTIONS.map((s) => (
              <button
                key={s}
                id={`settings-tab-${s}`}
                type="button"
                role="tab"
                aria-selected={section === s}
                aria-controls="settings-panel"
                tabIndex={section === s ? 0 : -1}
                onClick={() => setSection(s)}
                className={cn(
                  "cursor-pointer rounded-md px-2.5 py-1.5 text-start text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent/60",
                  section === s ? "bg-accent/28 text-foreground" : "text-foreground/70 hover:bg-foreground/6 hover:text-foreground",
                )}
              >
                {t(`settings.${s}`)}
              </button>
            ))}
          </div>
          <span className="mt-auto px-1 text-[11px] text-muted-foreground">{versions}</span>
        </nav>
        <section
          id="settings-panel"
          role="tabpanel"
          aria-labelledby={`settings-tab-${section}`}
          className="min-w-0 flex-1 overflow-y-auto px-6 py-4"
        >
          <h2 className="mb-1 pe-8 text-base font-bold">{t(`settings.${section}`)}</h2>
          <PrefsProvider>
            {section === "game" && <SettingsGame config={config} game={game} />}
            {section === "launcher" && <SettingsLauncher languages={languages} defaultLanguage={defaultLanguage} />}
            {section === "about" && <SettingsAbout config={config} game={game} />}
          </PrefsProvider>
        </section>
      </DialogContent>
    </Dialog>
  );
}
