import type { Release, Severity } from '$lib/api';

export type ReleaseSortKey =
  | 'title'
  | 'indexer'
  | 'size'
  | 'seeders'
  | 'age'
  | 'version'
  | 'relevance'
  | 'risk';

/** Below this relevance a result is considered unrelated to the game (same as the backend). */
const LOW_RELEVANCE = 0.6;

const SEVERITY_RANK: Record<Severity, number> = { info: 1, medium: 2, high: 3, critical: 4 };

/** Highest severity among the risk indicators of a release (0 when none). */
export function riskLevel(release: Release): number {
  return release.riskFlags.reduce((max, flag) => Math.max(max, SEVERITY_RANK[flag.severity] ?? 0), 0);
}

/** Compares dotted versions numerically (`1.10.0` > `1.9.2`). */
export function compareVersions(a: string, b: string): number {
  const left = a.split(/[.\-_]/);
  const right = b.split(/[.\-_]/);
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const x = left[i] ?? '0';
    const y = right[i] ?? '0';
    const nx = Number(x);
    const ny = Number(y);
    const diff =
      Number.isFinite(nx) && Number.isFinite(ny) ? nx - ny : x.localeCompare(y, undefined, { numeric: true });
    if (diff !== 0) return diff;
  }
  return 0;
}

function compareNullable<T>(a: T | null, b: T | null, compare: (x: T, y: T) => number): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  return compare(a, b);
}

/**
 * Sorts releases. Missing values always come last, whatever the direction. Age sorts by
 * publication date (ascending = most recent first). At equal value, a password-protected
 * release comes after the others.
 */
export function sortReleases(releases: Release[], key: ReleaseSortKey, descending: boolean): Release[] {
  const sorted = [...releases];
  sorted.sort((a, b) => compareBy(a, b, key, descending) || Number(isProtected(a)) - Number(isProtected(b)));
  return sorted;
}

/** Whether a release is known or announced as a password-protected archive. */
export function isProtected(release: Release): boolean {
  return release.protection !== null && release.protection !== undefined;
}

function compareBy(a: Release, b: Release, key: ReleaseSortKey, descending: boolean): number {
  const direction = descending ? -1 : 1;
  switch (key) {
    case 'title':
      return direction * a.title.localeCompare(b.title, undefined, { sensitivity: 'base' });
    case 'indexer':
      return direction * (a.indexerName ?? '').localeCompare(b.indexerName ?? '');
    case 'size':
      return compareNullable(a.size, b.size, (x, y) => direction * (x - y));
    case 'seeders':
      return compareNullable(a.seeders, b.seeders, (x, y) => direction * (x - y));
    case 'age':
      return compareNullable(a.publishedAt, b.publishedAt, (x, y) => direction * (y - x));
    case 'version':
      return compareNullable(a.version, b.version, (x, y) => direction * compareVersions(x, y));
    case 'relevance':
      return compareNullable(a.relevance, b.relevance, (x, y) => direction * (x - y));
    case 'risk':
      return direction * (riskLevel(a) - riskLevel(b));
  }
}

/** Whether a release is likely unrelated to the searched game. */
export function isLowRelevance(release: Release): boolean {
  return release.relevance !== null && release.relevance < LOW_RELEVANCE;
}

/** `1.2.3` or `Build 12345`, null when neither is known. */
export function versionLabel(of: { version: string | null; build: string | null }): string | null {
  return of.version ?? (of.build ? `Build ${of.build}` : null);
}

/** Version shown for a release: `1.2 → 1.3` for an update that says where it starts from. */
export function releaseVersion(release: Release): string | null {
  const from = release.parsed?.fromVersion;
  if (from && release.version) return `${from} → ${release.version}`;
  const number = release.parsed?.updateNumber;
  return release.version ?? (number ? `#${number}` : null);
}

/** Whether a release may hold a DLC without the game: its name does not tell. */
export function mayBeDlc(release: Release): boolean {
  return release.parsed?.dlc?.content === 'unsure';
}

/** Whether a result is something else than what was searched: the game, or one of its DLC. */
export function isUnrelated(release: Release, dlcAppid: number | null): boolean {
  return dlcAppid === null ? isLowRelevance(release) : release.parsed?.dlc?.appid !== dlcAppid;
}

/** An update or a DLC without the game. */
export function isPartialRelease(release: Release): boolean {
  return release.releaseType === 'update_only' || release.releaseType === 'dlc_only';
}
