import type { PublicConfig } from "../core";
import type { GameController } from "../hooks/useGame";
import { t } from "../i18n";
import { Links, linksOf, openExternal } from "./Links";
import { SettingsRow } from "./SettingsRow";

export interface SettingsAboutProps {
  config: PublicConfig;
  game?: GameController;
}

/** Where "Powered by Ludix" goes when the core reports no site (an older core). */
export const DEFAULT_SITE = "https://ludix.gg";

/** The core's `site` when it is an http(s) URL, else https://ludix.gg. */
export function poweredByUrl(config: Pick<PublicConfig, "site">): string {
  return config.site && /^https?:\/\/[^\s]+$/i.test(config.site) ? config.site : DEFAULT_SITE;
}

/** Settings → About: versions, the server's links and the "Powered by Ludix" credit. */
export function SettingsAbout({ config, game }: SettingsAboutProps) {
  const links = linksOf(config.values);
  return (
    <div>
      <SettingsRow label={t("about.launcherVersion")}>
        <span className="text-sm text-muted-foreground">{config.launcherVersion}</span>
      </SettingsRow>
      {game?.version && (
        <SettingsRow label={t("about.gameVersion")}>
          <span className="text-sm text-muted-foreground">{game.version}</span>
        </SettingsRow>
      )}
      {links.length > 0 && (
        <div className="border-b border-foreground/8 py-3">
          <div className="mb-2 text-sm">{t("about.links")}</div>
          <Links links={links} />
        </div>
      )}
      <p className="pt-4 text-xs text-muted-foreground">
        <a href={poweredByUrl(config)} target="_blank" rel="noreferrer noopener" onClick={openExternal} className="hover:text-foreground">
          {t("about.poweredBy")}
        </a>
      </p>
    </div>
  );
}
