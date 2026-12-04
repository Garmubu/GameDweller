/**
 * View preferences (sort order, layout…) remembered in the browser storage. Storage can be
 * unavailable or cleared: every access falls back to the default value.
 */
const PREFIX = 'gamedweller.';

export function readPreference<T>(key: string, fallback: T): T {
  try {
    const raw = globalThis.localStorage?.getItem(PREFIX + key);
    if (raw === null || raw === undefined) return fallback;
    const value: unknown = JSON.parse(raw);
    if (
      typeof fallback === 'object' &&
      fallback !== null &&
      typeof value === 'object' &&
      value !== null
    ) {
      return { ...fallback, ...value } as T;
    }
    return typeof value === typeof fallback ? (value as T) : fallback;
  } catch {
    return fallback;
  }
}

export function writePreference(key: string, value: unknown): void {
  try {
    globalThis.localStorage?.setItem(PREFIX + key, JSON.stringify(value));
  } catch {
    // Storage full or disabled: the preference is simply not remembered.
  }
}
