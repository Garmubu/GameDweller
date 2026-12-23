import { describe, expect, it } from 'vitest';

import {
  formatAge,
  formatBytes,
  formatDuration,
  formatPlaytime,
  formatReleaseDate,
  formatSpeed,
  messageParams,
  releaseLabel,
} from './format';

// Intl inserts narrow no-break spaces in French numbers.
const normalize = (value: string) => value.replace(/[\u00a0\u202f]/g, ' ');

describe('formatBytes', () => {
  it('handles invalid values', () => {
    expect(formatBytes(null)).toBe('—');
    expect(formatBytes(-1)).toBe('—');
  });

  it('uses localized units', () => {
    expect(normalize(formatBytes(512, 'fr'))).toBe('512 o');
    expect(normalize(formatBytes(1536, 'fr'))).toBe('1,5 Ko');
    expect(normalize(formatBytes(1536, 'en'))).toBe('1.5 KB');
    expect(normalize(formatBytes(50 * 1024 ** 3, 'fr'))).toBe('50,0 Go');
    expect(normalize(formatBytes(150 * 1024 ** 3, 'fr'))).toBe('150 Go');
  });
});

describe('formatSpeed', () => {
  it('shows a dash when idle', () => {
    expect(formatSpeed(0)).toBe('—');
  });

  it('appends per second', () => {
    expect(normalize(formatSpeed(2 * 1024 * 1024, 'fr'))).toBe('2,0 Mo/s');
  });
});

describe('formatDuration', () => {
  it('formats seconds, minutes and hours', () => {
    expect(formatDuration(45)).toBe('45 s');
    expect(formatDuration(200)).toBe('3 min 20 s');
    expect(formatDuration(180)).toBe('3 min');
    expect(formatDuration(3900)).toBe('1 h 05 min');
    expect(formatDuration(undefined)).toBe('—');
  });
});

describe('formatPlaytime', () => {
  it('formats minutes and hours', () => {
    expect(formatPlaytime(59)).toBe('0 min');
    expect(formatPlaytime(25 * 60)).toBe('25 min');
    expect(formatPlaytime(12 * 3600 + 30 * 60)).toBe('12 h 30 min');
  });
});

describe('formatAge', () => {
  const now = Date.UTC(2026, 0, 10);
  it('formats hours, days and years', () => {
    expect(formatAge(now - 5 * 3_600_000, now)).toBe('5 h');
    expect(formatAge(now - 3 * 86_400_000, now)).toBe('3 j');
    expect(formatAge(now - 800 * 86_400_000, now)).toBe('2 a');
  });
});

describe('formatReleaseDate', () => {
  it('formats ISO dates and keeps other labels', () => {
    expect(formatReleaseDate('2020-03-12', 'en')).toBe('March 12, 2020');
    expect(formatReleaseDate('Bientôt')).toBe('Bientôt');
    expect(formatReleaseDate(null)).toBe('—');
  });
});

describe('releaseLabel', () => {
  it('localizes a full date and keeps the label of the store otherwise', () => {
    expect(releaseLabel('2011-04-19', null, 'en')).toBe(formatReleaseDate('2011-04-19', 'en'));
    expect(releaseLabel('2027', 'Q1 2027', 'en')).toBe('Q1 2027');
    expect(releaseLabel(null, null, 'en')).toBe('—');
    expect(releaseLabel(null, undefined, 'en', 'Unknown')).toBe('Unknown');
  });
});

describe('messageParams', () => {
  it('makes sizes readable and joins lists', () => {
    const params = messageParams(
      { size: 1536, median: 1536, count: 2048, names: ['a', 'b'], missing: null, nested: {} },
      'en',
    );
    expect(normalize(String(params.size))).toBe('1.5 KB');
    expect(normalize(String(params.median))).toBe('1.5 KB');
    expect(params).toMatchObject({ count: 2048, names: 'a, b', missing: '—' });
    expect(params).not.toHaveProperty('nested');
    expect(messageParams(undefined, 'en')).toEqual({});
  });
});
