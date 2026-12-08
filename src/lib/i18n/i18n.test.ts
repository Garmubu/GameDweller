import { describe, expect, it } from 'vitest';

import { interpolate, leafKeys, lookup } from './core';
import de from './de.json';
import en from './en.json';
import es from './es.json';
import fr from './fr.json';
import italian from './it.json';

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
  const languages = { fr, es, it: italian, de };

  it('name the card layouts in every language', () => {
    for (const dictionary of [en, fr, es, italian, de]) {
      for (const key of ['cards.layout', 'cards.landscape', 'cards.portrait']) {
        expect(lookup(dictionary, key), key).toBeTruthy();
      }
    }
  });

  for (const [name, dictionary] of Object.entries(languages)) {
    it(`${name} defines the same keys as English`, () => {
      expect(leafKeys(dictionary)).toEqual(leafKeys(en));
    });

    it(`${name} keeps the placeholders of English`, () => {
      // Names of the parameters, plural forms removed (`one {# jeu}`).
      const placeholders = (text: string) =>
        [...text.replace(/(^|\s)(=\d+|zero|one|two|few|many|other) \{[^}]*\}/g, '$1').matchAll(/\{(\w+)/g)]
          .map((match) => match[1])
          .sort();
      for (const key of leafKeys(en)) {
        const source = lookup(en, key) ?? '';
        const translated = lookup(dictionary, key) ?? '';
        expect(placeholders(translated), key).toEqual(placeholders(source));
      }
    });
  }
});
