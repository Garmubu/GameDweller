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

/** Values of the findings that are a number of bytes. */
const SIZE_PARAMS = ['size', 'declared', 'median'];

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

/** Release date of a game: the full date, localized, or else the label of the store. */
export function releaseLabel(
  date: string | null | undefined,
  label: string | null | undefined,
  locale: Locale,
  fallback = '—',
): string {
  if (date && /^\d{4}-\d{2}-\d{2}$/.test(date)) return formatReleaseDate(date, locale);
  return label ?? fallback;
}

/** Values of a finding as the translated sentences show them: sizes readable, lists joined. */
export function messageParams(
  values: Record<string, unknown> | null | undefined,
  locale: Locale,
): Record<string, string | number> {
  const result: Record<string, string | number> = {};
  for (const [key, value] of Object.entries(values ?? {})) {
    if (typeof value === 'number') {
      result[key] = SIZE_PARAMS.includes(key) ? formatBytes(value, locale) : value;
    } else if (typeof value === 'string') {
      result[key] = value;
    } else if (Array.isArray(value)) {
      result[key] = value.join(', ');
    } else if (value === null) {
      result[key] = '—';
    }
  }
  return result;
}
