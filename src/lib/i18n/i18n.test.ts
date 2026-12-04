import { describe, expect, it } from 'vitest';

import { interpolate, leafKeys, lookup } from './core';
import en from './en.json';
import fr from './fr.json';

describe('lookup', () => {
  it('resolves nested keys', () => {
    expect(lookup({ a: { b: 'x' } }, 'a.b')).toBe('x');
  });

  it('returns undefined for missing keys or branches', () => {
    expect(lookup({ a: { b: 'x' } }, 'a.c')).toBeUndefined();
    expect(lookup({ a: { b: 'x' } }, 'a')).toBeUndefined();
    expect(lookup({ a: 'x' }, 'a.b')).toBeUndefined();
  });
});

describe('interpolate', () => {
  it('replaces named parameters', () => {
    expect(interpolate('Version {version}', { version: '1.2.3' })).toBe('Version 1.2.3');
  });

  it('keeps unknown placeholders', () => {
    expect(interpolate('Hello {name}')).toBe('Hello {name}');
  });

  it('selects plural forms', () => {
    const template = '{count, plural, =0 {aucun jeu} one {# jeu} other {# jeux}}';
    expect(interpolate(template, { count: 0 })).toBe('aucun jeu');
    expect(interpolate(template, { count: 1 })).toBe('1 jeu');
    expect(interpolate(template, { count: 5 })).toBe('5 jeux');
    expect(interpolate('{n, plural, one {# game} other {# games}}', { n: 2 }, 'en')).toBe(
      '2 games',
    );
  });
});

describe('translations', () => {
  it('French and English define the same keys', () => {
    expect(leafKeys(en)).toEqual(leafKeys(fr));
  });
});
