/** Formatting helpers shared by the views. */

/** Interface languages (the five languages of cinearr). */
export type Locale = 'fr' | 'en' | 'es' | 'it' | 'de';

const BYTE_UNITS: Record<Locale, readonly string[]> = {
  fr: ['o', 'Ko', 'Mo', 'Go', 'To'],
  en: ['B', 'KB', 'MB', 'GB', 'TB'],
  es: ['B', 'KB', 'MB', 'GB', 'TB'],
  it: ['B', 'KB', 'MB', 'GB', 'TB'],
  de: ['B', 'KB', 'MB', 'GB', 'TB'],
};

/** Human readable size (base 1024), e.g. `12,4 Go`. */
export function formatBytes(bytes: number | null | undefined, locale: Locale = 'en'): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes < 0) {
    return '—';
  }
  const units = BYTE_UNITS[locale] ?? BYTE_UNITS.en;
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  const number = new Intl.NumberFormat(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(value);
  return `${number} ${units[unit]}`;
}

/** Transfer rate, e.g. `3,2 Mo/s`. */
export function formatSpeed(bytesPerSecond: number | null | undefined, locale: Locale = 'en'): string {
  if (!bytesPerSecond || bytesPerSecond <= 0) {
    return '—';
  }
  return `${formatBytes(bytesPerSecond, locale)}/s`;
}

/** Duration in seconds, e.g. `1 h 05 min`, `3 min 20 s`, `45 s`. */
export function formatDuration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds < 0) {
    return '—';
  }
  const total = Math.round(seconds);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (hours > 0) {
    return `${hours} h ${String(minutes).padStart(2, '0')} min`;
  }
  if (minutes > 0) {
    return secs > 0 ? `${minutes} min ${String(secs).padStart(2, '0')} s` : `${minutes} min`;
  }
  return `${secs} s`;
}

/** Play time, e.g. `12 h 30 min` or `25 min`. */
export function formatPlaytime(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  if (hours > 0) {
    return `${hours} h ${String(minutes % 60).padStart(2, '0')} min`;
  }
  return `${minutes} min`;
}

/** Relative time from `now`, e.g. `il y a 3 heures`. */
export function formatRelative(
  timestampMs: number | null | undefined,
  locale: Locale = 'en',
  now: number = Date.now(),
): string {
  if (timestampMs === null || timestampMs === undefined) {
    return '—';
  }
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' });
  const diffSeconds = Math.round((timestampMs - now) / 1000);
  const abs = Math.abs(diffSeconds);
  if (abs < 60) return formatter.format(diffSeconds, 'second');
  if (abs < 3600) return formatter.format(Math.round(diffSeconds / 60), 'minute');
  if (abs < 86_400) return formatter.format(Math.round(diffSeconds / 3600), 'hour');
  if (abs < 30 * 86_400) return formatter.format(Math.round(diffSeconds / 86_400), 'day');
  if (abs < 365 * 86_400) return formatter.format(Math.round(diffSeconds / (30 * 86_400)), 'month');
  return formatter.format(Math.round(diffSeconds / (365 * 86_400)), 'year');
}

/** Age of something published at `timestampMs`, e.g. `3 j` or `5 h`. */
export function formatAge(timestampMs: number | null | undefined, now: number = Date.now()): string {
  if (timestampMs === null || timestampMs === undefined) {
    return '—';
  }
  const hours = Math.max(0, Math.floor((now - timestampMs) / 3_600_000));
  if (hours < 24) return `${hours} h`;
  const days = Math.floor(hours / 24);
  if (days < 365) return `${days} j`;
  return `${Math.floor(days / 365)} a`;
}

/** Date and time, e.g. `4 déc. 2026, 23:10`. */
export function formatDateTime(timestampMs: number, locale: Locale = 'en'): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(
    new Date(timestampMs),
  );
}

/** ISO date (YYYY-MM-DD) to a long localized date; other strings are returned unchanged. */
export function formatReleaseDate(value: string | null | undefined, locale: Locale = 'en'): string {
  if (!value) return '—';
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return value;
  const date = new Date(Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3])));
  return new Intl.DateTimeFormat(locale, { dateStyle: 'long', timeZone: 'UTC' }).format(date);
}
