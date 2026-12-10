import type { MessageKey } from "./en";

/**
 * Hebrew strings (right to left). Machine-written; awaiting native-speaker review (see the docs' Languages page).
 * Values in `{…}` are isolated left to right by the callers (versions, sizes), so the sentences read naturally.
 */
export const he: Record<MessageKey, string> = {
  "play.idle": "עדכון",
  "play.checking": "בודק…",
  "play.updating": "מעדכן…",
  "play.ready": "שחק",
  "play.running": "במשחק",
  "play.error": "נסה שוב",
  "play.launching": "מפעיל…",
  "play.start": "התחל",

  "progress.checking": "מחפש עדכונים…",
  "progress.ready": "מעודכן",
  "progress.downloading": "מעדכן · {done} / {total}",
  "progress.deleting": "מנקה קבצים ישנים…",
  "progress.speed": "{speed}/s",
  "progress.eta": "נותרו {eta}",
  "progress.label": "התקדמות העדכון",

  "time.seconds": "{n} שנ׳",
  "time.minutes": "{n} דק׳",
  "time.hours": "{h} שע׳ {m} דק׳",

  "error.title": "העדכון נכשל",
  "error.kind.NotConfigured": "הלאנצ'ר לא הוגדר עבור המשחק הזה.",
  "error.kind.GameRunning": "יש לסגור קודם את המשחק.",
  "error.kind.Busy": "פעולה אחרת מתבצעת. נסה שוב בעוד רגע.",
  "error.kind.Cancelled": "בוטל.",
  "error.kind.Network": "אין חיבור לשרת העדכונים.",
  "error.kind.BadSignature": "העדכון לא עבר בדיקת אבטחה.",
  "error.kind.FileLocked": "קובץ של המשחק נמצא בשימוש של תוכנה אחרת.",
  "error.kind.DiskFull": "אין מספיק מקום בדיסק.",
  "error.kind.Io": "לא ניתן לקרוא או לכתוב את קבצי המשחק.",
  "error.kind.Invalid": "משהו השתבש.",
  "error.kind.AccessEnded": "הגישה שלך לערוץ הזה הסתיימה.",
  "error.prefsNotLoaded": "ההגדרות עדיין לא נטענו.",
  "error.outdatedList": "שרת העדכונים שלח רשימת גרסאות ישנה; נסה שוב מאוחר יותר.",

  "nav.previous": "הקודם",
  "nav.next": "הבא",
  "games.title": "משחקים",
  "games.update": "עדכון",
  "common.done": "סיום",

  "selfUpdate.installing": "מעדכן את הלאנצ'ר לגרסה {version}…",
  "selfUpdate.failed": "עדכון הלאנצ'ר נכשל",
  "selfUpdate.retry": "נסה שוב",

  "window.settings": "הגדרות",
  "window.minimize": "מזעור",
  "window.maximize": "הגדלה",
  "window.close": "סגירה",

  "status.online": "השרת מחובר",
  "status.onlinePlayers": "השרת מחובר · {players} שחקנים",
  "status.onlinePlayer": "השרת מחובר · שחקן אחד",
  "status.offline": "השרת לא מחובר",

  "settings.title": "הגדרות",
  "settings.close": "סגירה",
  "settings.game": "משחק",
  "settings.launcher": "לאנצ'ר",
  "settings.about": "אודות",
  "settings.versions": "לאנצ'ר {launcher}",
  "settings.versionsGame": "לאנצ'ר {launcher} · משחק {game}",

  "game.installDir": "תיקיית התקנה",
  "game.installDirUnknown": "תיקיית ברירת המחדל",
  "game.change": "שינוי",
  "game.chooseFolder": "בחירת תיקיית ההתקנה",
  "game.repair": "בדיקה ותיקון של קבצים",
  "game.repairHelp": "בודק מחדש כל קובץ ומתקן קבצים פגומים",
  "game.verify": "בדיקה",
  "game.optionHelp": "אפשרות הפעלה שנקבעה על ידי בעל השרת",
  "game.invalidValue": "ערך לא תקין",
  "game.tooLong": "עד {max} תווים",

  "launcher.closeOnPlay": "סגירת הלאנצ'ר בלחיצה על שחק",
  "launcher.closeOnPlayHelp": "סוגר את החלון הזה אחרי שהמשחק עלה",
  "launcher.language": "שפה",
  "launcher.languageHelp": "שפת הלאנצ'ר",
  "launcher.systemDefault": "ברירת המחדל של המערכת ({language})",
  "launcher.autostart": "הפעלה עם Windows",
  "launcher.autostartHelp": "פותח את הלאנצ'ר כשנכנסים ל-Windows",

  "about.launcherVersion": "גרסת הלאנצ'ר",
  "about.gameVersion": "גרסת המשחק",
  "about.links": "קישורים",
  "about.poweredBy": "מופעל על ידי Ludix",

  "news.title": "חדשות",
  "welcome.title": "ברוכים הבאים",

  "releaseNotes.title": "הערות גרסה",
  "releaseNotes.version": "גרסה {version}",
  "releaseNotes.whatsNew": "מה חדש בגרסה {version}",
  "releaseNotes.gotIt": "הבנתי",
  "releaseNotes.showAll": "כל הערות הגרסה",
  "releaseNotes.close": "סגירה",
  "releaseNotes.none": "אין עדיין הערות גרסה.",
  "releaseNotes.patch": "עדכון {version}",
  "releaseNotes.new": "חדש",

  "prefs.loadFailed": "לא ניתן לטעון את ההגדרות שלך: {message}",
};
