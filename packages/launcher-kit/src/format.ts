import { t } from "./i18n";

const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/** Decimal unit index (1 MB = 1,000,000 B) that fits `bytes`. */
function unitOf(bytes: number): number {
  let i = 0;
  while (bytes >= 1000 ** (i + 1) && i < UNITS.length - 1) i++;
  return i;
}

function scaled(bytes: number, unit: number): string {
  const v = bytes / 1000 ** unit;
  return unit === 0 || v >= 100 ? String(Math.round(v)) : v.toFixed(1);
}

/** `412 / 660 MB`: both numbers in the total's unit. */
export function formatBytePair(done: number, total: number): { done: string; total: string } {
  const u = unitOf(total);
  return { done: scaled(Math.min(done, total), u), total: `${scaled(total, u)} ${UNITS[u]}` };
}

/** `8.4 MB` (append `/s` for a speed). */
export function formatBytes(bytes: number): string {
  const u = unitOf(bytes);
  return `${scaled(bytes, u)} ${UNITS[u]}`;
}

/** `30 s`, `4 min`, `1 h 5 min`. */
export function formatDuration(sec: number): string {
  const s = Math.max(0, Math.ceil(sec));
  if (s < 60) return t("time.seconds", { n: s });
  if (s < 3600) return t("time.minutes", { n: Math.ceil(s / 60) });
  return t("time.hours", { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) });
}

/** `1,204` (the kit is English-only in v1). */
export function formatCount(n: number): string {
  return new Intl.NumberFormat("en-US").format(n);
}
