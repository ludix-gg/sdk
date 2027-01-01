export { checkConfig, checkTemplate, type CheckError } from "./check";
export {
  crossErrors,
  gameArgsErrors,
  isFilePath,
  launchVarsErrors,
  optionSettingsErrors,
  parseGameArg,
  registryKeyErrors,
  SETTINGS_MESSAGES,
  systemArgsErrors,
  targetErrors,
  type SystemStarts,
} from "./settings";
export { checkValues, MAX_LAUNCH_OPTIONS, previewImageProblem, type CheckValuesOptions, type LaunchVar, type LookGame, type TemplateOptions } from "./check-values";
export { codePointLength, compileLaunchPattern, MAX_REPEAT, patternDialectProblem } from "./pattern";

export {
  core,
  launchOptionsFor,
  gameDisplayName,
  onChannelRemoved,
  toLudixError,
  type AccessEndedPayload,
  type ChannelInfo,
  type ChannelInstallInfo,
  type ChannelLockedPayload,
  type ChannelNotice,
  type Choices,
  type GameAccess,
  type LaunchOption,
  type Prefs,
  type NewsDto,
  type NewsPostDto,
  type PublicConfig,
  type ReleaseNoteDto,
  type ReleaseNotesDto,
  type SelectChoice,
  type SettingsTarget,
  type ServerStatusDto,
  type DiscordWidgetDto,
  type GameState,
  type GameStatusDto,
  type TemplateRef,
  type UnlockedPayload,
  type UnlockFailedPayload,
  type WelcomeDto,
} from "./core";

export { useGame, type GameController, type GameUiState, type Progress } from "./hooks/useGame";
export {
  useLauncherUpdate,
  type LauncherUpdateController,
  type LauncherUpdateMode,
  type LauncherUpdateOptions,
} from "./hooks/useLauncherUpdate";
export { useContent, useNews, useWelcome, DEFAULT_REFRESH_MS, type ContentOptions, type ContentState } from "./hooks/useContent";
export { useReleaseNotes, type ReleaseNotesOptions, type ReleaseNotesState } from "./hooks/useReleaseNotes";
export { useCdn } from "./hooks/useCdn";
export { PrefsProvider, usePrefs, type PrefsController } from "./hooks/usePrefs";
export { useLauncherConfig, type LauncherConfig } from "./hooks/useLauncherConfig";
export { useChannelNotices, useChannels, type ChannelsController, type ChannelView } from "./hooks/useChannels";

export { TitleBar, type TitleBarProps } from "./components/TitleBar";
export { PlayButton, PLAY_LABEL_MIN_PX, type PlayButtonProps } from "./components/PlayButton";
export { LauncherUpdateNotice, type LauncherUpdateNoticeProps } from "./components/LauncherUpdateNotice";
export { LauncherUpdateDialog, type LauncherUpdateDialogProps } from "./components/LauncherUpdateDialog";
export { ProgressBar, type ProgressBarProps } from "./components/ProgressBar";
export { ProgressLine, type ProgressLineProps } from "./components/ProgressLine";
export { SettingsModal, type SettingsModalProps } from "./components/SettingsModal";
export { SettingsGame, type SettingsGameProps } from "./components/SettingsGame";
export { SettingsLauncher, type SettingsLauncherProps } from "./components/SettingsLauncher";
export { DEFAULT_SITE, poweredByUrl, SettingsAbout, type SettingsAboutProps } from "./components/SettingsAbout";
export { Links, linkIcon, linksOf, MAX_LINKS, openExternal, type Link, type LinksProps } from "./components/Links";
export { Logo, type LogoProps } from "./components/Logo";
export { applyFont, applyTitleFont, FONTS, fontCovers, fontStack, refreshLanguageFonts, SYSTEM_STACK, TITLE_FONTS, titleStyle, type FontInfo, type FontRole, type TitleFont } from "./fonts";
export {
  applyPalette,
  applyTheme,
  effectiveTheme,
  paletteColours,
  paletteVar,
  useTheme,
  type EffectiveTheme,
  type PaletteOption,
  type PaletteRole,
  type PaletteValue,
  type ThemeMode,
} from "./look";
export { BackgroundMedia, mediaKind, type BackgroundMediaProps } from "./components/BackgroundMedia";
export { Splash, splashMs, type SplashProps } from "./components/Splash";
export { publishedLabel, ServerStatus, type ServerStatusProps } from "./components/ServerStatus";
export { PlayerCount, playerCountLabel, type PlayerCountProps } from "./components/PlayerCount";
export { Widgets, widgetsIn, WIDGET_KINDS, type WidgetEntry, type WidgetKind, type WidgetsProps } from "./components/Widgets";
export { STATUS_REFRESH_MS, useGameStatus, type GameStatusOptions } from "./hooks/useGameStatus";
export { Countdown, mockCountdownTarget, parseTarget, remaining, type CountdownProps, type Remaining } from "./components/Countdown";
export { Discord, discordInvite, isDiscordServerId, useDiscordWidget, type DiscordProps } from "./components/Discord";
export { mockTrailer, Trailer, trailerSource, type TrailerProps, type TrailerSource } from "./components/Trailer";
export { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./components/ui/select";
export { NewsCards, NewsList, type NewsCardsProps, type NewsSource } from "./components/NewsCards";
export { NewsCarousel, type NewsCarouselProps } from "./components/NewsCarousel";
export { ChannelPicker, type ChannelPickerProps } from "./components/ChannelPicker";
export { ChannelAccessSection, type ChannelAccessSectionProps } from "./components/ChannelAccessSection";
export { KeptFiles } from "./components/KeptFiles";
export { LeaveGame, type LeaveGameProps } from "./components/LeaveGame";
export { UnlockedNotice, type UnlockedNoticeProps } from "./components/UnlockedNotice";
export { ChannelInstallNotice, channelLabel, type ChannelInstallNoticeProps } from "./components/ChannelInstallNotice";
export { AccessEndedNotice, type AccessEndedNoticeProps } from "./components/AccessEndedNotice";

export { Welcome, type WelcomeProps } from "./components/Welcome";
export { markWelcomeSeen, WelcomeNotice, WELCOME_SEEN_KEY, type WelcomeNoticeProps } from "./components/WelcomeNotice";
export { ReleaseNotes, formatReleaseDate, type ReleaseNotesProps } from "./components/ReleaseNotes";
export { ReleaseNotesDialog, type ReleaseNotesDialogProps } from "./components/ReleaseNotesDialog";
export { WhatsNew, type WhatsNewProps } from "./components/WhatsNew";
export { SafeMarkdown } from "./markdown";
export { isLocalPicture, underCdn } from "./cdn";

export { GRADIENTS, mockDiscord, mockGameStatus, mockNews, mockReleaseNotes, mockWelcome, type NewsItem } from "./news/mock";
export {
  LANGUAGES,
  applyDocumentLanguage,
  configureLanguages,
  flagsShown,
  getLanguage,
  languageInfo,
  languagesOf,
  languagesProblems,
  languagesSpec,
  LATIN_DIGITS,
  launcherTextProblems,
  launcherTextSpec,
  ltr,
  matchLanguage,
  MAX_TEXT_LENGTH,
  offeredLanguages,
  overrideProblem,
  placeholdersOf,
  RENAMED,
  resolveLanguage,
  setLanguage,
  setTextOverrides,
  t,
  useLanguage,
  type Language,
  type LanguageId,
  type LanguagesSpec,
  type LanguagesValue,
  type LauncherTextSpec,
  type MessageKey,
  type TextOverrides,
} from "./i18n";
export { flagUrl, registerFlags } from "./flags";
export { Flag } from "./components/Flag";
export { isLanguageId, previewLanguage, setPreviewLanguage, switchLanguage, systemLanguages, useLauncherLanguage } from "./hooks/useLauncherLanguage";
export { accentVars, applyAccent, DEFAULT_ACCENT, type AccentVars } from "./theme";
export {
  applyAccentGradient,
  gradientCss,
  gradientForeground,
  gradientProblems,
  isGradient,
  type Gradient,
  type GradientStop,
} from "./gradient";
export { BlockPage, type BlockGame, type BlockPageProps, type PageColors } from "./page/BlockPage";
export { placedBlocks, placedTypes } from "./page/style";
export {
  BLOCKS,
  blocksProblems,
  settingsOf,
  type Block,
  type BlockArea,
  type BlockArrangement,
  type BlockColor,
  type BlockLayout,
  type BlockNode,
  type BlocksContext,
  type BlockSize,
  type BlocksSpec,
  type BlocksValue,
  type BlockType,
  type FieldSpec,
} from "./blocks";

export {
  BROWSER_MOCK_MARKER,
  installBrowserMock,
  MOCK_SCENARIOS,
  mockNoticeFromUrl,
  mockScenarioFromUrl,
  uninstallBrowserMock,
  updateBrowserMock,
  type BrowserMockOptions,
  type BrowserMockUpdate,
  type MockContent,
  type MockNotice,
  type MockScenario,
} from "./mock/browser";
export {
  cleanGameContent,
  cleanNews,
  cleanNotes,
  cleanWelcome,
  editorGameIds,
  editorVideos,
  installPreviewEditor,
  previewEditorFromUrl,
  previewNoticeOpen,
  type EditorTemplate,
  type PreviewEditorOptions,
  type PreviewMapping,
} from "./mock/editor";
export {
  installPreviewEmbed,
  PREVIEW_WINDOWS,
  previewOverridesFromUrl,
  type PreviewEmbedOptions,
  type PreviewOverrides,
  type PreviewWindowSize,
} from "./mock/embed";
