/** English strings. Every UI string of the kit lives here; `{name}` is filled by `t`. */
export const en = {
  "play.idle": "UPDATE",
  "play.checking": "CHECKING…",
  "play.updating": "UPDATING…",
  "play.ready": "PLAY",
  "play.running": "RUNNING",
  "play.error": "RETRY",
  "play.launching": "STARTING…",
  "play.start": "START",

  "progress.checking": "Checking for updates…",
  "progress.ready": "Up to date",
  "progress.downloading": "Updating · {done} / {total}",
  "progress.deleting": "Cleaning up old files…",
  "progress.speed": "{speed}/s",
  "progress.eta": "{eta} left",
  "progress.label": "Update progress",

  "time.seconds": "{n} s",
  "time.minutes": "{n} min",
  "time.hours": "{h} h {m} min",

  "error.title": "Update failed",

  "selfUpdate.installing": "Updating the launcher to {version}…",
  "selfUpdate.failed": "Launcher update failed",
  "selfUpdate.retry": "Retry",

  "window.settings": "Settings",
  "window.minimize": "Minimise",
  "window.maximize": "Maximise",
  "window.close": "Close",

  "status.online": "Server online",
  "status.onlinePlayers": "Server online · {players} players",
  "status.onlinePlayer": "Server online · 1 player",
  "status.offline": "Server offline",

  "settings.title": "Settings",
  "settings.close": "Close",
  "settings.game": "Game",
  "settings.launcher": "Launcher",
  "settings.about": "About",
  "settings.versions": "Launcher {launcher}",
  "settings.versionsGame": "Launcher {launcher} · Game {game}",

  "game.installDir": "Install folder",
  "game.installDirUnknown": "Default folder",
  "game.change": "Change",
  "game.chooseFolder": "Choose the install folder",
  "game.repair": "Check & repair files",
  "game.repairHelp": "Re-checks every file and fixes broken ones",
  "game.verify": "Verify",
  "game.optionHelp": "Launch option set by the server owner",
  "game.invalidValue": "Not a valid value",
  "game.tooLong": "At most {max} characters",

  "launcher.closeOnPlay": "Close the launcher on Play",
  "launcher.closeOnPlayHelp": "Closes this window once the game has started",
  "launcher.language": "Language",
  "launcher.languageHelp": "The launcher's language",
  "launcher.systemDefault": "System default ({language})",
  "launcher.autostart": "Start with Windows",
  "launcher.autostartHelp": "Opens the launcher when you sign in to Windows",

  "about.launcherVersion": "Launcher version",
  "about.gameVersion": "Game version",
  "about.links": "Links",
  "about.poweredBy": "Powered by Ludix",

  "news.title": "News",
  "welcome.title": "Welcome",

  "releaseNotes.title": "Release notes",
  "releaseNotes.version": "Version {version}",
  "releaseNotes.whatsNew": "What's new in {version}",
  "releaseNotes.gotIt": "Got it",
  "releaseNotes.showAll": "All release notes",
  "releaseNotes.close": "Close",
  "releaseNotes.none": "No release notes yet.",
  "releaseNotes.patch": "Patch {version}",
  "releaseNotes.new": "New",

  "prefs.loadFailed": "Couldn't load your settings: {message}",
} as const;

export type MessageKey = keyof typeof en;
