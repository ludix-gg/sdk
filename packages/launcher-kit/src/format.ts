import { LATIN_DIGITS, languageInfo, ltr, t } from "./i18n";

const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/** Decimal unit index (1 MB = 1,000,000 B) that fits `bytes`. */
function unitOf(bytes: number): number {
  let i = 0;
  while (bytes >= 1000 ** (i + 1) && i < UNITS.length - 1) i++;
  return i;
}

/** The number of `unit`s, in the current language's digits and decimal separator (`8.4`, `8,4`); no grouping. */
function scaled(bytes: number, unit: number): string {
  const v = bytes / 1000 ** unit;
  const digits = unit === 0 || v >= 100 ? 0 : 1;
  return new Intl.NumberFormat(languageInfo().locale, {
    ...LATIN_DIGITS,
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
    useGrouping: false,
  }).format(digits ? v : Math.round(v));
}

/** `412 / 660 MB`: both numbers in the total's unit. */
export function formatBytePair(done: number, total: number): { done: string; total: string } {
  const u = unitOf(total);
  return { done: ltr(scaled(Math.min(done, total), u)), total: ltr(`${scaled(total, u)} ${UNITS[u]}`) };
}

/** `8.4 MB/s`: one left-to-right run, unit and `/s` included. */
export function formatSpeed(bytesPerSec: number): string {
  const u = unitOf(bytesPerSec);
  return ltr(t("progress.speed", { speed: `${scaled(bytesPerSec, u)} ${UNITS[u]}` }));
}

/** `8.4 MB` (a speed: `formatSpeed`). */
export function formatBytes(bytes: number): string {
  const u = unitOf(bytes);
  return ltr(`${scaled(bytes, u)} ${UNITS[u]}`);
}

/** `30 s`, `4 min`, `1 h 5 min`. */
export function formatDuration(sec: number): string {
  const s = Math.max(0, Math.ceil(sec));
  if (s < 60) return t("time.seconds", { n: s });
  if (s < 3600) return t("time.minutes", { n: Math.ceil(s / 60) });
  return t("time.hours", { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) });
}

/** `1,204` (`1.204` in Portuguese), Latin digits. */
export function formatCount(n: number): string {
  return new Intl.NumberFormat(languageInfo().locale, LATIN_DIGITS).format(n);
}
