export { checkConfig, checkTemplate, type CheckError } from "./check";
export { codePointLength, compileLaunchPattern, MAX_REPEAT, patternDialectProblem } from "./pattern";

export {
  core,
  toLudixError,
  type Choices,
  type LaunchOption,
  type Prefs,
  type NewsDto,
  type NewsPostDto,
  type PublicConfig,
  type ReleaseNoteDto,
  type ReleaseNotesDto,
  type SelectChoice,
  type ServerStatusDto,
  type TemplateRef,
  type WelcomeDto,
} from "./core";

export { useGame, type GameController, type GameUiState, type Progress } from "./hooks/useGame";
export { useLauncherUpdate, type LauncherUpdateController } from "./hooks/useLauncherUpdate";
export { useContent, useNews, useWelcome, DEFAULT_REFRESH_MS, type ContentOptions, type ContentState } from "./hooks/useContent";
export { useReleaseNotes, type ReleaseNotesOptions, type ReleaseNotesState } from "./hooks/useReleaseNotes";
export { useCdn } from "./hooks/useCdn";
export { PrefsProvider, usePrefs, type PrefsController } from "./hooks/usePrefs";

export { TitleBar, type TitleBarProps } from "./components/TitleBar";
export { PlayButton, type PlayButtonProps } from "./components/PlayButton";
export { LauncherUpdateNotice, type LauncherUpdateNoticeProps } from "./components/LauncherUpdateNotice";
export { ProgressBar, type ProgressBarProps } from "./components/ProgressBar";
export { SettingsModal, type SettingsModalProps } from "./components/SettingsModal";
export { SettingsGame, type SettingsGameProps } from "./components/SettingsGame";
export { SettingsLauncher, type Language, type SettingsLauncherProps } from "./components/SettingsLauncher";
export { SettingsAbout, type SettingsAboutProps } from "./components/SettingsAbout";
export { Links, linksOf, MAX_LINKS, openExternal, type Link, type LinksProps } from "./components/Links";
export { ServerStatus, type ServerStatusProps } from "./components/ServerStatus";
export { NewsCards, type NewsCardsProps } from "./components/NewsCards";

export { Welcome, type WelcomeProps } from "./components/Welcome";
export { ReleaseNotes, formatReleaseDate, type ReleaseNotesProps } from "./components/ReleaseNotes";
export { WhatsNew, type WhatsNewProps } from "./components/WhatsNew";
export { SafeMarkdown } from "./markdown";
export { underCdn } from "./cdn";

export { GRADIENTS, mockNews, mockReleaseNotes, mockWelcome, type NewsItem } from "./news/mock";
export { LANGUAGES, t, type MessageKey } from "./i18n";
export { accentVars, applyAccent, DEFAULT_ACCENT, type AccentVars } from "./theme";
