import { describe, expect, it } from 'vitest';

import type { Release } from '$lib/api';

import {
  compareVersions,
  isLowRelevance,
  isPartialRelease,
  isProtected,
  isUnrelated,
  mayBeDlc,
  releaseVersion,
  riskLevel,
  sortReleases,
  versionLabel,
} from './releases';

function release(overrides: Partial<Release>): Release {
  return {
    id: 1,
    gameId: 1,
    indexerId: 1,
    indexerName: 'Indexer',
    guid: 'g',
    title: 'Game',
    size: null,
    seeders: null,
    leechers: null,
    infoHash: null,
    hasDownload: true,
    publishedAt: null,
    version: null,
    languages: [],
    releaseType: 'full',
    releaseGroup: null,
    parsed: null,
    riskFlags: [],
    relevance: 1,
    protection: null,
    createdAt: 0,
    ...overrides,
  };
}

describe('compareVersions', () => {
  it('compares numerically', () => {
    expect(compareVersions('1.10.0', '1.9.2')).toBeGreaterThan(0);
    expect(compareVersions('1.2', '1.2.0')).toBe(0);
    expect(compareVersions('2.0', '10.0')).toBeLessThan(0);
    expect(compareVersions('1.0a', '1.0b')).toBeLessThan(0);
  });
});

const parsed = {
  title: 'Game',
  version: null,
  build: null,
  languages: [],
  releaseType: 'update_only' as const,
  group: null,
  dlcIncluded: false,
};

describe('releaseVersion', () => {
  it('tells where an update starts from, or its number', () => {
    expect(releaseVersion(release({ version: '1.3', parsed: { ...parsed, fromVersion: '1.2' } }))).toBe('1.2 → 1.3');
    expect(releaseVersion(release({ parsed: { ...parsed, updateNumber: 3 } }))).toBe('#3');
    expect(releaseVersion(release({ version: '1.3', parsed }))).toBe('1.3');
    expect(releaseVersion(release({}))).toBeNull();
  });
});

describe('versionLabel', () => {
  it('prefers the version, then the build', () => {
    expect(versionLabel({ version: '1.2', build: '3' })).toBe('1.2');
    expect(versionLabel({ version: null, build: '3' })).toBe('Build 3');
    expect(versionLabel({ version: null, build: null })).toBeNull();
  });
});

describe('sortReleases', () => {
  const a = release({ id: 1, title: 'B', seeders: 5, size: 10, publishedAt: 1000, version: '1.2' });
  const b = release({ id: 2, title: 'a', seeders: 50, size: null, publishedAt: 3000, version: '1.10' });
  const c = release({ id: 3, title: 'C', seeders: null, size: 5, publishedAt: 2000, version: null });

  const ids = (releases: Release[]) => releases.map((r) => r.id);

  it('sorts by seeders with missing values last', () => {
    expect(ids(sortReleases([a, b, c], 'seeders', true))).toEqual([2, 1, 3]);
    expect(ids(sortReleases([a, b, c], 'seeders', false))).toEqual([1, 2, 3]);
  });

  it('sorts by title case-insensitively', () => {
    expect(ids(sortReleases([a, b, c], 'title', false))).toEqual([2, 1, 3]);
  });

  it('sorts by age (ascending = most recent first)', () => {
    expect(ids(sortReleases([a, b, c], 'age', false))).toEqual([2, 3, 1]);
  });

  it('sorts by size and version', () => {
    expect(ids(sortReleases([a, b, c], 'size', false))).toEqual([3, 1, 2]);
    expect(ids(sortReleases([a, b, c], 'version', true))).toEqual([2, 1, 3]);
  });

  it('does not mutate the input', () => {
    const input = [a, b, c];
    sortReleases(input, 'title', false);
    expect(ids(input)).toEqual([1, 2, 3]);
  });
});

describe('risk and relevance', () => {
  it('computes the highest severity', () => {
    expect(riskLevel(release({}))).toBe(0);
    expect(
      riskLevel(
        release({
          riskFlags: [
            { code: 'a', severity: 'medium', params: null },
            { code: 'b', severity: 'high', params: null },
          ],
        }),
      ),
    ).toBe(3);
  });

  it('flags unrelated results', () => {
    expect(isLowRelevance(release({ relevance: 0.3 }))).toBe(true);
    expect(isLowRelevance(release({ relevance: 0.9 }))).toBe(false);
    expect(isLowRelevance(release({ relevance: null }))).toBe(false);
  });
});

describe('protected releases', () => {
  it('come after the others at equal value', () => {
    const locked = release({ id: 1, relevance: 1, seeders: 10, protection: 'confirmed' });
    const open = release({ id: 2, relevance: 1, seeders: 10 });
    const releases = [locked, open, release({ id: 3, relevance: 0.9, seeders: 50 })];
    expect(sortReleases(releases, 'relevance', true).map((r) => r.id)).toEqual([2, 1, 3]);
    expect(sortReleases(releases, 'seeders', true).map((r) => r.id)).toEqual([3, 2, 1]);
    expect(isProtected(locked)).toBe(true);
    expect(isProtected(open)).toBe(false);
  });
});

describe('isPartialRelease', () => {
  it('spots an update or a DLC without the game', () => {
    expect(isPartialRelease(release({ releaseType: 'update_only' }))).toBe(true);
    expect(isPartialRelease(release({ releaseType: 'dlc_only' }))).toBe(true);
    expect(isPartialRelease(release({}))).toBe(false);
  });
});

describe('releases of a DLC', () => {
  const named = (content: 'only' | 'with_game' | 'unsure') =>
    release({ relevance: 0.9, parsed: { ...parsed, dlc: { appid: 5, title: 'Game: More', content } } });

  it('are the results of the search of the DLC, and also belong to the game', () => {
    expect(isUnrelated(named('only'), 5)).toBe(false);
    expect(isUnrelated(named('only'), 6)).toBe(true);
    expect(isUnrelated(named('only'), null)).toBe(false);
    expect(isUnrelated(release({ relevance: 1 }), 5)).toBe(true);
    expect(isUnrelated(release({ relevance: 0.3 }), null)).toBe(true);
  });

  it('are doubtful when nothing says whether the game is there', () => {
    expect(mayBeDlc(named('unsure'))).toBe(true);
    expect(mayBeDlc(named('with_game'))).toBe(false);
    expect(mayBeDlc(release({}))).toBe(false);
  });
});
